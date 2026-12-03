use super::*;

impl CefBrowser {
    pub(in crate::view) fn sync_ux(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let nav = self.attachment.handle().snapshot().navigation;
        let prev_zoom_milli = self.ux.zoom_level_milli;
        self.ux.apply_snapshot(&nav);
        let _ = self
            .zoom_gate
            .expire_if_ready(self.latest_view_frame_seq, now);
        if self.zoom_gate.is_busy() {
            if let Ok(desired_milli) = zoom_level_to_milli(self.zoom_gate.desired_zoom_level()) {
                self.ux.zoom_level_milli = desired_milli;
            }
        } else {
            reconcile_zoom_from_snapshot(
                nav.zoom_level_milli,
                now,
                &mut self.ux,
                &mut self.pending_zoom,
            );
            if self.pending_zoom.is_none() {
                self.zoom_gate
                    .sync_external(f64::from(self.ux.zoom_level_milli) / 1000.0);
            }
        }
        let events = self.attachment.handle().take_ux_events();
        let mut focus_taken = Vec::new();
        let mut shortcuts = Vec::new();
        let mut addresses = Vec::new();
        let mut popups = Vec::new();
        let mut a11y_updated = false;
        for event in events {
            match event {
                BrowserEvent::StartOutboundDrag(start) => {
                    if let Some(cancel) = self.outbound_drag.enqueue(start) {
                        let _ = self
                            .attachment
                            .handle()
                            .submit(BrowserCommand::FinishOutboundDrag(cancel));
                    }
                }
                BrowserEvent::OutboundDragCursorChanged(op) => {
                    self.outbound_drag.update_cursor(op);
                    if let Some(drag) = self.active_drag.as_mut() {
                        let next_op = if drag.in_view {
                            DragOperationMask(op.bits() & drag.allowed_ops.bits())
                        } else {
                            DragOperationMask::NONE
                        };
                        if drag.current_op != next_op {
                            drag.current_op = next_op;
                            crate::native_view::set_window_drag_cursor(window, Some(next_op));
                            window.refresh();
                            cx.notify();
                        }
                    }
                }
                BrowserEvent::AccessibilityTreeUpdated { .. } => {
                    a11y_updated = true;
                }
                BrowserEvent::PopupRequested(req) => {
                    popups.push(req);
                }
                BrowserEvent::ZoomLevelChanged(milli) => {
                    if self.zoom_gate.is_busy() {
                        if let Ok(desired_milli) =
                            zoom_level_to_milli(self.zoom_gate.desired_zoom_level())
                        {
                            self.ux.zoom_level_milli = desired_milli;
                        }
                    } else if let Some(pending) = self.pending_zoom {
                        if (milli - pending.target_milli).abs() <= 2 {
                            self.ux.zoom_level_milli = milli;
                            self.pending_zoom = None;
                            self.zoom_gate.sync_external(f64::from(milli) / 1000.0);
                        }
                    } else {
                        self.ux.zoom_level_milli = milli;
                        self.zoom_gate.sync_external(f64::from(milli) / 1000.0);
                    }
                }
                other => {
                    if matches!(
                        other,
                        BrowserEvent::LoadStarted {
                            is_main_frame: true
                        }
                    ) {
                        self.last_hover_dip = None;
                        self.ux.tooltip.clear();
                        self.scroll_accumulator.reset();
                        self.ctrl_wheel_zoom_notches = 0.0;
                        self.zoom_timeout_task = None;
                        self.zoom_gate.clear_in_flight();
                    }
                    if let BrowserEvent::AddressChanged(ref addr) = other {
                        addresses.push(addr.clone());
                    }
                    let (focus, shortcut) = self.ux.apply_event(other);
                    if let Some(next) = focus {
                        focus_taken.push(next);
                    }
                    if let Some(id) = shortcut {
                        shortcuts.push(id);
                    }
                }
            }
        }
        if self.ux.zoom_level_milli != prev_zoom_milli {
            window.refresh();
        }
        let latest_ax = self.attachment.ax_tree().snapshot();
        if a11y_updated
            || latest_ax.as_ref().map(|s| s.generation)
                != self.ax_snapshot.as_ref().map(|s| s.generation)
        {
            self.ax_snapshot = latest_ax;
        }
        if !focus_taken.is_empty()
            && let Some(mut cb) = self.on_take_focus.take()
        {
            for next in focus_taken {
                cb(next, self, window, cx);
            }
            if self.on_take_focus.is_none() {
                self.on_take_focus = Some(cb);
            }
        }
        if !shortcuts.is_empty()
            && let Some(mut cb) = self.on_shortcut.take()
        {
            for id in shortcuts {
                cb(id, self, window, cx);
            }
            if self.on_shortcut.is_none() {
                self.on_shortcut = Some(cb);
            }
        }
        if !addresses.is_empty()
            && let Some(mut cb) = self.on_address_changed.take()
        {
            let epoch = self.on_address_epoch;
            for addr in addresses {
                cb(addr, self, window, cx);
            }
            if self.on_address_epoch == epoch && self.on_address_changed.is_none() {
                self.on_address_changed = Some(cb);
            }
        }
        if !popups.is_empty()
            && let Some(mut cb) = self.on_popup.take()
        {
            let epoch = self.on_popup_epoch;
            for req in popups {
                cb(req, self, window, cx);
            }
            if self.on_popup_epoch == epoch && self.on_popup.is_none() {
                self.on_popup = Some(cb);
            }
        }
        if let Some(start) = self.outbound_drag.take_pending() {
            if let Some(mut cb) = self.on_outbound_drag.take() {
                let result = cb(start, self, window, cx);
                if self.on_outbound_drag.is_none() {
                    self.on_outbound_drag = Some(cb);
                }
                if let Some(finish) = result {
                    let _ = self.outbound_drag.finish_in_flight(
                        finish.drag_id,
                        finish.x,
                        finish.y,
                        finish.operation,
                    );
                    self.left_mouse_down = false;
                    self.input.borrow_mut().clear_held_buttons();
                    self.click.borrow_mut().cancel();
                    let _ = self
                        .attachment
                        .handle()
                        .submit(BrowserCommand::FinishOutboundDrag(finish));
                }
            } else {
                self.outbound_drag_task.take();
                self.input.borrow_mut().clear_held_buttons();
                self.click.borrow_mut().cancel();
                let cursor_win_dip = self.last_pointer_win_dip.unwrap_or_else(|| {
                    let pos = window.mouse_position();
                    (f32::from(pos.x), f32::from(pos.y))
                });
                let cursor_pos = gpui::point(px(cursor_win_dip.0), px(cursor_win_dip.1));
                let inside_pt = self.point(cursor_pos, false);
                let last_view_point = inside_pt
                    .or_else(|| self.point(cursor_pos, true))
                    .unwrap_or((start.x, start.y));
                let was_left_down = std::mem::replace(&mut self.left_mouse_down, false);
                let os_button_down = crate::ole_drag::is_os_drag_button_down();
                if os_button_down {
                    // Interactive OS drag: hand off to Windows COM OLE `DoDragDrop` + `SHDRAGIMAGE`
                    // so the drag preview floats freely beyond window edges and external apps
                    // receive real OLE drops, while `ComDropTarget` (`ole_drop.rs`) handles
                    // intra-window CEF `DragTarget*` feedback & drop.
                    if let Some(old) = self.active_drag.take()
                        && let Some(old_img) = old.preview_image
                    {
                        let _ = drop_atlas_image(window, old_img);
                    }
                    crate::native_view::set_window_drag_cursor(window, None);
                    self.active_drag_flag.set(true);
                    let hwnd = crate::native_view::window_hwnd(window)
                        .map(|h| h.get() as *mut std::ffi::c_void);
                    let surface_geom = Some(self.drop_surface_geometry.get());
                    let pump = self.outbound_drag_pump.clone();
                    let handle = self.attachment.handle().clone();
                    let drag_flag = self.active_drag_flag.clone();
                    self.outbound_drag_task = Some(cx.spawn_in(window, async move |weak, cx| {
                        // Yield once so `consume_ux_events` releases all GPUI App/Entity
                        // borrows before `DoDragDrop` enters the Win32 modal loop.
                        cx.background_executor().timer(Duration::ZERO).await;
                        let finish = if crate::ole_drag::is_os_drag_button_down() {
                            crate::ole_drag::run_ole_drag_in_surface(
                                &start,
                                hwnd,
                                surface_geom,
                                pump,
                            )
                        } else {
                            OutboundDragFinish {
                                drag_id: start.drag_id,
                                x: start.x,
                                y: start.y,
                                operation: DragOperationMask::NONE,
                            }
                        };
                        drag_flag.set(false);
                        let _ = cx.update(|window, app| {
                            let _ = weak.update(app, |view, cx| {
                                view.left_mouse_down = false;
                                view.input.borrow_mut().clear_held_buttons();
                                view.click.borrow_mut().cancel();
                                let _ = view.outbound_drag.finish_in_flight(
                                    finish.drag_id,
                                    finish.x,
                                    finish.y,
                                    finish.operation,
                                );
                                view.outbound_drag_task = None;
                                crate::native_view::set_window_drag_cursor(window, None);
                                crate::native_view::update_surface_cursor(
                                    window,
                                    surface_cursor_key(view.browser),
                                    &view.native_cursor,
                                    view.surface_client_rect_px(),
                                    view.pointer_over_surface,
                                );
                                window.refresh();
                                cx.notify();
                            });
                        });
                        let _ = handle.submit(BrowserCommand::FinishOutboundDrag(finish));
                    }));
                } else if !was_left_down {
                    let _ = self.outbound_drag.finish_in_flight(
                        start.drag_id,
                        last_view_point.0,
                        last_view_point.1,
                        DragOperationMask::NONE,
                    );
                    let _ = self
                        .attachment
                        .handle()
                        .submit(BrowserCommand::FinishOutboundDrag(OutboundDragFinish {
                            drag_id: start.drag_id,
                            x: last_view_point.0,
                            y: last_view_point.1,
                            operation: DragOperationMask::NONE,
                        }));
                } else {
                    let in_view = inside_pt.is_some();
                    let current_op = if in_view {
                        DragOperationMask(
                            self.outbound_drag.current_cursor().bits() & start.allowed_ops.bits(),
                        )
                    } else {
                        DragOperationMask::NONE
                    };
                    let (preview_image, preview_size_dip, hotspot_dip, fallback_label) =
                        drag_preview_from_start(&start, window.scale_factor());
                    if let Some(old) = self.active_drag.take()
                        && let Some(old_img) = old.preview_image
                    {
                        let _ = drop_atlas_image(window, old_img);
                    }
                    self.active_drag = Some(ActiveCefDrag {
                        drag_id: start.drag_id,
                        allowed_ops: start.allowed_ops,
                        current_op,
                        in_view,
                        cursor_win_dip,
                        last_view_point,
                        preview_image,
                        preview_size_dip,
                        hotspot_dip,
                        fallback_label,
                    });
                    self.active_drag_flag.set(true);
                    let _ = self.attachment.handle().submit_osr_drag_move_fast(
                        start.drag_id,
                        last_view_point.0,
                        last_view_point.1,
                        MouseModifiers::default(),
                        in_view,
                    );
                    crate::native_view::set_window_drag_cursor(window, Some(current_op));
                    window.refresh();
                    cx.notify();
                }
            }
        }
        let (cursor_rev, native_cursor) = self.attachment.cursor_slot().snapshot();
        if cursor_rev != self.native_cursor_revision || self.native_cursor != native_cursor {
            self.native_cursor_revision = cursor_rev;
            self.native_cursor = native_cursor;
            if self.active_drag.is_none() {
                let key = surface_cursor_key(self.browser);
                let rect_px = self.surface_client_rect_px();
                crate::native_view::update_surface_cursor(
                    window,
                    key,
                    &self.native_cursor,
                    rect_px,
                    self.pointer_over_surface,
                );
            }
        }
    }

