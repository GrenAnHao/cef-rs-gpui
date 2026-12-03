use super::*;

impl CefBrowser {
    pub(in crate::view) fn send_input(
        &mut self,
        kind: InputKind,
        accepted_click: bool,
        window: &Window,
    ) -> bool {
        self.send_input_with_mirror(kind, accepted_click, None, window)
    }

    pub(in crate::view) fn send_input_with_mirror(
        &mut self,
        kind: InputKind,
        accepted_click: bool,
        mirror: Option<MirrorEffect>,
        window: &Window,
    ) -> bool {
        self.send_input_epoch(kind, accepted_click, mirror, window, None)
    }

    pub(in crate::view) fn send_input_epoch(
        &mut self,
        kind: InputKind,
        accepted_click: bool,
        mirror: Option<MirrorEffect>,
        window: &Window,
        expected_epoch: Option<u64>,
    ) -> bool {
        let is_transient = crate::input::is_transient_pointer_input(&kind);
        let result = {
            let mut lane = self.input.borrow_mut();
            match expected_epoch {
                Some(epoch) => lane
                    .submit_with_epoch(
                        self.attachment.handle(),
                        window_identity(window),
                        kind,
                        accepted_click,
                        mirror,
                        Some(epoch),
                    )
                    .map(|(admission, _)| admission),
                None => lane.submit(
                    self.attachment.handle(),
                    window_identity(window),
                    kind,
                    accepted_click,
                    mirror,
                ),
            }
        };
        match result {
            Ok(InputAdmission::Admitted(effect)) => self.apply_mirror(effect),
            Ok(InputAdmission::Deferred) => return true,
            Ok(InputAdmission::AdmittedAndReset | InputAdmission::Idle) => {
                unreachable!("submit is not a retry")
            }
            Err(error) => {
                // Overflow retains the original pending slot, but no later
                // local composition is presented as though it was accepted.
                // Dropped transient pointer samples under backpressure must not
                // disturb active composition/IME state.
                if !(is_transient && error == EngineError::Backpressure)
                    && !expected_epoch.is_some_and(|epoch| {
                        self.attachment
                            .handle()
                            .input_snapshot()
                            .is_ok_and(|s| s.epoch != epoch)
                    })
                {
                    self.clear_local_input();
                }
                self.record_message(format!("input admission refused: {error:?}"));
                return false;
            }
        }
        true
    }

    pub(in crate::view) fn file_target(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
    ) -> Result<(i32, i32), EngineError> {
        // External hover may target an inactive window; OS keyboard focus is not drag eligibility.
        if self
            .check_window(window)
            .and_then(|_| self.check_live())
            .is_err()
            || self.attachment.handle().snapshot().state != SessionState::Alive
            || self.attachment.handle().snapshot().renderer.state == RendererState::Terminated
        {
            return Err(EngineError::NotReady);
        }
        let hitbox = self.file_hitbox.borrow().clone();
        let Some((stamp, hitbox)) = hitbox else {
            return Err(EngineError::NotReady);
        };
        if !self.token.permits(stamp, window_identity(window))
            || !hitbox.is_hovered_at(position, window)
        {
            return Err(EngineError::NotReady);
        }
        self.point(position, false)
            .ok_or(EngineError::InvalidRequest)
    }

    pub(in crate::view) fn send_file_input(
        &mut self,
        kind: InputKind,
        epoch: u64,
        window: &Window,
    ) -> Result<(), EngineError> {
        let result = self.input.borrow_mut().submit_with_epoch(
            self.attachment.handle(),
            window_identity(window),
            kind,
            false,
            None,
            Some(epoch),
        );
        match result {
            Ok((InputAdmission::Admitted(None), accepted_epoch)) if accepted_epoch == epoch => {
                Ok(())
            }
            Ok(_) => Err(EngineError::InvalidRequest), // File events must NEVER enter the retry slot.
            Err(error) => {
                self.record_message(format!("file input refused: {error:?}"));
                Err(error)
            }
        }
    }

    pub(in crate::view) fn cancel_file_drag(&mut self) {
        let Some(gesture) = self.file_drag.as_mut() else {
            return;
        };
        gesture.cancelled = true;
        let epoch = gesture.epoch;
        let Ok(snapshot) = self.attachment.handle().input_snapshot() else {
            self.record_message("file cancellation awaiting original input snapshot".into());
            return; // Keep the cancelled binding; never attach unknown old work to a new drag.
        };
        if snapshot.epoch != epoch || snapshot.cleanup_pending {
            self.file_drag = None;
            return; // The newer epoch/owned cleanup barrier must not be reset again.
        }
        self.input
            .borrow_mut()
            .abandon(self.attachment.handle(), InputResetReason::Rejected);
        if self.attachment.handle().input_snapshot().is_ok_and(|s| {
            s.epoch != epoch
                || s.cleanup_pending
                || (!s.file_drag_active && s.inflight == 0 && !s.native_execution_unconfirmed)
        }) {
            self.file_drag = None;
        }
    }

