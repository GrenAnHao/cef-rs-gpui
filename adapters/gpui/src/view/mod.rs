//! Minimal GPUI VIEW presentation for one attached CEF Browser.
//!
//! This module covers task 10.1 (VIEW presentation) and the 10.2 binding
//! lifecycle: one already-created Browser is drawn into one existing GPUI
//! window, and its binding can be retired explicitly, by window close, or by
//! entity release, 10.3 POPUP composition, 11.1 owned input and the bounded
//! 11.2 IME geometry/UI service path. Real Chinese candidate/caret and moving
//! DPI validation remain pending; menus and view migration are not added here.
//!
//! Ownership rules:
//!
//! * The host creates the Application and the window. [`CefBrowser::new`] only
//!   builds an entity for an existing window: no `Application::new`, no
//!   `cx.quit`, no `process::exit`, no CEF call and no environment lookup.
//! * The one-shot [`BrowserAttachment`] is held for the entity lifetime. Its
//!   token is not cloned or moved to another window; dropping it is the
//!   Runtime's asynchronous Graceful close request, nothing here pumps or
//!   shuts CEF down.
//! * The window identity is fixed at construction. A different window cannot
//!   consume this instance's frames or paint them, and the Source is not read
//!   before that identity check passes. There is no implicit migration.
//! * Frames are consumed with the Runtime's own frame mailbox, copied through
//!   the same per-Browser CPU budget and moved into a real `RenderImage`.
//!   Replaced or released images are removed from the window atlas explicitly.
//! * [`WindowToken`] is the single liveness/identity source. Every paint and
//!   atlas import validates an owned `PaintStamp`, so a render closure that was
//!   already built cannot import old pixels after a replacement, release or
//!   retirement. An image `Arc` staying alive proves nothing about the binding.
//!   Retirement only prevents *future* atlas imports and paints; GPU commands
//!   already submitted to the window are not cancelled by this module.
//!
//! The view may render an empty surface while the Browser is still `Creating`
//! (the native instance was accepted but has not produced a VIEW frame yet).

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use cef_rs_core::{
    accessibility::AxTreeSnapshot,
    contracts::{
        BrowserCursor, BrowserId, CefFeatureState, DraggableRegionRect, MAX_FAVICON_URL_BYTES,
        MAX_FAVICON_URLS, MAX_STATUS_MESSAGE_BYTES, MAX_TOOLTIP_BYTES, MAX_ZOOM_LEVEL,
        MIN_ZOOM_LEVEL, NavigationSnapshot, RendererState, SessionState, ShortcutId, Viewport,
        step_canonical_zoom_level, truncate_utf8_bytes, zoom_level_to_milli,
    },
    file_drop::{FileDragPhase, FileDropPaths},
    frame_budget::FrameError,
    host_capabilities::PopupRequest,
    input::{
        BrowserTouchEvent, InputKind, InputResetReason, MAX_INPUT_RANGE_UTF16,
        MAX_INPUT_TEXT_UTF16, MouseButton as InputButton, TouchEventType, Utf16Range,
    },
    js_bridge::{EvalOutcome, EvalRequestId, JsFrameScope},
    keymap,
    mailbox::{FrameUpdate, SurfaceSnapshot},
    outbound_drag::{DragOperationMask, OsrDragFinish, OutboundDragFinish, OutboundDragStart},
    ports::{
        BrowserCommand, BrowserEvent, BrowserHandle, CloseMode, CommandId, EngineError, FrameInfo,
        FramePayload, FrameSource, ImeGeometry, MouseModifiers, OwnedFrame, PixelFormat,
        SurfaceKind, WindowBinding,
    },
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Corners, CursorStyle, DispatchPhase,
    DragMoveEvent, ElementInputHandler, EntityInputHandler, ExternalPaths, FileDropEvent,
    FocusHandle, Hitbox, HitboxBehavior, InteractiveElement as _, IntoElement, KeyDownEvent,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    PinchEvent, Pixels, Point, Render, RenderImage, Role, ScrollDelta, ScrollEvent,
    StatefulInteractiveElement as _, Styled as _, Subscription, TouchPhase, UTF16Selection, Window,
    canvas, div, prelude::FluentBuilder as _, px, rgb, size,
};
use image::{Frame, ImageBuffer, Rgba};
use smallvec::smallvec;

use crate::{
    BrowserAttachment,
    binding::{BindingError, PaintStamp, WindowToken},
    events::{BrowserViewCallbacks, dispatch_single_view_event},
    input::{
        ClickGesture, InputAdmission, InputCallback, InputCallbackGate, InputDiagnostics,
        InputLane, MirrorEffect,
    },
    native_ime::{NativeImeController, NativeImeDiagnostics},
    native_keyboard::{NativeDownAdmission, NativeKey, ServiceState, claim_up},
};

mod api;
mod file_drag;
mod helpers;
mod ime;
mod lifecycle;
mod pointer_and_keys;
mod render;
mod state;
mod sync;
mod types;
mod updates;

use helpers::*;
#[allow(unused_imports)]
pub(crate) use helpers::{
    align_view_frame_target, bounds_dip, checked_scale, compute_pinch_zoom,
    compute_surface_transform_params, inverse_transform_surface_point, window_identity,
};
use state::*;
pub(crate) use state::{ViewUxState, clear_routing_and_filters};
#[cfg(feature = "validation")]
pub use types::ViewPaintSample;
use types::*;
pub use types::{
    EvalCompletedCallback, JsMessageCallback, NavigationCallback, OutboundDragCallback,
    PopupCallback, PopupDiagnostics, ShortcutCallback, TakeFocusCallback, ViewDiagnostics,
    ViewError, ZoomGateStats, cursor_style_for,
};