    pub(in crate::view) fn sync_js(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.attachment.handle().take_js_events();
        for event in events {
            match event {
                BrowserEvent::JsMessageReceived {
                    origin,
                    payload_json,
                } => {
                    if let Some(mut cb) = self.on_js_message.take() {
                        cb(origin, payload_json, self, window, cx);
                        if self.on_js_message.is_none() {
                            self.on_js_message = Some(cb);
                        }
                    }
                }
                BrowserEvent::EvalCompleted { id, outcome } => {
                    let _ = self.async_ops.on_eval_completed(id, &outcome);
                    if let Some(mut cb) = self.on_eval_completed.take() {
                        cb(id, outcome, self, window, cx);
                        if self.on_eval_completed.is_none() {
                            self.on_eval_completed = Some(cb);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub(in crate::view) fn callbacks_mut(&mut self) -> &mut BrowserViewCallbacks<Self> {
        &mut self.callbacks
    }

    pub(in crate::view) fn sync_view_events(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = self.attachment.handle().take_view_events();
        for event in events {
            self.async_ops.on_browser_event(&event);
            if let BrowserEvent::DraggableRegionsChanged(ref regions) = event {
                self.ux.draggable_regions.clone_from(regions);
            }
            dispatch_single_view_event(self, event, window, cx, Self::callbacks_mut);
        }
    }

    /// One host-selected retry; never pumps CEF or changes frame retries.
    pub fn retry_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, ViewError> {
        self.check_window(window)?;
        self.check_live()?;
        self.sync_focus(window, cx);
        if !self.focus.is_focused(window)
            || !crate::native_view::is_window_effectively_active(window)
        {
            self.reset_input(InputResetReason::FocusLost);
            return Err(ViewError::Input(EngineError::NotReady));
        }
        let result = self
            .input
            .borrow_mut()
            .retry(self.attachment.handle(), window_identity(window));
        let accepted = match result {
            Ok(InputAdmission::Admitted(mirror)) => {
                self.apply_mirror(mirror);
                Ok(true)
            }
            Ok(InputAdmission::AdmittedAndReset) => {
                self.clear_local_input();
                Ok(true)
            }
            Ok(InputAdmission::Idle) => Ok(false),
            Ok(InputAdmission::Deferred) => unreachable!("retry never defers twice"),
            Err(error) => {
                self.clear_local_input();
                self.record_message(format!("input retry refused: {error:?}"));
                Err(ViewError::Input(error))
            }
        };
        cx.notify();
        accepted
    }

    pub(crate) fn cancel_pending_input(&mut self) {
        self.reset_input(InputResetReason::Rejected);
    }

    pub(in crate::view) fn clear_local_input(&mut self) {
        self.file_drag = None;
        // A queued post-dispatch fence retains its one slot until it runs.
        self.native_ime.invalidate();
        self.ime_request = None;
        self.composition = None;
        self.composition_selection = 0..0;
        self.click.borrow_mut().cancel();
        self.left_mouse_down = false;
        self.right_mouse_down = false;
        self.cef_focus_accepted.set(false);
    }

    pub(in crate::view) fn reset_input(&mut self, reason: InputResetReason) {
        if reason == InputResetReason::Closing {
            crate::menu::retire_projection(&self.menu);
        }
        self.clear_local_input();
        self.input
            .borrow_mut()
            .abandon(self.attachment.handle(), reason);
    }

    pub(in crate::view) fn reject_invalid_input(&mut self) {
        let pending = self.input.borrow().pending();
        if pending {
            self.input.borrow_mut().note_overflow();
            self.clear_local_input();
        } else {
            self.reset_input(InputResetReason::Rejected);
        }
    }

    pub(in crate::view) fn apply_mirror(&mut self, mirror: Option<MirrorEffect>) {
        if mirror.is_some() {
            self.native_ime.invalidate();
            self.ime_request = None;
        }
        apply_mirror_state(
            &mut self.composition,
            &mut self.composition_selection,
            mirror,
        );
    }

    /// Restore CEF focus only from an owned, currently focused input callback.
    /// A frame/render never activates the OS window or calls this method.
    pub(in crate::view) fn ensure_cef_focus(
        &mut self,
        window: &Window,
    ) -> Result<(), InputCallbackGate> {
        if !self.token.is_live() {
            return Err(InputCallbackGate::BindingRetired);
        }
        if !crate::native_view::is_window_effectively_active(window) {
            return Err(InputCallbackGate::WindowInactive);
        }
        if !self.focus.is_focused(window) {
            return Err(InputCallbackGate::FocusNotOwned);
        }
        // Pending owns the only slot: its successor must reach the lane's
        // observable overflow path without posting another focus command.
        if self.input.borrow().pending() || self.cef_focus_accepted.get() {
            return Ok(());
        }
        let handle = self.attachment.handle().clone();
        match handle.input_snapshot() {
            Ok(snapshot) if snapshot.cleanup_pending || snapshot.cleanup_failed => {
                self.input.borrow_mut().reject_focus_unavailable(
                    &handle,
                    EngineError::NotReady,
                    true,
                );
                self.clear_local_input();
                self.record_message(
                    "input focus refused: Runtime cleanup pending or failed".into(),
                );
                return Err(InputCallbackGate::CleanupUnavailable);
            }
            Err(error) => {
                self.input
                    .borrow_mut()
                    .reject_focus_unavailable(&handle, error.clone(), false);
                self.clear_local_input();
                self.record_message(format!(
                    "input focus refused: snapshot unavailable: {error:?}"
                ));
                return Err(InputCallbackGate::SnapshotUnavailable);
            }
            Ok(_) => {}
        }
        match handle.submit(BrowserCommand::SetFocus(true)) {
            Ok(_) => {
                self.input.borrow_mut().mark_focus();
                self.cef_focus_accepted.set(true);
                Ok(())
            }
            Err(error) => {
                self.input
                    .borrow_mut()
                    .reject_focus_unavailable(&handle, error.clone(), false);
                self.clear_local_input();
                self.record_message(format!("input focus refused: {error:?}"));
                Err(InputCallbackGate::FocusCommandRejected)
            }
        }
    }

    pub(in crate::view) fn ime_geometry(
        &self,
        window: &Window,
        bounds: Bounds<Pixels>,
    ) -> Option<(u64, u64, ImeGeometry, u64)> {
        let composition = self.composition.as_ref()?;
        self.text_context(window).ok()?;
        let owner = self.attachment.handle().snapshot();
        if owner.browser != self.browser
            || owner.state != SessionState::Alive
            || owner.renderer.state == RendererState::Terminated
        {
            return None;
        }
        if self.window_handle != window.window_handle()
            || !self.token.is_live()
            || self.image.is_none()
        {
            return None;
        }
        let viewport = viewport_for(bounds, window.scale_factor()).ok()?;
        // Applied metadata is read from the authoritative producer, not merely
        // a locally accepted SetViewport or a matching rounded pixel size.
        let surface = self.attachment.frame_source().snapshot();
        if surface.closed
            || !surface.view.visible
            || surface.viewport != Some(viewport)
            || self.image.as_ref()?.generation != surface.view.generation
        {
            return None;
        }
        let input = self.attachment.handle().input_snapshot().ok()?;
        let snapshot = self.attachment.handle().ime_snapshot().ok()?;
        let geometry = crate::ime_geometry::composition_anchor(
            &snapshot,
            self.browser,
            input.epoch,
            self.composition_selection.clone(),
            composition.encode_utf16().count(),
            bounds_dip(bounds),
        )?;
        Some((
            snapshot.revision,
            input.epoch,
            geometry,
            surface.view.generation,
        ))
    }

    pub(in crate::view) fn refresh_ime(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y, width, height) = self.paint.borrow().surface_bounds;
        let bounds = Bounds {
            origin: Point { x: px(x), y: px(y) },
            size: size(px(width), px(height)),
        };
        let Some((revision, epoch, geometry, generation)) = self.ime_geometry(window, bounds)
        else {
            self.native_ime.invalidate();
            self.ime_request = None;
            return;
        };
        let projected_scale = window.scale_factor();
        let request = (revision, epoch, geometry, generation, projected_scale);
        if self.ime_request == Some(request) {
            return;
        }
        self.ime_request = Some(request);
        // This only coalesces one owned projection and arms one App.defer.
        // Actual IMM runs after the borrowed Entity/window update is over.
        let entity = cx.entity().downgrade();
        let validate = Rc::new(move |window: &Window, app: &App| {
            let Some(entity) = entity.upgrade() else {
                return false;
            };
            let view = entity.read(app);
            let (x, y, width, height) = view.paint.borrow().surface_bounds;
            let bounds = Bounds {
                origin: Point { x: px(x), y: px(y) },
                size: size(px(width), px(height)),
            };
            window.scale_factor() == projected_scale
                && view.ime_geometry(window, bounds)
                    == Some((revision, epoch, geometry, generation))
        });
        self.native_ime.queue(
            geometry,
            projected_scale,
            revision,
            epoch,
            self.attachment.handle().clone(),
            self.focus.clone(),
            self.window_handle,
            validate,
            cx,
        );
    }

    pub(in crate::view) fn text_context(&self, window: &Window) -> Result<(), InputCallbackGate> {
        if !self.token.is_live() {
            return Err(InputCallbackGate::BindingRetired);
        }
        if !crate::native_view::is_window_effectively_active(window) {
            return Err(InputCallbackGate::WindowInactive);
        }
        if !self.focus.is_focused(window) {
            return Err(InputCallbackGate::FocusNotOwned);
        }
        let snapshot = self
            .attachment
            .handle()
            .input_snapshot()
            .map_err(|_| InputCallbackGate::SnapshotUnavailable)?;
        if snapshot.cleanup_pending || snapshot.cleanup_failed {
            return Err(InputCallbackGate::CleanupUnavailable);
        }
        Ok(())
    }

    pub(in crate::view) fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_menu_focus(window, cx);
        let focused = crate::native_view::is_window_effectively_active(window)
            && self.focus.is_focused(window);
        if self.was_focused && !focused {
            if self.active_drag.is_some() {
                self.finish_active_osr_drag(
                    window.mouse_position(),
                    gpui::Modifiers::default(),
                    true,
                    window,
                    cx,
                );
            }
            if self.attachment.native_context_menu().is_open() {
                self.cef_focus_accepted.set(false);
                self.right_mouse_down = false;
            } else {
                self.reset_input(InputResetReason::FocusLost);
            }
        }
        self.was_focused = focused;
    }
}
