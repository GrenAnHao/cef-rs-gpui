use super::*;

/// Rejected view operation. A mismatched window or Browser is never repaired by
/// silently adopting another window or Source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewError {
    /// The attachment's Browser, its control handle and/or an incoming frame
    /// disagree about which Browser instance this view presents.
    BrowserMismatch {
        expected: BrowserId,
        actual: BrowserId,
    },
    /// The caller passed a window other than the one fixed at construction.
    WrongWindow {
        expected: u64,
        actual: u64,
    },
    /// The view's binding token is retired, so no operation may read the Source
    /// or paint its image. This is terminal for this instance.
    RetiredBinding,
    /// A binding revision could not be issued; the token has been permanently
    /// retired (checked overflow). No old image is revived by this failure.
    BindingExhausted,
    /// Invalid non-finite geometry or nonpositive window scale.
    InvalidGeometry,
    /// A budgeted frame could not become a `RenderImage`. The previous good
    /// image remains available at its original 1:1 size, clipped to the surface.
    Image(FrameError),
    /// A GPUI window operation (atlas removal or paint) failed.
    Window {
        message: String,
    },
    Input(EngineError),
    SurfaceModeMismatch,
    NativeWindowMismatch {
        expected: std::num::NonZeroUsize,
        actual: Option<std::num::NonZeroUsize>,
    },
}

impl fmt::Display for ViewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BrowserMismatch { expected, actual } => write!(
                formatter,
                "browser identity mismatch: expected {expected:?}, got {actual:?}"
            ),
            Self::WrongWindow { expected, actual } => write!(
                formatter,
                "CefBrowser is bound to window {expected}, not window {actual}"
            ),
            Self::RetiredBinding => formatter.write_str("window binding is retired"),
            Self::BindingExhausted => formatter.write_str("window binding revision exhausted"),
            Self::InvalidGeometry => formatter.write_str("invalid window scale or surface extent"),
            Self::Image(error) => write!(formatter, "frame presentation failed: {error}"),
            Self::Window { message } => write!(formatter, "window operation failed: {message}"),
            Self::Input(error) => write!(formatter, "input admission failed: {error:?}"),
            Self::SurfaceModeMismatch => {
                formatter.write_str("browser attachment surface mode does not match view adapter")
            }
            Self::NativeWindowMismatch { expected, actual } => write!(
                formatter,
                "native child parent HWND mismatch: expected 0x{:x}, got {:?}",
                expected.get(),
                actual.map(|h| format!("0x{:x}", h.get()))
            ),
        }
    }
}

impl std::error::Error for ViewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Image(error) => Some(error),
            _ => None,
        }
    }
}

