use super::*;

impl CefBrowser {
    pub(in crate::view) fn point(
        &self,
        position: Point<Pixels>,
        outside: bool,
    ) -> Option<(i32, i32)> {
        translate_point_transformed(
            self.paint.borrow().surface_bounds,
            (f32::from(position.x), f32::from(position.y)),
            self.rotation_angle_deg,
            self.fit_rotated_to_bounds,
            outside,
        )
    }

    pub(in crate::view) fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(button) = input_button(event.button) else {
            return;
        };
        self.last_pointer_win_dip =
            Some((f32::from(event.position.x), f32::from(event.position.y)));
        if self.active_drag.is_some() {
            self.finish_active_osr_drag(event.position, event.modifiers, true, window, cx);
        }
        self.presses_received = self.presses_received.saturating_add(1);
        if self
            .check_window(window)
            .and_then(|_| self.check_live())
            .is_err()
            || !crate::native_view::is_window_effectively_active(window)
            || self.attachment.handle().snapshot().state != SessionState::Alive
        {
            return;
        }
        self.last_hover_dip = None;
        let Some((x, y)) = self.point(event.position, false) else {
            return;
        };
        let Ok(count) = u8::try_from(event.click_count) else {
            self.record_message("invalid platform click count".into());
            return;
        };
        if count == 0 {
            return;
        }
        // Match CefSharp OnMouseDown: fold clickCount > 3 to 1, and normalize
        // MBT_RIGHT to 1 so rapid right-clicks never interfere with context menu trigger.
        let count = normalize_click_count(button, count);
        let input_pending = self.input.borrow().pending();
        if input_pending {
            // The capture listener already marked this down as overflow.
            // Keep the original slot until the host explicitly retries it.
            return;
        }
        self.presses_forwarded = self.presses_forwarded.saturating_add(1);
        // Revoke a previous menu before a new browser gesture is posted.
        if let Some(b) = crate::menu::project(&self.menu) {
            b.geometry_changed();
        }
        self.focus.focus(window, cx);
        self.project_menu_focus(window, cx);
        self.was_focused = true;
        if button == InputButton::Right
            && self
                .attachment
                .native_context_menu()
                .was_active_within(NATIVE_CONTEXT_MENU_REOPEN_WINDOW)
        {
            self.cef_focus_accepted.set(false);
        }
        if self.ensure_cef_focus(window).is_err() {
            return;
        }
        let modifiers = mouse_modifiers(event.modifiers);
        if button == InputButton::Right
            && (self.last_hover_dip.is_none()
                || self
                    .attachment
                    .native_context_menu()
                    .was_active_within(NATIVE_CONTEXT_MENU_REOPEN_WINDOW))
        {
            let _ = self.send_input(
                InputKind::MouseMove {
                    x,
                    y,
                    leaving: false,
                    modifiers,
                },
                false,
                window,
            );
        }
        if button == InputButton::Left {
            let bounds = self.paint.borrow().surface_bounds;
            if let Err(error) = self.click.borrow_mut().begin(
                window_identity(window),
                bounds,
                (f32::from(event.position.x), f32::from(event.position.y)),
                modifiers,
                count,
            ) {
                self.record_message(error.to_string());
            }
        } else {
            self.click.borrow_mut().cancel();
        }
        let admitted = self.send_input(
            InputKind::MouseButton {
                x,
                y,
                button,
                up: false,
                click_count: count,
                modifiers,
            },
            false,
            window,
        );
        if button == InputButton::Left {
            self.left_mouse_down = admitted;
        } else if button == InputButton::Right {
            self.right_mouse_down = admitted;
        }
        cx.notify();
    }

    pub(in crate::view) fn pointer_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(button) = input_button(event.button) else {
            return;
        };
        self.last_pointer_win_dip =
            Some((f32::from(event.position.x), f32::from(event.position.y)));
        if button == InputButton::Left {
            self.left_mouse_down = false;
            if self.active_drag.is_some() {
                self.finish_active_osr_drag(event.position, event.modifiers, false, window, cx);
                return;
            }
            if self.active_drag_flag.get() {
                self.click.borrow_mut().cancel();
                return;
            }
        }
        let owned = self.input.borrow().owns_button(button);
        if button == InputButton::Right
            && !owned
            && !self.right_mouse_down
            && !self.input.borrow().pending()
            && self
                .attachment
                .native_context_menu()
                .was_active_within(NATIVE_CONTEXT_MENU_REOPEN_WINDOW)
        {
            // When CEF's native popup menu captured and swallowed WM_RBUTTONDOWN
            // at a new location to dismiss the old menu, GPUI receives only the
            // trailing orphan MouseUp(Right). Restore focus, sync cursor position,
            // and synthesize a clean right-click pair so the new menu opens directly.
            if self
                .check_window(window)
                .and_then(|_| self.check_live())
                .is_err()
                || self.attachment.handle().snapshot().state != SessionState::Alive
            {
                return;
            }
            let Some((x, y)) = self.point(event.position, false) else {
                return;
            };
            self.focus.focus(window, cx);
            self.project_menu_focus(window, cx);
            self.was_focused = true;
            self.cef_focus_accepted.set(false);
            if let Err(error) = self
                .attachment
                .handle()
                .submit(BrowserCommand::SetFocus(true))
            {
                self.record_message(format!("orphan right-up focus refused: {error:?}"));
                return;
            }
            self.input.borrow_mut().mark_focus();
            self.cef_focus_accepted.set(true);
            let modifiers = mouse_modifiers(event.modifiers);
            let _ = self.send_input(
                InputKind::MouseMove {
                    x,
                    y,
                    leaving: false,
                    modifiers,
                },
                false,
                window,
            );
            if self.send_input(
                InputKind::MouseButton {
                    x,
                    y,
                    button: InputButton::Right,
                    up: false,
                    click_count: 1,
                    modifiers,
                },
                false,
                window,
            ) {
                let _ = self.send_input(
                    InputKind::MouseButton {
                        x,
                        y,
                        button: InputButton::Right,
                        up: true,
                        click_count: 1,
                        modifiers,
                    },
                    false,
                    window,
                );
            }
            self.right_mouse_down = false;
            cx.notify();
            return;
        }
        if !owned && !self.input.borrow().pending() {
            if button == InputButton::Right {
                self.right_mouse_down = false;
            }
            return;
        }
        if button == InputButton::Right {
            self.right_mouse_down = false;
        }
        if self
            .check_window(window)
            .and_then(|_| self.check_live())
            .is_err()
            || (!owned && !crate::native_view::is_window_effectively_active(window))
        {
            self.reset_input(InputResetReason::FocusLost);
            return;
        }
        let coords = if button == InputButton::Right {
            self.point(event.position, false)
                .or_else(|| self.point(event.position, true))
        } else {
            self.point(event.position, true)
        };
        let Some((x, y)) = coords else {
            self.reset_input(InputResetReason::Rejected);
            return;
        };
        let Ok(count) = u8::try_from(event.click_count) else {
            self.reset_input(InputResetReason::Rejected);
            return;
        };
        if count == 0 {
            self.reset_input(InputResetReason::Rejected);
            return;
        }
        let count = normalize_click_count(button, count);
        let complete = if button == InputButton::Left {
            let bounds = self.paint.borrow().surface_bounds;
            self.click
                .borrow_mut()
                .finish(
                    window_identity(window),
                    bounds,
                    (f32::from(event.position.x), f32::from(event.position.y)),
                    mouse_modifiers(event.modifiers),
                )
                .ok()
                .flatten()
                .is_some()
        } else {
            false
        };
        let _ = self.send_input(
            InputKind::MouseButton {
                x,
                y,
                button,
                up: true,
                click_count: count,
                modifiers: mouse_modifiers(event.modifiers),
            },
            complete,
            window,
        );
        cx.notify();
    }

    pub(in crate::view) fn pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        owned_only: bool,
    ) {
        self.last_pointer_win_dip =
            Some((f32::from(event.position.x), f32::from(event.position.y)));
        if self.active_drag.is_some() || self.active_drag_flag.get() {
            return;
        }
        let held = self.input.borrow().held_button();
        if held != owned_only {
            return;
        }
        if self
            .check_window(window)
            .and_then(|_| self.check_live())
            .is_err()
        {
            return;
        }
        if !self.attachment.handle().is_fast_input_ready() {
            return;
        }
        if held
            && ((self.input.borrow().owns_button(InputButton::Left) && !self.left_mouse_down)
                || (event.pressed_button.is_none() && !os_any_mouse_button_down()))
        {
            if self.right_mouse_down || self.input.borrow().owns_button(InputButton::Right) {
                // Avoid dropping an in-flight right-click on micro-movement right before MouseUp(Right).
                return;
            }
            // A mouse move no longer reporting a pressed button (neither in
            // GPUI's event nor physically pressed — guarding against Win32
            // WM_NCMOUSEMOVE which clears pressed_button mid-drag) cannot
            // extend an owned drag; revoke it instead of leaving CEF pressed.
            self.reset_input(InputResetReason::FocusLost);
            return;
        }
        let Some((x, y)) = self.point(event.position, held) else {
            return;
        };
        if !held {
            if !self.pointer_over_surface {
                self.pointer_over_surface = true;
                crate::native_view::set_surface_cursor_hover(
                    window,
                    surface_cursor_key(self.browser),
                    true,
                );
            }
            let (sx, sy, _, _) = self.paint.borrow().surface_bounds;
            self.last_hover_dip = Some((
                f32::from(event.position.x) - sx,
                f32::from(event.position.y) - sy,
            ));
        } else {
            self.last_hover_dip = None;
        }
        let _ = self.input.borrow_mut().submit_mouse_move_fast(
            self.attachment.handle(),
            x,
            y,
            false,
            mouse_modifiers(event.modifiers),
        );
    }

    pub(in crate::view) fn drag_pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_pointer_win_dip =
            Some((f32::from(event.position.x), f32::from(event.position.y)));
        if self.active_drag.is_none() {
            return;
        }
        if self
            .check_window(window)
            .and_then(|_| self.check_live())
            .is_err()
        {
            self.finish_active_osr_drag(event.position, event.modifiers, true, window, cx);
            return;
        }
        if event.pressed_button.is_none() && !os_any_mouse_button_down() {
            self.finish_active_osr_drag(event.position, event.modifiers, true, window, cx);
            return;
        }
        let inside_pt = self.point(event.position, false);
        let view_pt = inside_pt.or_else(|| self.point(event.position, true));
        let cursor_win_dip = (f32::from(event.position.x), f32::from(event.position.y));
        let Some(drag) = self.active_drag.as_mut() else {
            return;
        };
        drag.cursor_win_dip = cursor_win_dip;
        let next_pt = view_pt.unwrap_or(drag.last_view_point);
        drag.last_view_point = next_pt;
        let now_in_view = inside_pt.is_some();
        let left_view = drag.in_view && !now_in_view;
        drag.in_view = now_in_view;
        if left_view {
            drag.current_op = DragOperationMask::NONE;
            crate::native_view::set_window_drag_cursor(window, Some(DragOperationMask::NONE));
        }
        let drag_id = drag.drag_id;
        let _ = self.attachment.handle().submit_osr_drag_move_fast(
            drag_id,
            next_pt.0,
            next_pt.1,
            mouse_modifiers(event.modifiers),
            now_in_view,
        );
        window.refresh();
        cx.notify();
    }

    pub(in crate::view) fn drag_pointer_leave(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.active_drag.as_mut() else {
            return;
        };
        if !drag.in_view {
            return;
        }
        drag.in_view = false;
        drag.current_op = DragOperationMask::NONE;
        let drag_id = drag.drag_id;
        let (x, y) = drag.last_view_point;
        crate::native_view::set_window_drag_cursor(window, Some(DragOperationMask::NONE));
        let _ = self.attachment.handle().submit_osr_drag_move_fast(
            drag_id,
            x,
            y,
            MouseModifiers::default(),
            false,
        );
        window.refresh();
        cx.notify();
    }

    pub(in crate::view) fn pointer_leave(&mut self, window: &Window) {
        if self.active_drag.is_some()
            || self.input.borrow().held_button()
            || self
                .check_window(window)
                .and_then(|_| self.check_live())
                .is_err()
        {
            return;
        }
        let snapshot = self.attachment.handle().snapshot();
        if snapshot.state != SessionState::Alive
            || snapshot.renderer.state == RendererState::Terminated
        {
            return;
        }
        self.last_hover_dip = None;
        self.ux.tooltip.clear();
        let (x, y, w, h) = self.paint.borrow().surface_bounds;
        if w > 0. && h > 0. && [x, y, w, h].into_iter().all(f32::is_finite) {
            let _ = self.send_input(
                InputKind::MouseMove {
                    x: (w / 2.) as i32,
                    y: (h / 2.) as i32,
                    leaving: true,
                    modifiers: MouseModifiers::default(),
                },
                false,
                window,
            );
        }
    }

    pub(in crate::view) fn pointer_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .check_window(window)
            .and_then(|_| self.check_live())
            .is_err()
        {
            return;
        }
        if !self.attachment.handle().is_fast_input_ready() {
            return;
        }
        let Some((x, y)) = self.point(event.position, false) else {
            return;
        };
        if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.scroll_accumulator.reset();
        }
        if self.ctrl_wheel_zoom_enabled && event.modifiers.control {
            let notch_delta = match event.delta {
                ScrollDelta::Lines(delta) => delta.y / keymap::DEFAULT_WHEEL_SCROLL_LINES,
                ScrollDelta::Pixels(delta) => f32::from(delta.y) / 100.0,
            };
            if notch_delta.is_finite() && notch_delta != 0.0 {
                let now = Instant::now();
                let expired = self
                    .ctrl_wheel_last_at
                    .is_some_and(|t| now.saturating_duration_since(t) > Duration::from_millis(400));
                let reversed = (self.ctrl_wheel_zoom_notches > 0.0 && notch_delta < 0.0)
                    || (self.ctrl_wheel_zoom_notches < 0.0 && notch_delta > 0.0);
                if expired || reversed {
                    self.ctrl_wheel_zoom_notches = 0.0;
                }
                self.ctrl_wheel_last_at = Some(now);
                self.ctrl_wheel_zoom_notches += notch_delta;
                let whole_steps = self.ctrl_wheel_zoom_notches.trunc() as i32;
                if whole_steps != 0 {
                    self.ctrl_wheel_zoom_notches -= whole_steps as f32;
                    self.step_zoom(whole_steps, window, cx);
                }
            }
            return;
        }
        let (mut delta_x, mut delta_y) = match event.delta {
            ScrollDelta::Lines(delta) => {
                self.scroll_accumulator.accumulate_lines((delta.x, delta.y))
            }
            ScrollDelta::Pixels(delta) => self
                .scroll_accumulator
                .accumulate_pixels((f32::from(delta.x), f32::from(delta.y))),
        };
        if event.modifiers.shift && delta_x == 0 && delta_y != 0 {
            delta_x = delta_y;
            delta_y = 0;
        }
        if delta_x == 0 && delta_y == 0 {
            return;
        }
        let _ = self.input.borrow_mut().submit_mouse_wheel_fast(
            self.attachment.handle(),
            x,
            y,
            delta_x,
            delta_y,
            mouse_modifiers(event.modifiers),
        );
    }

    pub(crate) fn native_key_down(
        &mut self,
        key: NativeKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NativeDownAdmission {
        if key.vk == 0x1B && self.active_drag.is_some() {
            self.finish_active_osr_drag(
                window.mouse_position(),
                gpui::Modifiers::default(),
                true,
                window,
                cx,
            );
            return NativeDownAdmission::ConsumedByHostGesture;
        }
        self.input
            .borrow_mut()
            .note_callback_entered(InputCallback::KeyDown);
        if let Err(gate) = self.ensure_cef_focus(window) {
            self.input
                .borrow_mut()
                .note_callback_rejected(InputCallback::KeyDown, gate);
            return NativeDownAdmission::Refused;
        }
        // The bridge needs an explicit *actual lane outcome*: a deferred raw
        // key holds the only pending slot but must not generate a later CHAR.
        let result = self.input.borrow_mut().submit_with_epoch(
            self.attachment.handle(),
            window_identity(window),
            key.kind(),
            false,
            None,
            None,
        );
        match result {
            Ok((InputAdmission::Admitted(effect), epoch)) => {
                self.apply_mirror(effect);
                NativeDownAdmission::Admitted(epoch)
            }
            Ok((InputAdmission::Deferred, epoch)) => NativeDownAdmission::Deferred(epoch),
            Err(error) => {
                self.clear_local_input();
                self.record_message(format!("native key admission refused: {error:?}"));
                NativeDownAdmission::Refused
            }
            Ok((InputAdmission::Idle | InputAdmission::AdmittedAndReset, _)) => {
                unreachable!("initial native submit is not a retry")
            }
        }
    }

    pub(in crate::view) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A live native service intercepts real down *before* GPUI shortcut
        // pending/replay and forwards it above. Exempt host shortcuts deliberately
        // stay in GPUI and must not leak into Chromium through this listener.
        if self
            .native_keyboard
            .as_ref()
            .and_then(|service| service.upgrade())
            .is_some_and(|service| service.is_active())
        {
            return;
        }
        if self.active_drag.is_some() && event.keystroke.key.eq_ignore_ascii_case("escape") {
            self.finish_active_osr_drag(
                window.mouse_position(),
                event.keystroke.modifiers,
                true,
                window,
                cx,
            );
            return;
        }
        self.input
            .borrow_mut()
            .note_callback_entered(InputCallback::KeyDown);
        if let Err(gate) = self.ensure_cef_focus(window) {
            self.input
                .borrow_mut()
                .note_callback_rejected(InputCallback::KeyDown, gate);
            return;
        }
        let Some(code) = keymap::windows_key_code(&event.keystroke.key) else {
            return;
        };
        let _ = self.send_input(
            InputKind::Key {
                windows_key_code: code,
                native_key_code: code,
                up: false,
                repeat: event.is_held,
                system: event.keystroke.modifiers.alt,
                modifiers: mouse_modifiers(event.keystroke.modifiers),
            },
            false,
            window,
        );
        // WM_CHAR / WM_IME_COMPOSITION is routed only through EntityInputHandler.
    }

    pub(in crate::view) fn key_up(&mut self, event: &KeyUpEvent, window: &Window) {
        let native = self
            .native_keyboard
            .as_ref()
            .and_then(|service| service.upgrade())
            .filter(|service| service.is_active());
        let claimed = native
            .as_ref()
            .and_then(|service| claim_up(service, self.browser, window, event));
        if native.is_some() && claimed.is_none() {
            // Original host exceptions are not browser input. No value-based
            // pairing of an ordinary GPUI event to a raw Win32 key is allowed.
            return;
        }
        self.input
            .borrow_mut()
            .note_callback_entered(InputCallback::KeyUp);
        if let Err(gate) = self.ensure_cef_focus(window) {
            self.input
                .borrow_mut()
                .note_callback_rejected(InputCallback::KeyUp, gate);
            return;
        }
        let kind = if let Some(native) = claimed {
            native.kind()
        } else {
            let Some(code) = keymap::windows_key_code(&event.keystroke.key) else {
                return;
            };
            InputKind::Key {
                windows_key_code: code,
                native_key_code: code,
                up: true,
                repeat: false,
                system: event.keystroke.modifiers.alt,
                modifiers: mouse_modifiers(event.keystroke.modifiers),
            }
        };
        let _ = self.send_input_epoch(
            kind,
            false,
            None,
            window,
            claimed.and_then(|key| key.expected_epoch),
        );
    }
}
