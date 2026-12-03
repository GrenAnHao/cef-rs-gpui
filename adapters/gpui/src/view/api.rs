use super::*;

impl CefBrowser {
    pub fn set_on_popup(&mut self, handler: Option<PopupCallback>) {
        self.on_popup_epoch = self.on_popup_epoch.wrapping_add(1);
        self.attachment
            .handle()
            .set_popup_ui_listener_active(handler.is_some());
        self.on_popup = handler;
    }

    pub fn set_on_address_changed(&mut self, handler: Option<NavigationCallback>) {
        self.on_address_epoch = self.on_address_epoch.wrapping_add(1);
        self.on_address_changed = handler;
    }

    pub fn set_on_take_focus(&mut self, handler: Option<TakeFocusCallback>) {
        self.on_take_focus = handler;
    }

    pub fn set_on_shortcut(&mut self, handler: Option<ShortcutCallback>) {
        self.on_shortcut = handler;
    }

    pub fn set_on_js_message(&mut self, handler: Option<JsMessageCallback>) {
        self.on_js_message = handler;
    }

    pub fn set_on_eval_completed(&mut self, handler: Option<EvalCompletedCallback>) {
        self.on_eval_completed = handler;
    }

    pub fn execute_javascript(
        &self,
        script: impl Into<String>,
        frame_scope: JsFrameScope,
    ) -> Result<CommandId, ViewError> {
        if !self.token.is_live() {
            return Err(ViewError::RetiredBinding);
        }
        self.attachment
            .handle()
            .submit(BrowserCommand::ExecuteJavaScript {
                script: script.into(),
                frame_scope,
            })
            .map_err(ViewError::Input)
    }

    pub fn evaluate_script(
        &self,
        script: impl Into<String>,
        frame_scope: JsFrameScope,
        timeout_ms: u64,
    ) -> Result<EvalRequestId, ViewError> {
        if !self.token.is_live() {
            return Err(ViewError::RetiredBinding);
        }
        self.attachment
            .handle()
            .evaluate_script(script.into(), frame_scope, timeout_ms)
            .map_err(ViewError::Input)
    }

    pub fn evaluate_script_async(
        &self,
        script: impl Into<String>,
        frame_scope: JsFrameScope,
        timeout: Option<Duration>,
    ) -> crate::async_ops::AsyncOpFuture<Option<String>> {
        if !self.token.is_live() {
            return crate::async_ops::AsyncOpFuture::ready(Err(
                crate::async_ops::AsyncOpError::Closed,
            ));
        }
        let dur = timeout.unwrap_or(crate::async_ops::DEFAULT_ASYNC_OP_TIMEOUT);
        let timeout_ms = dur.as_millis().clamp(1, i64::MAX as u128) as u64;
        let id =
            match self
                .attachment
                .handle()
                .evaluate_script(script.into(), frame_scope, timeout_ms)
            {
                Ok(id) => id,
                Err(err) => {
                    return crate::async_ops::AsyncOpFuture::ready(Err(
                        crate::async_ops::AsyncOpError::Runtime(err),
                    ));
                }
            };
        match self.async_ops.begin_eval(id, Some(dur)) {
            Ok(fut) => fut,
            Err(err) => crate::async_ops::AsyncOpFuture::ready(Err(err)),
        }
    }

    pub fn get_source_async(
        &self,
        frame_scope: JsFrameScope,
        timeout: Option<Duration>,
    ) -> crate::async_ops::AsyncOpFuture<String> {
        if !self.token.is_live() {
            return crate::async_ops::AsyncOpFuture::ready(Err(
                crate::async_ops::AsyncOpError::Closed,
            ));
        }
        crate::async_ops::request_frame_text_async(
            &self.async_ops,
            self.attachment.runtime_bridge(),
            cef_rs_runtime::FrameTextKind::Source,
            frame_scope,
            timeout,
        )
    }