/// Cloneable 10.1 diagnostics for one VIEW, extended with actual 10.2 counters.
///
/// `paint_calls` counts only successful `Window::paint_image` calls, so it is
/// never advanced by `render` or by merely building a canvas. `painted_*`
/// describe the image that call actually painted. `surface_bounds` is the
/// content bounds (DIP, window coordinates) captured during prepaint and
/// `scale_factor` is the window scale observed at that same point; a host that
/// takes its own window screenshot can use both to locate the surface.
///
/// Added 10.2 fields:
///
/// * `binding_retired`: the token is permanently retired; paints and Source
///   reads are refused.
/// * `binding_revision`: the last revision this view successfully issued. It
///   starts at 1 and advances only after an atlas import or clear commits.
/// * `resync_attempts`: explicit `consume` calls that re-read `snapshot()`
///   because the previous conversion failed and no new update was pending.
/// * `rejected_paints`: prepaint/paint/entry attempts refused by the token gate.
/// * `pending_resync`: a following explicit `consume` should snapshot-retry.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewDiagnostics {
    pub consumed_updates: u64,
    pub created_images: u64,
    pub released_images: u64,
    pub paint_calls: u64,
    pub painted_sequence: u64,
    pub painted_generation: u64,
    pub frame_width: u32,
    pub frame_height: u32,
    pub surface_bounds: (f32, f32, f32, f32),
    pub scale_factor: f32,
    pub last_error: Option<String>,
    pub binding_retired: bool,
    pub binding_revision: u64,
    pub resync_attempts: u64,
    pub rejected_paints: u64,
    pub pending_resync: bool,
    /// Presses the view actually received from GPUI, and how many of those got
    /// past its own gates to be posted to CEF. A host can then tell "the click
    /// never reached the view" from "the view refused it".
    pub presses_received: u64,
    pub presses_forwarded: u64,
    pub popup: PopupDiagnostics,
    /// In-bounds left pairs whose raw UP was accepted (not renderer effects).
    pub clicks_submitted: u64,
    pub clicks_rejected: u64,
    pub pending_click: bool,
    pub input: InputDiagnostics,
    /// Actual owner-thread IMM positioning attempts, not Chinese IME proof.
    pub ime: NativeImeDiagnostics,
    pub zoom_level_milli: i32,
    pub zoom_gate: ZoomGateStats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoomGateStats {
    pub requests: u64,
    pub dispatched: u64,
    pub coalesced: u64,
    pub frame_ack_flushes: u64,
    pub timeout_flushes: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupDiagnostics {
    pub generation: u64,
    pub visible: bool,
    pub bounds: (i32, i32, i32, i32),
    pub frame_width: u32,
    pub frame_height: u32,
    pub created_images: u64,
    pub released_images: u64,
    pub paint_calls: u64,
    pub painted_sequence: u64,
    pub painted_generation: u64,
    pub painted_bounds: (f32, f32, f32, f32),
}

/// Process-local witness of a successful GPUI VIEW paint submission.
/// This does not attest to swapchain present, scan-out, or desktop visibility.
#[cfg(feature = "validation")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewPaintSample {
    pub browser: BrowserId,
    pub window: u64,
    pub generation: u64,
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub paint_finished_at: std::time::Instant,
}

#[cfg(feature = "validation")]
pub(in crate::view) struct ViewPaintTiming {
    pub(in crate::view) generation: u64,
    pub(in crate::view) last_sequence: u64,
    pub(in crate::view) samples: Vec<ViewPaintSample>,
}

/// Diagnostics written from prepaint/paint closures.
///
/// GPUI closures must be `'static`, so the counters shared with them live in an
/// `Rc<RefCell<_>>` owned by the entity. Only short, non-reentrant borrows are
/// taken; no GPUI window/app is borrowed while it is held.
#[derive(Default)]
pub(in crate::view) struct PaintDiagnostics {
    pub(in crate::view) paint_calls: u64,
    pub(in crate::view) painted_sequence: u64,
    pub(in crate::view) painted_generation: u64,
    pub(in crate::view) surface_bounds: (f32, f32, f32, f32),
    pub(in crate::view) scale_factor: f32,
    pub(in crate::view) last_error: Option<String>,
    pub(in crate::view) rejected_paints: u64,
    pub(in crate::view) popup_calls: u64,
    pub(in crate::view) popup_sequence: u64,
    pub(in crate::view) popup_generation: u64,
    pub(in crate::view) popup_bounds: (f32, f32, f32, f32),
    #[cfg(feature = "validation")]
    pub(in crate::view) view_timing: Option<ViewPaintTiming>,
}

impl PaintDiagnostics {
    pub(in crate::view) fn reject_stamp(
        &mut self,
        token: &WindowToken,
        stamp: PaintStamp,
        actual: u64,
        expected: u64,
        operation: &str,
    ) {
        self.rejected_paints = self.rejected_paints.saturating_add(1);
        // Normal layout/image replacement cancels a previously built canvas.
        // Never paint it, never erase an earlier real error, and never treat a
        // wrong binding/window, future stamp or retired token as cancellation.
        if actual != expected || !token.is_obsolete(stamp, actual) {
            self.last_error.get_or_insert_with(|| {
                format!("{operation} skipped: paint stamp no longer permits window {actual}")
            });
        }
    }
}

#[derive(Clone)]
pub(in crate::view) enum PresentedContent {
    CpuImage(Arc<RenderImage>),
    GpuTexture(Arc<OwnedFrame>),
}