    pub(in crate::view) fn file_move(
        &mut self,
        event: &DragMoveEvent<ExternalPaths>,
        window: &Window,
    ) {
        let Ok((x, y)) = self.file_target(event.event.position, window) else {
            self.cancel_file_drag();
            return;
        };
        let Some(paths) = event.dragged_item().downcast_ref::<ExternalPaths>() else {
            self.cancel_file_drag();
            return;
        };
        let Ok(snapshot) = self.attachment.handle().input_snapshot() else {
            self.cancel_file_drag();
            return;
        };
        if self.input.borrow().pending() {
            self.reject_invalid_input();
            return;
        }
        if let Some(gesture) = self.file_drag.as_ref() {
            if gesture.cancelled
                || !gesture.matches_paths(paths.paths())
                || gesture.epoch != snapshot.epoch
            {
                self.cancel_file_drag();
                return;
            }
            // Only a subsequent real platform move may advance the gesture.
            // Waiting is observable; no task/timer retries this event.
            if let Err(error) = gesture.ready(&snapshot, false) {
                self.record_message(format!("file Over not ready: {error:?}"));
                if snapshot.cleanup_pending
                    || snapshot.cleanup_failed
                    || error == EngineError::InvalidRequest
                {
                    self.cancel_file_drag();
                }
                return;
            }
            if self
                .send_file_input(
                    InputKind::FileDragOver {
                        x,
                        y,
                        modifiers: MouseModifiers::default(),
                    },
                    snapshot.epoch,
                    window,
                )
                .is_ok()
            {
                if let Some(gesture) = self.file_drag.as_mut() {
                    gesture.over_admitted();
                }
            } else {
                self.cancel_file_drag();
            }
        } else {
            if self.file_fence.is_some()
                || snapshot.cleanup_pending
                || snapshot.cleanup_failed
                || snapshot.native_execution_unconfirmed
                || snapshot.inflight != 0
                || snapshot.file_drag_phase != FileDragPhase::Idle
                || snapshot.file_drag_active
                || snapshot.pressed_buttons != 0
                || snapshot.composition_active
            {
                self.record_message("file Enter not ready".into());
                return;
            }
            let paths = match FileDropPaths::copy_from_slice(paths.paths()) {
                Ok(paths) => paths,
                Err(error) => {
                    self.record_message(format!("file payload refused: {error:?}"));
                    return;
                }
            };
            let Some(serial) = self.file_serial.checked_add(1) else {
                self.record_message("file gesture serial exhausted".into());
                return;
            };
            self.file_serial = serial;
            if self
                .send_file_input(
                    InputKind::FileDragEnter {
                        paths: paths.clone(),
                        x,
                        y,
                        modifiers: MouseModifiers::default(),
                    },
                    snapshot.epoch,
                    window,
                )
                .is_ok()
            {
                self.file_drag = Some(crate::file_drag::FileDragSession::new(
                    serial,
                    snapshot.epoch,
                    paths,
                ));
            }
        }
    }

    pub(in crate::view) fn file_drop(&mut self, paths: &ExternalPaths, window: &Window) {
        let Ok((x, y)) = self.file_target(window.mouse_position(), window) else {
            self.cancel_file_drag();
            return;
        };
        let Ok(snapshot) = self.attachment.handle().input_snapshot() else {
            self.cancel_file_drag();
            return;
        };
        let ready = self
            .file_drag
            .as_ref()
            .is_some_and(|s| s.matches_paths(paths.paths()) && s.ready(&snapshot, true).is_ok());
        if !ready || self.input.borrow().pending() {
            self.record_message("file Drop refused before confirmed original Over".into());
            self.cancel_file_drag();
            return;
        }
        if self
            .send_file_input(
                InputKind::FileDrop {
                    x,
                    y,
                    modifiers: MouseModifiers::default(),
                },
                snapshot.epoch,
                window,
            )
            .is_ok()
        {
            self.file_drag = None; // Admission only; actual effect remains Runtime/page-owned.
        } else {
            self.cancel_file_drag();
        }
    }

    pub(in crate::view) fn file_release_fence(&mut self, window: &Window) -> Option<u64> {
        self.check_window(window).ok()?;
        let serial = self.file_drag.as_ref()?.serial;
        if self.file_fence.is_some() {
            return None;
        }
        self.file_fence = Some(serial);
        Some(serial)
    }

    pub(in crate::view) fn finish_file_release(&mut self, serial: u64) {
        if self.file_fence != Some(serial) {
            return;
        }
        self.file_fence = None;
        if self.file_drag.as_ref().is_some_and(|s| s.serial == serial) {
            // Bubble drop did not consume this exact gesture (overlay/stopped propagation).
            self.cancel_file_drag();
        }
    }
}