    pub fn get_text_async(
        &self,
        frame_scope: JsFrameScope,
        timeout: Option<Duration>,
    ) -> crate::async_ops::AsyncOpFuture<String> {
        if !self.token.is_live() {
            return crate::async_ops::AsyncOpFuture::ready(Err(
                crate::async_ops::AsyncOpError::Closed,
            ));
        }
        crate::async_ops::request_frame_text_async(
            &self.async_ops,
            self.attachment.runtime_bridge(),
            cef_rs_runtime::FrameTextKind::Text,
            frame_scope,
            timeout,
        )
    }

    pub fn wait_for_initial_load_async(
        &self,
        timeout: Option<Duration>,
    ) -> crate::async_ops::AsyncOpFuture<crate::async_ops::InitialLoadResult> {
        if !self.token.is_live() {
            return crate::async_ops::AsyncOpFuture::ready(Err(
                crate::async_ops::AsyncOpError::Closed,
            ));
        }
        let nav = self.attachment.handle().snapshot().navigation;
        let hint = (!nav.is_loading && !nav.address.is_empty()).then_some(
            crate::async_ops::InitialLoadResult {
                http_status_code: 200,
            },
        );
        self.async_ops.wait_for_initial_load(
            hint,
            Some(timeout.unwrap_or(crate::async_ops::DEFAULT_ASYNC_OP_TIMEOUT)),
        )
    }

    pub(in crate::view) fn latest_osr_frame(&self) -> Option<Arc<OwnedFrame>> {
        if let Some(slot) = self.image.as_ref()
            && let PresentedContent::GpuTexture(ref frame) = slot.content
        {
            return Some(Arc::clone(frame));
        }
        self.attachment.frame_source().snapshot().view.frame
    }

    pub fn capture_screenshot_bgra(
        &self,
        timeout: Option<Duration>,
    ) -> crate::async_ops::AsyncOpFuture<crate::async_ops::ScreenshotBgra> {
        if !self.token.is_live() {
            return crate::async_ops::AsyncOpFuture::ready(Err(
                crate::async_ops::AsyncOpError::Closed,
            ));
        }
        crate::async_ops::capture_osr_bgra(
            &self.async_ops,
            self.attachment.runtime_bridge(),
            self.latest_osr_frame(),
            timeout,
        )
    }

    pub fn capture_screenshot_png(
        &self,
        timeout: Option<Duration>,
    ) -> crate::async_ops::AsyncOpFuture<Vec<u8>> {
        if !self.token.is_live() {
            return crate::async_ops::AsyncOpFuture::ready(Err(
                crate::async_ops::AsyncOpError::Closed,
            ));
        }
        crate::async_ops::capture_osr_png(
            &self.async_ops,
            self.attachment.runtime_bridge(),
            self.latest_osr_frame(),
            timeout,
        )
    }

    pub fn post_js_message(&self, payload_json: impl Into<String>) -> Result<CommandId, ViewError> {
        if !self.token.is_live() {
            return Err(ViewError::RetiredBinding);
        }
        self.attachment
            .handle()
            .submit(BrowserCommand::PostJsMessage {
                payload_json: payload_json.into(),
            })
            .map_err(ViewError::Input)
    }