impl PresentedContent {
    pub(in crate::view) fn size_px(&self) -> (u32, u32) {
        match self {
            Self::CpuImage(image) => {
                let size = image.size(0);
                (u32::from(size.width), u32::from(size.height))
            }
            Self::GpuTexture(frame) => (frame.info.width, frame.info.height),
        }
    }
}

/// The displayed content plus the exact identity it carries.
///
/// Metadata is committed or retained together with the owner: a failed
/// atlas drop restores the complete old slot, never a half-cleared one.
pub(in crate::view) struct ImageSlot {
    pub(in crate::view) content: PresentedContent,
    pub(in crate::view) sequence: u64,
    pub(in crate::view) generation: u64,
    pub(in crate::view) width: u32,
    pub(in crate::view) height: u32,
    pub(in crate::view) captured_scale: Option<f32>,
    pub(in crate::view) backdrop_rgb: u32,
}

/// The exact content a render pass will paint, plus the identity and stamp it
/// needs to pass the prepaint/paint gate.
pub(in crate::view) struct PaintFrame {
    pub(in crate::view) content: PresentedContent,
    pub(in crate::view) sequence: u64,
    pub(in crate::view) generation: u64,
    pub(in crate::view) captured_scale: Option<f32>,
    pub(in crate::view) stamp: PaintStamp,
}

pub(in crate::view) struct ActiveCefDrag {
    pub(in crate::view) drag_id: cef_rs_core::outbound_drag::DragSessionId,
    pub(in crate::view) allowed_ops: DragOperationMask,
    pub(in crate::view) current_op: DragOperationMask,
    pub(in crate::view) in_view: bool,
    pub(in crate::view) cursor_win_dip: (f32, f32),
    pub(in crate::view) last_view_point: (i32, i32),
    pub(in crate::view) preview_image: Option<Arc<RenderImage>>,
    pub(in crate::view) preview_size_dip: (f32, f32),
    pub(in crate::view) hotspot_dip: (f32, f32),
    pub(in crate::view) fallback_label: Option<String>,
}

pub(in crate::view) struct DragPaintOverlay {
    pub(in crate::view) cursor_win_dip: (f32, f32),
    pub(in crate::view) preview_image: Arc<RenderImage>,
    pub(in crate::view) preview_size_dip: (f32, f32),
    pub(in crate::view) hotspot_dip: (f32, f32),
}

pub(in crate::view) fn drag_cursor_style(op: DragOperationMask) -> CursorStyle {
    if op == DragOperationMask::NONE {
        return CursorStyle::OperationNotAllowed;
    }
    let preferred = op.preferred_single_op();
    if preferred == DragOperationMask::LINK {
        CursorStyle::DragLink
    } else if preferred == DragOperationMask::MOVE {
        CursorStyle::ClosedHand
    } else {
        CursorStyle::DragCopy
    }
}

pub(in crate::view) fn drag_preview_from_start(
    start: &OutboundDragStart,
    window_scale: f32,
) -> (
    Option<Arc<RenderImage>>,
    (f32, f32),
    (f32, f32),
    Option<String>,
) {
    if let Some(img) = &start.payload.image {
        let mut premul = img.bgra.clone();
        // GPUI's DirectX atlas uses PremultipliedBgra8; apply slight ghost
        // translucency while premultiplying from CEF's POSTMULTIPLIED bitmap.
        for px in premul.chunks_exact_mut(4) {
            let eff_a = (u32::from(px[3]) * 224 + 127) / 255;
            px[0] = ((u32::from(px[0]) * eff_a + 127) / 255) as u8;
            px[1] = ((u32::from(px[1]) * eff_a + 127) / 255) as u8;
            px[2] = ((u32::from(px[2]) * eff_a + 127) / 255) as u8;
            px[3] = eff_a as u8;
        }
        if let Some(buffer) =
            ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(img.width, img.height, premul)
        {
            let scale = if img.scale_milli > 0 {
                img.scale_milli as f32 / 1000.0
            } else {
                window_scale.max(1.0)
            };
            let size_dip = (img.width as f32 / scale, img.height as f32 / scale);
            let hotspot_dip = (img.hotspot_x as f32 / scale, img.hotspot_y as f32 / scale);
            return (
                Some(Arc::new(RenderImage::new(smallvec![Frame::new(buffer)]))),
                size_dip,
                hotspot_dip,
                None,
            );
        }
    }
    let fallback = start
        .payload
        .url
        .as_deref()
        .or(start.payload.text.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut out = String::new();
            for ch in s.chars().take(48) {
                out.push(ch);
            }
            if s.chars().count() > 48 {
                out.push_str("...");
            }
            out
        });
    (None, (0.0, 0.0), (0.0, 0.0), fallback)
}

