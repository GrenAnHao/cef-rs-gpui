use super::*;

impl CefBrowser {
    /// Builds the view in an existing GPUI window.
    ///
    /// `attachment` must come from `Runtime::attach_browser` for the Browser
    /// this view presents; it is consumed exactly once. Identity checks that can
    /// fail are completed before `cx.new`, whose closure only constructs the
    /// entity. Creating/closed state is observed later by [`Self::consume`],
    /// which never panics on it.
    pub fn new(
        attachment: BrowserAttachment,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<gpui::Entity<Self>, ViewError> {
        let browser = attachment.browser();
        let handle_browser = attachment.handle().snapshot().browser;
        if handle_browser != browser {
            return Err(ViewError::BrowserMismatch {
                expected: browser,
                actual: handle_browser,
            });
        }
        if attachment.surface_mode().is_native_child_hwnd() {
            return Err(ViewError::SurfaceModeMismatch);
        }
        let window_handle = window.window_handle();
        let hwnd_raw = crate::native_view::window_hwnd(window).map(|h| h.get() as isize);
        let window_id = window_handle.window_id().as_u64();
        let scale_factor = checked_scale(window.scale_factor())?;
        let sent_viewport = Rc::new(Cell::new(None));
        let in_flight_viewport = Rc::new(Cell::new(None));
        let sent_screen_origin = Rc::new(Cell::new(None));
        let sent_client_offset = Rc::new(Cell::new(None));
        let minimized_hidden = Rc::new(Cell::new(false));
        let drop_surface_geometry = Rc::new(Cell::new((0.0, 0.0, 0.0, 0.0, scale_factor)));
        let paint = Rc::new(RefCell::new(PaintDiagnostics {
            scale_factor,
            ..PaintDiagnostics::default()
        }));
        let token = WindowToken::new(WindowBinding {
            browser,
            window: window_id,
        });
        let native_ime =
            NativeImeController::new(token.clone(), window).map_err(ViewError::Input)?;
        let click = Rc::new(RefCell::new(ClickGesture::default()));
        let input = Rc::new(RefCell::new(InputLane::default()));
        let close_input = input.clone();
        let close_click = click.clone();
        let close_token = token.clone();
        let close_handle = attachment.handle().clone();
        let close_ax_tree = attachment.ax_tree().clone();
        let initial_ax_snapshot = close_ax_tree.snapshot();
        let menu = Rc::new(RefCell::new(std::rc::Weak::new()));
        let close_menu = menu.clone();
        let async_ops = crate::async_ops::AsyncOpLedger::new();
        let close_async_ops = Arc::clone(&async_ops);
        let view = cx.new(|cx| Self {
            attachment,
            browser,
            window_handle,
            token,
            image: None,
            popup_image: None,
            popup_generation: 0,
            popup_visible: false,
            popup_invalid: false,
            popup_bounds: (0, 0, 0, 0),
            popup_created: 0,
            popup_released: 0,
            viewport_context: None,
            surface_geometry: None,
            click,
            input,
            file_hitbox: Rc::new(RefCell::new(None)),
            file_drag: None,
            file_serial: 0,
            file_fence: None,
            focus: cx.focus_handle(),
            native_keyboard: None,
            native_ime,
            ime_request: None,
            was_focused: false,
            cef_focus_accepted: Rc::new(Cell::new(false)),
            composition: None,
            composition_selection: 0..0,
            consumed_updates: 0,
            presses_received: 0,
            presses_forwarded: 0,
            created_images: 0,
            released_images: 0,
            resync_attempts: 0,
            binding_revision: 1,
            needs_resync: false,
            paint,
            sent_viewport,
            in_flight_viewport,
            sent_screen_origin,
            sent_client_offset,
            minimized_hidden,
            drop_surface_geometry,
            subscriptions: [None, None, None, None, None, None],
            menu,
            ux: ViewUxState::default(),
            outbound_drag: crate::outbound_drag::OutboundDragState::new(),
            outbound_drag_pump: None,
            outbound_drag_task: None,
            on_outbound_drag: None,
            active_drag: None,
            active_drag_flag: Rc::new(Cell::new(false)),
            left_mouse_down: false,
            last_pointer_win_dip: None,
            ax_snapshot: initial_ax_snapshot,
            pinch_zoom_enabled: false,
            ctrl_wheel_zoom_enabled: false,
            surface_opacity: 1.0,
            rotation_angle_deg: 0.0,
            nearest_neighbor_scaling: false,
            fit_rotated_to_bounds: true,
            transparent_backdrop: false,
            scroll_accumulator: keymap::ScrollWheelAccumulator::default(),
            ctrl_wheel_zoom_notches: 0.0,
            ctrl_wheel_last_at: None,
            pending_zoom: None,
            latest_view_frame_seq: 0,
            zoom_gate: ZoomGate::default(),
            zoom_timeout_task: None,
            last_hover_dip: None,
            on_take_focus: None,
            on_shortcut: None,
            on_js_message: None,
            on_eval_completed: None,
            on_popup: None,
            on_popup_epoch: 0,
            on_address_changed: None,
            on_address_epoch: 0,
            callbacks: BrowserViewCallbacks::default(),
            hwnd_raw,
            native_cursor_revision: 0,
            native_cursor: cef_rs_core::cursor::NativeCursorData::default(),
            pointer_over_surface: false,
            right_mouse_down: false,
            async_ops,
        });

        // Release runs while the entity still exists but before it is dropped.
        // Retire first; image cleanup is independent of that retirement and
        // validates the original window id itself.
        let release_handle = window_handle;
        let release_subscription = cx.observe_release(&view, move |view, app| {
            view.release_on_entity_release(app, release_handle);
        });
        // A closed window is already inaccessible. Retire the route so it
        // cannot occupy composition capacity forever, and submit the ordinary
        // Graceful close on the original control. No Entity is captured.
        let close_view = view.downgrade();
        let close_subscription = cx.on_window_closed(move |app, closed_window| {
            if closed_window.as_u64() != window_id {
                return;
            }
            crate::menu::retire_projection(&close_menu);
            close_token.retire();
            close_ax_tree.clear();
            close_async_ops.retire_and_cancel_all();
            if close_view
                .update(app, |view, _| {
                    view.clear_callbacks_and_filters();
                    view.cancel_outbound_drags();
                    view.ax_snapshot = None;
                    view.reset_input(InputResetReason::Closing);
                })
                .is_err()
            {
                // The entity may already have been released. The finite lane
                // still owns the same handle and can revoke its pending event.
                close_click.borrow_mut().cancel();
                close_input
                    .borrow_mut()
                    .abandon(&close_handle, InputResetReason::Closing);
            }
            clear_routing_and_filters(&close_handle);
            close_handle.request_close(CloseMode::Graceful);
        });
        crate::native_view::install_smooth_resize_hook(window);
        view.update(cx, move |view, cx| {
            crate::native_view::register_sizemove_source(
                window,
                surface_cursor_key(view.browser),
                std::sync::Arc::downgrade(view.attachment.frame_source()),
            );
            let activation = cx.observe_window_activation(window, |view, window, cx| {
                if !crate::native_view::is_window_effectively_active(window) {
                    if view.active_drag.is_some() {
                        view.finish_active_osr_drag(
                            window.mouse_position(),
                            gpui::Modifiers::default(),
                            true,
                            window,
                            cx,
                        );
                    }
                    view.left_mouse_down = false;
                    if let Some(b) = crate::menu::project(&view.menu) {
                        b.readiness(false);
                    }
                    if view.attachment.native_context_menu().is_open() {
                        view.cef_focus_accepted.set(false);
                        view.right_mouse_down = false;
                        view.was_focused = false;
                    } else {
                        view.reset_input(InputResetReason::FocusLost);
                        view.was_focused = false;
                    }
                    cx.notify();
                } else {
                    view.ime_request = None;
                    view.refresh_ime(window, cx);
                    view.project_menu_focus(window, cx);
                }
            });
            let last_observed_extent = Cell::new(None::<(f32, f32, f32)>);
            let bounds = cx.observe_window_bounds(window, move |view, window, cx| {
                if let Some(b) = crate::menu::project(&view.menu) {
                    b.geometry_changed();
                }
                let in_sizemove = crate::native_view::is_window_in_sizemove(window);
                let minimized = crate::native_view::is_gpui_window_minimized(window);
                if minimized != view.minimized_hidden.get()
                    && view.attachment.handle().snapshot().state == SessionState::Alive
                {
                    if view
                        .attachment
                        .handle()
                        .submit(BrowserCommand::SetVisible(!minimized))
                        .is_ok()
                    {
                        view.minimized_hidden.set(minimized);
                    }
                }
                let wb = window.bounds();
                let extent = (
                    f32::from(wb.size.width),
                    f32::from(wb.size.height),
                    window.scale_factor(),
                );
                let size_changed = last_observed_extent.replace(Some(extent)) != Some(extent);
                if !in_sizemove {
                    if !minimized
                        && view.attachment.handle().snapshot().state == SessionState::Alive
                        && let Some((cx_px, cy_px)) =
                            crate::native_view::window_client_screen_origin(window)
                    {
                        let (sx, sy, _, _) = view.paint.borrow().surface_bounds;
                        let scale = window.scale_factor();
                        let origin = (
                            cx_px.saturating_add((sx * scale).round() as i32),
                            cy_px.saturating_add((sy * scale).round() as i32),
                        );
                        if view.sent_screen_origin.get() != Some(origin)
                            && view
                                .attachment
                                .handle()
                                .submit(BrowserCommand::SetScreenOrigin {
                                    x_px: origin.0,
                                    y_px: origin.1,
                                })
                                .is_ok()
                        {
                            view.sent_screen_origin.set(Some(origin));
                        }
                    }
                    view.ime_request = None;
                    view.refresh_ime(window, cx);
                    cx.notify();
                } else if !minimized && size_changed {
                    if view.composition.is_some() {
                        view.ime_request = None;
                        view.refresh_ime(window, cx);
                    }
                    let _ = view.consume(window, cx);
                }
            });
            let focus = view.focus.clone();
            let menu_focus_in = cx.on_focus_in(&focus, window, |view, window, cx| {
                view.project_menu_focus(window, cx)
            });
            let menu_focus_out = cx.on_focus_out(&focus, window, |view, _, window, cx| {
                view.project_menu_focus(window, cx)
            });
            view.subscriptions = [
                Some(release_subscription),
                Some(close_subscription),
                Some(activation),
                Some(bounds),
                Some(menu_focus_in),
                Some(menu_focus_out),
            ];
        });
        Ok(view)
    }

    pub(crate) fn menu_attachment(
        &self,
    ) -> (
        WindowToken,
        AnyWindowHandle,
        crate::menu::MenuProjection,
        FocusHandle,
    ) {
        (
            self.token.clone(),
            self.window_handle,
            self.menu.clone(),
            self.focus.clone(),
        )
    }
    pub(crate) fn project_menu_focus(&self, window: &Window, cx: &App) {
        if let Some(binding) = crate::menu::project(&self.menu) {
            let snapshot = self.attachment.handle().snapshot();
            if matches!(
                snapshot.state,
                SessionState::Closing | SessionState::Closed | SessionState::CreateFailed
            ) || !self.token.is_live()
            {
                binding.retire();
                return;
            }
            let ready = window.window_handle() == self.window_handle
                && crate::native_view::is_window_effectively_active(window)
                && snapshot.state == SessionState::Alive
                && snapshot.renderer.state != RendererState::Terminated
                && (self.focus.is_focused(window) || binding.owns_focus(window, cx));
            binding.readiness(ready);
        }
    }

    /// Host-owned native service attaches explicitly; this does not retain the
    /// service or extend its hook/lease lifetime beyond the host's scope.
    pub(crate) fn native_keyboard_attached(&mut self, service: &Rc<ServiceState>) {
        self.native_keyboard = Some(Rc::downgrade(service));
    }

    pub(crate) fn native_keyboard_attachment(
        &self,
    ) -> (
        WindowToken,
        FocusHandle,
        cef_rs_core::ports::BrowserHandle,
        AnyWindowHandle,
        Rc<RefCell<InputLane>>,
        Rc<Cell<bool>>,
    ) {
        (
            self.token.clone(),
            self.focus.clone(),
            self.attachment.handle().clone(),
            self.window_handle,
            self.input.clone(),
            self.cef_focus_accepted.clone(),
        )
    }

    pub(crate) fn native_touch_attachment(&self) -> (WindowToken, AnyWindowHandle, BrowserHandle) {
        (
            self.token.clone(),
            self.window_handle,
            self.attachment.handle().clone(),
        )
    }

    pub(crate) fn native_drop_target_attachment(
        &self,
    ) -> (
        WindowToken,
        AnyWindowHandle,
        BrowserHandle,
        Rc<Cell<(f32, f32, f32, f32, f32)>>,
        Option<crate::ole_drag::IntegratedPumpCallback>,
    ) {
        (
            self.token.clone(),
            self.window_handle,
            self.attachment.handle().clone(),
            self.drop_surface_geometry.clone(),
            self.outbound_drag_pump.clone(),
        )
    }

    pub(crate) fn native_touch_event(
        &mut self,
        mut event: BrowserTouchEvent,
        window: &Window,
    ) -> Result<CommandId, ViewError> {
        self.check_window(window)?;
        self.check_live()?;
        if event.event_type == TouchEventType::Pressed
            && !crate::native_view::is_window_effectively_active(window)
        {
            return Err(ViewError::Input(EngineError::NotReady));
        }
        let (bx, by, width, height) = self.paint.borrow().surface_bounds;
        if ![
            bx,
            by,
            width,
            height,
            event.x,
            event.y,
            bx + width,
            by + height,
        ]
        .into_iter()
        .all(f32::is_finite)
        {
            return Err(ViewError::Input(EngineError::InvalidRequest));
        }
        if width <= 0.0 || height <= 0.0 {
            if matches!(
                event.event_type,
                TouchEventType::Pressed | TouchEventType::Moved
            ) {
                return Err(ViewError::Input(EngineError::NotReady));
            }
            event.x = 0.0;
            event.y = 0.0;
        } else {
            if event.event_type == TouchEventType::Pressed
                && (event.x < bx || event.x >= bx + width || event.y < by || event.y >= by + height)
            {
                return Err(ViewError::Input(EngineError::InvalidRequest));
            }
            event.x = (event.x - bx).clamp(0.0, width);
            event.y = (event.y - by).clamp(0.0, height);
        }
        self.attachment
            .handle()
            .submit(BrowserCommand::TouchEvent(event))
            .map_err(ViewError::Input)
    }

    /// Consumes at most one pending frame update from this Browser's
    /// authoritative `FrameSource`.
    ///
    /// Returns `Ok(true)` when a surface image/state changed. The call
    /// rejects a foreign or retired binding before reading the Source; a closed
    /// or hidden surface, a stale generation, or an absent frame returns
    /// `Ok(false)`. New images are charged to the Browser's own CPU budget,
    /// moved into a real `RenderImage`, and replace the old atlas entry in a
    /// transaction: if the old atlas removal fails, the old image and metadata
    /// stay current and the new candidate is dropped.
    ///
    /// If a conversion failed and no new update is pending, one following
    /// explicit call re-reads `snapshot()` once. It never starts a timer, wake
    /// or automatic retry loop.
    pub fn consume(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, ViewError> {
        self.check_window(window)?;
        self.check_live()?;
        self.sync_focus(window, cx);
        self.sync_ux(window, cx);
        self.sync_js(window, cx);
        self.sync_view_events(window, cx);
        // IME state has its own owned snapshot/wake, including Threaded mode
        // with no new frame and no manual pump.
        self.refresh_ime(window, cx);
        // A lifecycle wake may precede a frame. In particular, an attached
        // Creating browser must retry its pure viewport post after Alive.
        cx.notify();

        let result = match poll_source(self.attachment.frame_source().as_ref(), self.needs_resync) {
            SourcePoll::Update(update) => {
                self.consumed_updates = self.consumed_updates.saturating_add(1);
                self.apply_update(window, update)
            }
            SourcePoll::Resync(update) => {
                // A snapshot attempt is not a new CEF frame; it only reconciles
                // missed state and is counted separately.
                self.resync_attempts = self.resync_attempts.saturating_add(1);
                self.apply_update(window, update)
            }
            SourcePoll::Empty => Ok(false),
        };
        // A new CEF frame committed in this consume unlocks any in-flight zoom
        // request and flushes the single latest deferred target immediately.
        self.flush_zoom_gate(window, cx);
        // A single show update must reopen projected readiness in this turn,
        // not depend on another frame/wake arriving after hidden was cleared.
        self.project_menu_focus(window, cx);
        result
    }

    /// Explicitly releases the current atlas entry and image owner.
    ///
    /// Hosts should call this before unmounting the view so the atlas removal
    /// happens while its window is still usable. The frame Source is not read,
    /// and the attachment token keeps the Runtime's close request independent
    /// of this release. This public path requires a live binding; internal
    /// close/release cleanup uses the fixed window id instead.
    pub fn release_image(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), ViewError> {
        self.check_window(window)?;
        self.check_live()?;
        if let Some(b) = crate::menu::project(&self.menu) {
            b.geometry_changed();
        }
        self.native_ime.invalidate();
        self.ime_request = None;
        self.click.borrow_mut().cancel();
        self.needs_resync = false;
        let invalidate = self.popup_visible && self.popup_image.is_some();
        self.popup_visible = false;
        self.popup_invalid = true;
        let revision = if invalidate {
            self.advance_binding()
        } else {
            Ok(())
        };
        let view_result = self.clear_image(window);
        let popup_result = self.clear_popup(window);
        let result = revision.and(view_result).and(popup_result);
        if result.is_err() && self.token.is_live() {
            // A failed atlas removal kept the old slot; one later explicit
            // consume may reconcile again. Nothing wakes automatically.
            self.needs_resync = true;
        }
        cx.notify();
        result
    }

    /// Validation-only, one-shot sampling after an already painted VIEW.
    #[cfg(feature = "validation")]
    pub fn probe_arm_view_paint_timing(&mut self, generation: u64, sequence: u64) -> bool {
        let mut paint = self.paint.borrow_mut();
        if !self.token.is_live()
            || paint.view_timing.is_some()
            || generation == 0
            || sequence == 0
            || paint.painted_generation != generation
            || paint.painted_sequence != sequence
        {
            return false;
        }
        paint.view_timing = Some(ViewPaintTiming {
            generation,
            last_sequence: sequence,
            samples: Vec::with_capacity(crate::test_support::VIEW_COPY_SAMPLE_CAPACITY),
        });
        true
    }

    /// Validation-only query before waiting for paint. A newer FrameSource
    /// publication does not by itself mean the actual View has consumed it.
    #[cfg(feature = "validation")]
    pub fn probe_has_view_image(&self, generation: u64, sequence: u64) -> bool {
        self.token.is_live()
            && self
                .image
                .as_ref()
                .is_some_and(|image| image.generation == generation && image.sequence == sequence)
    }

    /// Validation-only owned stamps from the original live paint binding.
    #[cfg(feature = "validation")]
    pub fn probe_view_paint_samples(&self) -> Option<Vec<ViewPaintSample>> {
        self.paint
            .borrow()
            .view_timing
            .as_ref()
            .map(|timing| timing.samples.clone())
    }

    /// Snapshot of frame/binding counters and the real Runtime input ledger.
    pub fn diagnostics(&self) -> ViewDiagnostics {
        let paint = self.paint.borrow();
        let (frame_width, frame_height) = self
            .image
            .as_ref()
            .map_or((0, 0), |slot| (slot.width, slot.height));
        ViewDiagnostics {
            consumed_updates: self.consumed_updates,
            presses_received: self.presses_received,
            presses_forwarded: self.presses_forwarded,
            created_images: self.created_images,
            released_images: self.released_images,
            paint_calls: paint.paint_calls,
            painted_sequence: paint.painted_sequence,
            painted_generation: paint.painted_generation,
            frame_width,
            frame_height,
            surface_bounds: paint.surface_bounds,
            scale_factor: paint.scale_factor,
            last_error: paint.last_error.clone(),
            binding_retired: !self.token.is_live(),
            binding_revision: self.binding_revision,
            resync_attempts: self.resync_attempts,
            rejected_paints: paint.rejected_paints,
            pending_resync: self.needs_resync,
            clicks_submitted: self.input.borrow().accepted_clicks(),
            clicks_rejected: self.input.borrow().rejected_clicks(),
            pending_click: self.click.borrow().pending(),
            input: self.input.borrow().diagnostics(self.attachment.handle()),
            ime: self.native_ime.diagnostics(),
            zoom_level_milli: self.ux.zoom_level_milli,
            zoom_gate: self.zoom_gate.stats(),
            popup: PopupDiagnostics {
                generation: self.popup_generation,
                visible: self.popup_visible,
                bounds: self.popup_bounds,
                frame_width: self.popup_image.as_ref().map_or(0, |slot| slot.width),
                frame_height: self.popup_image.as_ref().map_or(0, |slot| slot.height),
                created_images: self.popup_created,
                released_images: self.popup_released,
                paint_calls: paint.popup_calls,
                painted_sequence: paint.popup_sequence,
                painted_generation: paint.popup_generation,
                painted_bounds: paint.popup_bounds,
            },
        }
    }

    /// Clone of the UI-thread binding token for composition routing.
    pub(crate) fn window_token(&self) -> WindowToken {
        self.token.clone()
    }

    /// Whether an explicit follow-up `consume` should snapshot-retry once.
    pub(crate) fn needs_resync(&self) -> bool {
        self.needs_resync
    }

    pub fn cursor(&self) -> BrowserCursor {
        self.ux.cursor
    }

    pub fn native_cursor(&self) -> &cef_rs_core::cursor::NativeCursorData {
        &self.native_cursor
    }

    pub(in crate::view) fn surface_client_rect_px(&self) -> (i32, i32, i32, i32) {
        let paint = self.paint.borrow();
        let scale = paint.scale_factor.max(1.0);
        surface_bounds_to_px(paint.surface_bounds, scale)
    }

    pub fn tooltip(&self) -> &str {
        &self.ux.tooltip
    }

    pub fn status_text(&self) -> &str {
        &self.ux.status_text
    }

    pub fn favicon_urls(&self) -> &[String] {
        &self.ux.favicon_urls
    }

    pub fn fullscreen(&self) -> bool {
        self.ux.fullscreen
    }

    pub fn loading_progress(&self) -> f64 {
        f64::from(self.ux.loading_progress_per_mille) / 1000.0
    }

    pub fn zoom_level(&self) -> f64 {
        f64::from(self.ux.zoom_level_milli) / 1000.0
    }

    pub fn zoom_gate_stats(&self) -> ZoomGateStats {
        self.zoom_gate.stats()
    }

    pub fn audio_muted(&self) -> bool {
        self.ux.audio_muted
    }

    pub fn has_active_drag(&self) -> bool {
        self.active_drag.is_some()
    }

    pub fn active_drag_cursor_op(&self) -> Option<DragOperationMask> {
        self.active_drag.as_ref().map(|d| d.current_op)
    }

    pub fn has_active_drag_preview(&self) -> bool {
        self.active_drag
            .as_ref()
            .is_some_and(|d| d.preview_image.is_some() || d.fallback_label.is_some())
    }

    pub fn is_left_mouse_down(&self) -> bool {
        self.left_mouse_down
    }

    pub fn handle(&self) -> &BrowserHandle {
        self.attachment.handle()
    }

    pub(in crate::view) fn clear_callbacks_and_filters(&mut self) {
        self.on_take_focus = None;
        self.on_shortcut = None;
        self.on_js_message = None;
        self.on_eval_completed = None;
        self.set_on_popup(None);
        self.set_on_address_changed(None);
        self.callbacks.clear_all();
        clear_routing_and_filters(self.attachment.handle());
    }

    crate::events::impl_view_surface_api!();

    pub(in crate::view) fn record_error(&self, error: &ViewError) {
        self.record_message(error.to_string());
    }

    pub(in crate::view) fn record_message(&self, message: String) {
        self.paint.borrow_mut().last_error = Some(message);
    }

    pub(in crate::view) fn note_rejected_paint(&self, message: String) {
        let mut paint = self.paint.borrow_mut();
        paint.rejected_paints = paint.rejected_paints.saturating_add(1);
        paint.last_error = Some(message);
    }

    pub(in crate::view) fn window_error(&self, message: String) -> ViewError {
        let error = ViewError::Window { message };
        self.record_error(&error);
        error
    }
}