    pub fn set_zoom_level(&mut self, level: f64) -> Result<CommandId, ViewError> {
        self.check_live()?;
        let cmd_id = self
            .attachment
            .handle()
            .submit(BrowserCommand::SetZoomLevel(level))
            .map_err(ViewError::Input)?;
        if let Ok(milli) = zoom_level_to_milli(level) {
            let now = Instant::now();
            let clamped = level.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL);
            self.zoom_timeout_task = None;
            self.zoom_gate
                .commit_sent(clamped, self.latest_view_frame_seq, now, None);
            self.ux.zoom_level_milli = milli;
            self.pending_zoom = Some(PendingZoom {
                target_milli: milli,
                submitted_at: now,
            });
        }
        Ok(cmd_id)
    }

    pub fn step_zoom(&mut self, steps: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.check_window(window).is_err() || self.check_live().is_err() {
            return;
        }
        let base = if self.zoom_gate.is_busy() {
            self.zoom_gate.desired_zoom_level()
        } else {
            self.zoom_level()
        };
        let next = step_canonical_zoom_level(base, steps);
        let _ = self.apply_target_zoom(next, window, cx);
    }

    pub fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.check_window(window).is_err() || self.check_live().is_err() {
            return;
        }
        let _ = self.apply_target_zoom(0.0, window, cx);
    }

    pub(in crate::view) fn apply_target_zoom(
        &mut self,
        next_level: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let clamped = if next_level.is_finite() {
            next_level.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL)
        } else {
            return false;
        };
        let Ok(milli) = zoom_level_to_milli(clamped) else {
            return false;
        };
        let now = Instant::now();
        if let Some(level_to_send) =
            self.zoom_gate
                .plan_request(clamped, self.latest_view_frame_seq, now)
        {
            if self
                .attachment
                .handle()
                .submit_zoom_level_fast(level_to_send)
                .is_err()
            {
                return false;
            }
            self.zoom_timeout_task = None;
            self.zoom_gate
                .commit_sent(level_to_send, self.latest_view_frame_seq, now, None);
        } else if self.zoom_gate.has_deferred_tail() {
            self.arm_zoom_timeout_timer(now, window, cx);
        } else {
            self.zoom_timeout_task = None;
        }
        self.ux.zoom_level_milli = milli;
        self.pending_zoom = Some(PendingZoom {
            target_milli: milli,
            submitted_at: now,
        });
        cx.notify();
        window.refresh();
        true
    }

    pub(in crate::view) fn arm_zoom_timeout_timer(
        &mut self,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.zoom_timeout_task.is_some() {
            return;
        }
        let Some(sent_at) = self.zoom_gate.in_flight_since() else {
            return;
        };
        let remaining = ZOOM_IN_FLIGHT_TIMEOUT
            .saturating_sub(now.saturating_duration_since(sent_at))
            .saturating_add(Duration::from_millis(2));
        self.zoom_timeout_task = Some(cx.spawn_in(window, async move |weak, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = cx.update(|window, app| {
                let _ = weak.update(app, |view, cx| {
                    view.zoom_timeout_task = None;
                    view.flush_zoom_gate(window, cx);
                });
            });
        }));
    }

    pub(in crate::view) fn flush_zoom_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.check_window(window).is_err() || self.check_live().is_err() {
            self.zoom_timeout_task = None;
            self.zoom_gate.clear_in_flight();
            return;
        }
        let now = Instant::now();
        match self.zoom_gate.poll_flush(self.latest_view_frame_seq, now) {
            ZoomFlushAction::Idle => {}
            ZoomFlushAction::UnlockedNoTail => {
                self.zoom_timeout_task = None;
            }
            ZoomFlushAction::Dispatch { level, via_timeout } => {
                self.zoom_timeout_task = None;
                if self
                    .attachment
                    .handle()
                    .submit_zoom_level_fast(level)
                    .is_ok()
                {
                    self.zoom_gate.commit_sent(
                        level,
                        self.latest_view_frame_seq,
                        now,
                        Some(via_timeout),
                    );
                    if let Ok(milli) = zoom_level_to_milli(level) {
                        self.ux.zoom_level_milli = milli;
                        self.pending_zoom = Some(PendingZoom {
                            target_milli: milli,
                            submitted_at: now,
                        });
                    }
                    cx.notify();
                    window.refresh();
                } else {
                    self.zoom_gate.abort_deferred_tail();
                    self.pending_zoom = None;
                }
            }
        }
    }

    pub fn set_audio_muted(&mut self, muted: bool) -> Result<CommandId, ViewError> {
        self.check_live()?;
        self.attachment
            .handle()
            .submit(BrowserCommand::SetAudioMuted(muted))
            .map_err(ViewError::Input)
    }

    pub fn set_outbound_drag_pump(
        &mut self,
        pump: Option<crate::ole_drag::IntegratedPumpCallback>,
    ) {
        self.outbound_drag_pump = pump;
    }

    pub fn set_on_outbound_drag(&mut self, handler: Option<OutboundDragCallback>) {
        self.on_outbound_drag = handler;
    }

    pub fn finish_outbound_drag(
        &mut self,
        finish: OutboundDragFinish,
    ) -> Result<CommandId, ViewError> {
        self.check_live()?;
        let _ = self.outbound_drag.finish_in_flight(
            finish.drag_id,
            finish.x,
            finish.y,
            finish.operation,
        );
        self.input.borrow_mut().clear_held_buttons();
        self.click.borrow_mut().cancel();
        self.attachment
            .handle()
            .submit(BrowserCommand::FinishOutboundDrag(finish))
            .map_err(ViewError::Input)
    }

    pub fn set_accessibility_state(
        &mut self,
        state: CefFeatureState,
    ) -> Result<CommandId, ViewError> {
        self.check_live()?;
        if state != CefFeatureState::Enabled {
            self.ax_snapshot = None;
            self.attachment.ax_tree().clear();
        }
        self.attachment
            .handle()
            .submit(BrowserCommand::SetAccessibilityState(state))
            .map_err(ViewError::Input)
    }

    pub fn accessibility_snapshot(&self) -> Option<&AxTreeSnapshot> {
        self.ax_snapshot.as_ref()
    }

    pub fn set_pinch_zoom_enabled(&mut self, enabled: bool) {
        self.pinch_zoom_enabled = enabled;
    }

    pub fn pinch_zoom_enabled(&self) -> bool {
        self.pinch_zoom_enabled
    }

    pub fn set_ctrl_wheel_zoom_enabled(&mut self, enabled: bool) {
        self.ctrl_wheel_zoom_enabled = enabled;
    }

    pub fn ctrl_wheel_zoom_enabled(&self) -> bool {
        self.ctrl_wheel_zoom_enabled
    }

    pub fn set_surface_opacity(&mut self, opacity: f32) {
        self.surface_opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
    }

    pub fn surface_opacity(&self) -> f32 {
        self.surface_opacity
    }

    pub fn set_rotation_angle_deg(&mut self, degrees: f32) {
        self.rotation_angle_deg = if degrees.is_finite() {
            degrees.clamp(-180.0, 180.0)
        } else {
            0.0
        };
    }

    pub fn rotation_angle_deg(&self) -> f32 {
        self.rotation_angle_deg
    }

    pub fn set_nearest_neighbor_scaling(&mut self, nearest: bool) {
        self.nearest_neighbor_scaling = nearest;
    }

    pub fn nearest_neighbor_scaling(&self) -> bool {
        self.nearest_neighbor_scaling
    }

    pub fn set_fit_rotated_to_bounds(&mut self, fit: bool) {
        self.fit_rotated_to_bounds = fit;
    }

    pub fn fit_rotated_to_bounds(&self) -> bool {
        self.fit_rotated_to_bounds
    }

    pub fn set_transparent_backdrop(&mut self, transparent: bool) {
        self.transparent_backdrop = transparent;
    }

    pub fn transparent_backdrop(&self) -> bool {
        self.transparent_backdrop
    }

    pub fn hit_test_surface_point(&self, position_dip: (f32, f32)) -> Option<(i32, i32)> {
        translate_point_transformed(
            self.paint.borrow().surface_bounds,
            position_dip,
            self.rotation_angle_deg,
            self.fit_rotated_to_bounds,
            false,
        )
    }

    pub fn send_touch_event(&mut self, event: BrowserTouchEvent) -> Result<CommandId, ViewError> {
        self.check_live()?;
        let event = event.validate_and_normalize().map_err(ViewError::Input)?;
        self.attachment
            .handle()
            .submit(BrowserCommand::TouchEvent(event))
            .map_err(ViewError::Input)
    }

    pub(in crate::view) fn cancel_active_osr_drag_without_window(
        &mut self,
    ) -> Option<Arc<RenderImage>> {
        self.left_mouse_down = false;
        self.active_drag_flag.set(false);
        let Some(mut drag) = self.active_drag.take() else {
            return None;
        };
        let _ = self.outbound_drag.finish_in_flight(
            drag.drag_id,
            drag.last_view_point.0,
            drag.last_view_point.1,
            DragOperationMask::NONE,
        );
        let _ = self
            .attachment
            .handle()
            .submit(BrowserCommand::FinishOsrDrag(OsrDragFinish {
                drag_id: drag.drag_id,
                x: drag.last_view_point.0,
                y: drag.last_view_point.1,
                modifiers: MouseModifiers::default(),
                allow_drop: false,
            }));
        drag.preview_image.take()
    }

    pub(in crate::view) fn finish_active_osr_drag(
        &mut self,
        position: Point<Pixels>,
        modifiers: gpui::Modifiers,
        cancelled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.left_mouse_down = false;
        self.active_drag_flag.set(false);
        let Some(mut drag) = self.active_drag.take() else {
            return;
        };
        let inside_point = self.point(position, false);
        let (vx, vy) = inside_point
            .or_else(|| self.point(position, true))
            .unwrap_or(drag.last_view_point);
        let allow_drop =
            !cancelled && inside_point.is_some() && drag.current_op != DragOperationMask::NONE;
        let final_op = if allow_drop {
            drag.current_op.preferred_single_op()
        } else {
            DragOperationMask::NONE
        };
        let _ = self
            .outbound_drag
            .finish_in_flight(drag.drag_id, vx, vy, final_op);
        let _ = self
            .attachment
            .handle()
            .submit(BrowserCommand::FinishOsrDrag(OsrDragFinish {
                drag_id: drag.drag_id,
                x: vx,
                y: vy,
                modifiers: mouse_modifiers(modifiers),
                allow_drop,
            }));
        if let Some(img) = drag.preview_image.take() {
            let _ = drop_atlas_image(window, img);
        }
        self.input.borrow_mut().clear_held_buttons();
        self.click.borrow_mut().cancel();
        crate::native_view::set_window_drag_cursor(window, None);
        crate::native_view::update_surface_cursor(
            window,
            surface_cursor_key(self.browser),
            &self.native_cursor,
            self.surface_client_rect_px(),
            self.pointer_over_surface,
        );
        window.refresh();
        cx.notify();
    }

    pub(in crate::view) fn cancel_active_osr_drag_in_window(&mut self, window: &mut Window) {
        let img = self.cancel_active_osr_drag_without_window();
        if let Some(img) = img {
            let _ = drop_atlas_image(window, img);
        }
        self.input.borrow_mut().clear_held_buttons();
        self.click.borrow_mut().cancel();
        crate::native_view::set_window_drag_cursor(window, None);
        crate::native_view::update_surface_cursor(
            window,
            surface_cursor_key(self.browser),
            &self.native_cursor,
            self.surface_client_rect_px(),
            self.pointer_over_surface,
        );
        window.refresh();
    }

    pub(in crate::view) fn cancel_outbound_drags(&mut self) {
        self.outbound_drag_task.take();
        let _ = self.cancel_active_osr_drag_without_window();
        for finish in self.outbound_drag.cancel_all() {
            let _ = self
                .attachment
                .handle()
                .submit(BrowserCommand::FinishOutboundDrag(finish));
        }
    }

    pub(in crate::view) fn pointer_pinch(
        &mut self,
        event: &PinchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.pinch_zoom_enabled
            || self.check_window(window).is_err()
            || self.check_live().is_err()
        {
            return;
        }
        match event.phase {
            TouchPhase::Started | TouchPhase::Ended | TouchPhase::Cancelled => {}
            TouchPhase::Moved => {
                let base = if self.zoom_gate.is_busy() {
                    self.zoom_gate.desired_zoom_level()
                } else {
                    self.zoom_level()
                };
                if let Some(next) = compute_pinch_zoom(base, event.delta) {
                    let _ = self.apply_target_zoom(next, window, cx);
                }
            }
        }
    }
}