/// Explicit total mapping from UI-agnostic [`BrowserCursor`] to [`CursorStyle`].
/// Every standard GPUI variant maps 1-to-1; custom cursors fall back to `Arrow`.
pub fn cursor_style_for(cursor: BrowserCursor) -> CursorStyle {
    match cursor {
        BrowserCursor::Arrow => CursorStyle::Arrow,
        BrowserCursor::IBeam => CursorStyle::IBeam,
        BrowserCursor::Crosshair => CursorStyle::Crosshair,
        BrowserCursor::ClosedHand => CursorStyle::ClosedHand,
        BrowserCursor::OpenHand => CursorStyle::OpenHand,
        BrowserCursor::PointingHand => CursorStyle::PointingHand,
        BrowserCursor::ResizeLeft => CursorStyle::ResizeLeft,
        BrowserCursor::ResizeRight => CursorStyle::ResizeRight,
        BrowserCursor::ResizeLeftRight => CursorStyle::ResizeLeftRight,
        BrowserCursor::ResizeUp => CursorStyle::ResizeUp,
        BrowserCursor::ResizeDown => CursorStyle::ResizeDown,
        BrowserCursor::ResizeUpDown => CursorStyle::ResizeUpDown,
        BrowserCursor::ResizeUpLeftDownRight => CursorStyle::ResizeUpLeftDownRight,
        BrowserCursor::ResizeUpRightDownLeft => CursorStyle::ResizeUpRightDownLeft,
        BrowserCursor::ResizeColumn => CursorStyle::ResizeColumn,
        BrowserCursor::ResizeRow => CursorStyle::ResizeRow,
        BrowserCursor::IBeamVertical => CursorStyle::IBeamCursorForVerticalLayout,
        BrowserCursor::OperationNotAllowed => CursorStyle::OperationNotAllowed,
        BrowserCursor::DragLink => CursorStyle::DragLink,
        BrowserCursor::DragCopy => CursorStyle::DragCopy,
        BrowserCursor::ContextualMenu => CursorStyle::ContextualMenu,
        BrowserCursor::CustomUnsupported => CursorStyle::Arrow,
    }
}

pub type TakeFocusCallback =
    Box<dyn FnMut(bool, &mut CefBrowser, &mut Window, &mut Context<CefBrowser>)>;
pub type ShortcutCallback =
    Box<dyn FnMut(ShortcutId, &mut CefBrowser, &mut Window, &mut Context<CefBrowser>)>;
pub type JsMessageCallback =
    Box<dyn FnMut(String, String, &mut CefBrowser, &mut Window, &mut Context<CefBrowser>)>;
pub type EvalCompletedCallback = Box<
    dyn FnMut(EvalRequestId, EvalOutcome, &mut CefBrowser, &mut Window, &mut Context<CefBrowser>),
>;
pub type OutboundDragCallback = Box<
    dyn FnMut(
        OutboundDragStart,
        &mut CefBrowser,
        &mut Window,
        &mut Context<CefBrowser>,
    ) -> Option<OutboundDragFinish>,
>;
pub type PopupCallback =
    Box<dyn FnMut(PopupRequest, &mut CefBrowser, &mut Window, &mut Context<CefBrowser>)>;
pub type NavigationCallback =
    Box<dyn FnMut(String, &mut CefBrowser, &mut Window, &mut Context<CefBrowser>)>;