/// GPUI view over one attached CEF Browser VIEW surface.
pub struct CefBrowser {
    attachment: BrowserAttachment,
    browser: BrowserId,
    /// Fixed at construction; every window operation compares the real handle
    /// (id + root type) against this. The `WindowToken` is derived from the
    /// same handle, so there is no second identity source.
    window_handle: AnyWindowHandle,
    token: WindowToken,
    image: Option<ImageSlot>,
    popup_image: Option<ImageSlot>,
    popup_generation: u64,
    popup_visible: bool,
    popup_invalid: bool,
    popup_bounds: (i32, i32, i32, i32),
    popup_created: u64,
    popup_released: u64,
    viewport_context: Option<Viewport>,
    surface_geometry: Option<(f32, f32, f32, f32)>,
    click: Rc<RefCell<ClickGesture>>,
    input: Rc<RefCell<InputLane>>,
    file_hitbox: Rc<RefCell<Option<(PaintStamp, Hitbox)>>>,
    file_drag: Option<crate::file_drag::FileDragSession>,
    file_serial: u64,
    file_fence: Option<u64>,
    focus: FocusHandle,
    native_keyboard: Option<std::rc::Weak<ServiceState>>,
    native_ime: Rc<NativeImeController>,
    ime_request: Option<(u64, u64, ImeGeometry, u64, f32)>,
    was_focused: bool,
    cef_focus_accepted: Rc<Cell<bool>>,
    composition: Option<String>,
    composition_selection: std::ops::Range<usize>,
    consumed_updates: u64,
    presses_received: u64,
    presses_forwarded: u64,
    created_images: u64,
    released_images: u64,
    resync_attempts: u64,
    binding_revision: u64,
    needs_resync: bool,
    paint: Rc<RefCell<PaintDiagnostics>>,
    /// Last `SetViewport` accepted by the Browser handle, shared with prepaint
    /// so an unchanged layout does not resubmit one every frame.
    sent_viewport: Rc<Cell<Option<Viewport>>>,
    in_flight_viewport: Rc<Cell<Option<(Viewport, std::time::Instant)>>>,
    sent_screen_origin: Rc<Cell<Option<(i32, i32)>>>,
    sent_client_offset: Rc<Cell<Option<(f32, f32)>>>,
    minimized_hidden: Rc<Cell<bool>>,
    drop_surface_geometry: Rc<Cell<(f32, f32, f32, f32, f32)>>,
    /// Finite release, close, activation and bounds observers, all owned here.
    /// They are never detached into the App for the process lifetime.
    subscriptions: [Option<Subscription>; 6],
    /// Weak UI-local projection only; the explicit host service owns the lease.
    menu: crate::menu::MenuProjection,
    ux: ViewUxState,
    outbound_drag: crate::outbound_drag::OutboundDragState,
    outbound_drag_pump: Option<crate::ole_drag::IntegratedPumpCallback>,
    outbound_drag_task: Option<gpui::Task<()>>,
    on_outbound_drag: Option<OutboundDragCallback>,
    active_drag: Option<ActiveCefDrag>,
    active_drag_flag: Rc<Cell<bool>>,
    left_mouse_down: bool,
    last_pointer_win_dip: Option<(f32, f32)>,
    ax_snapshot: Option<AxTreeSnapshot>,
    pinch_zoom_enabled: bool,
    ctrl_wheel_zoom_enabled: bool,
    surface_opacity: f32,
    rotation_angle_deg: f32,
    nearest_neighbor_scaling: bool,
    fit_rotated_to_bounds: bool,
    transparent_backdrop: bool,
    scroll_accumulator: keymap::ScrollWheelAccumulator,
    ctrl_wheel_zoom_notches: f32,
    ctrl_wheel_last_at: Option<Instant>,
    pending_zoom: Option<PendingZoom>,
    latest_view_frame_seq: u64,
    zoom_gate: ZoomGate,
    zoom_timeout_task: Option<gpui::Task<()>>,
    last_hover_dip: Option<(f32, f32)>,
    on_take_focus: Option<TakeFocusCallback>,
    on_shortcut: Option<ShortcutCallback>,
    on_js_message: Option<JsMessageCallback>,
    on_eval_completed: Option<EvalCompletedCallback>,
    on_popup: Option<PopupCallback>,
    on_popup_epoch: u64,
    on_address_changed: Option<NavigationCallback>,
    on_address_epoch: u64,
    callbacks: BrowserViewCallbacks<Self>,
    hwnd_raw: Option<isize>,
    native_cursor_revision: u64,
    native_cursor: cef_rs_core::cursor::NativeCursorData,
    pointer_over_surface: bool,
    right_mouse_down: bool,
    async_ops: Arc<crate::async_ops::AsyncOpLedger>,
}

const NATIVE_CONTEXT_MENU_REOPEN_WINDOW: Duration = Duration::from_millis(400);

impl Drop for CefBrowser {
    fn drop(&mut self) {
        // Fallback if the release observer did not run. It may submit an
        // owned, thread-safe ResetInput request, but never invokes GPUI,
        // direct native CEF or an event-loop pump. Dropping the ordinary
        // subscriber fields unregisters them without App-lifetime detachment.
        self.clear_callbacks_and_filters();
        self.cancel_outbound_drags();
        self.zoom_timeout_task = None;
        self.zoom_gate.clear_in_flight();
        self.ax_snapshot = None;
        self.attachment.ax_tree().clear();
        self.reset_input(InputResetReason::Closing);
        self.async_ops.retire_and_cancel_all();
        self.token.retire();
    }
}

// Expose the existing logical focus handle through GPUI's ordinary widget
// trait. This does not focus/activate an OS window or submit a CEF command.
impl gpui::Focusable for CefBrowser {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod tests;
