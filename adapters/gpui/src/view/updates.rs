use super::*;

impl CefBrowser {
    pub(in crate::view) fn check_window(&self, window: &Window) -> Result<(), ViewError> {
        if window.window_handle() == self.window_handle {
            return Ok(());
        }
        let error = ViewError::WrongWindow {
            expected: self.window_handle.window_id().as_u64(),
            actual: window_identity(window),
        };
        self.record_error(&error);
        Err(error)
    }

    pub(in crate::view) fn check_live(&mut self) -> Result<(), ViewError> {
        if self.token.is_live() {
            return Ok(());
        }
        // Retirement is terminal: no snapshot retry can repair it.
        self.needs_resync = false;
        self.reset_input(InputResetReason::Closing);
        let error = ViewError::RetiredBinding;
        self.record_error(&error);
        Err(error)
    }

    /// Advances the paint revision after a committed atlas change. Checked
    /// overflow permanently retires the token; the caller never revives old
    /// pixels in that case.
    pub(in crate::view) fn advance_binding(&mut self) -> Result<(), ViewError> {
        match self.token.advance() {
            Ok(()) => {
                self.binding_revision = self.binding_revision.saturating_add(1);
                Ok(())
            }
            Err(BindingError::Exhausted) => {
                self.reset_input(InputResetReason::Closing);
                let error = ViewError::BindingExhausted;
                self.record_error(&error);
                Err(error)
            }
        }
    }

    /// Takes the displayed slot, attempts the atlas removal through the shared
    /// transactional helper, and resets metadata only after success.
    ///
    /// This intentionally does not consult token liveness: close/release
    /// cleanup must still remove an atlas entry after retirement. Callers
    /// validate the original window id independently.
    pub(in crate::view) fn clear_image(&mut self, window: &mut Window) -> Result<(), ViewError> {
        match commit_image_change(&mut self.image, None, |old| drop_atlas_image(window, old)) {
            Ok(removed) => {
                if removed {
                    self.released_images = self.released_images.saturating_add(1);
                    self.advance_binding()?;
                    window.refresh();
                }
                Ok(())
            }
            Err(message) => Err(self.window_error(message)),
        }
    }

    pub(in crate::view) fn clear_popup(&mut self, window: &mut Window) -> Result<(), ViewError> {
        match commit_image_change(&mut self.popup_image, None, |old| {
            drop_atlas_image(window, old)
        }) {
            Ok(removed) => {
                if removed {
                    self.popup_released = self.popup_released.saturating_add(1);
                    self.advance_binding()?;
                    window.refresh();
                }
                Ok(())
            }
            Err(message) => Err(self.window_error(message)),
        }
    }

    /// Applies one authoritative mailbox update. The caller has already checked
    /// the fixed window and binding liveness and counted the update source.
    pub(in crate::view) fn apply_update(
        &mut self,
        window: &mut Window,
        update: FrameUpdate,
    ) -> Result<bool, ViewError> {
        if update.browser != self.browser {
            let error = ViewError::BrowserMismatch {
                expected: self.browser,
                actual: update.browser,
            };
            self.record_error(&error);
            self.needs_resync = false;
            return Err(error);
        }
        if update.closed {
            if self.active_drag.is_some() {
                self.cancel_active_osr_drag_in_window(window);
            }
            self.cancel_outbound_drags();
            crate::native_view::set_window_drag_cursor(window, None);
            self.zoom_timeout_task = None;
            self.zoom_gate.clear_in_flight();
            self.pointer_over_surface = false;
            self.attachment.cursor_slot().clear();
            crate::native_view::clear_surface_cursor(
                self.hwnd_raw,
                surface_cursor_key(self.browser),
            );
            self.reset_input(InputResetReason::Closing);
            let invalidate = self.popup_visible && self.popup_image.is_some();
            self.popup_visible = false;
            self.popup_invalid = true;
            let revision = if invalidate {
                self.advance_binding()
            } else {
                Ok(())
            };
            let view = self.clear_image(window);
            let popup = self.clear_popup(window);
            let result = revision.and(view).and(popup);
            self.needs_resync = result.is_err() && self.token.is_live();
            if result.is_ok() {
                self.token.retire();
            }
            return result.map(|_| false);
        }
        let view = self.apply_view_update(window, &update);
        let view_retry = self.needs_resync;
        let target_matches = self
            .viewport_context
            .is_some_and(|target| source_matches_viewport(&update, target));
        let popup = if update.view.visible && target_matches {
            self.apply_popup_update(window, &update.popup)
        } else {
            let had_image = self.popup_image.is_some();
            let invalidate = self.popup_visible && had_image;
            self.popup_visible = false;
            self.popup_invalid = true;
            let revision = if invalidate {
                self.advance_binding()
            } else {
                Ok(())
            };
            let clear = self.clear_popup(window);
            revision.and(clear).map(|_| invalidate || had_image)
        };
        self.needs_resync =
            (view_retry || popup.is_err() || !target_matches) && self.token.is_live();
        match (view, popup) {
            (Err(error), _) | (_, Err(error)) => Err(error),
            (Ok(view_changed), Ok(popup_changed)) => Ok(view_changed || popup_changed),
        }
    }

    /// Synchronous local eligibility boundary, before this frame can paint.
    /// Async SetViewport admission alone cannot revoke an old popup. Snapshot
    /// here is read-only (no mailbox acknowledgement) after window/token checks.
    pub(in crate::view) fn reconcile_popup_context(
        &mut self,
        next: Viewport,
        geometry: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PaintStamp, ViewError> {
        self.check_window(window)?;
        self.check_live()?;
        let geometry = bounds_dip(geometry);
        let geometry_changed = input_geometry_changed(self.surface_geometry, geometry);
        if self.viewport_context != Some(next) || geometry_changed {
            let changed = geometry_changed
                || self.viewport_context.is_some()
                || self.paint.borrow().scale_factor != next.scale;
            self.viewport_context = Some(next);
            self.surface_geometry = Some(geometry);
            if changed {
                if self.active_drag.is_some() {
                    self.cancel_active_osr_drag_in_window(window);
                }
                if let Some(b) = crate::menu::project(&self.menu) {
                    b.geometry_changed();
                }
                self.reset_input(InputResetReason::FocusLost);
            }
            if changed {
                let had_popup = self.popup_visible || self.popup_image.is_some();
                self.popup_visible = false;
                self.popup_invalid = true;
                if had_popup {
                    // Revoke popup closures before attempting a fallible atlas removal.
                    self.advance_binding()?;
                    let clear = self.clear_popup(window);
                    cx.notify();
                    self.needs_resync = true;
                    clear?;
                } else {
                    self.needs_resync = true;
                }
            }
            let snapshot = self.attachment.frame_source().snapshot();
            // Use the exact producer-applied context, never command admission
            // or a scale inferred from equal ceil pixel dimensions. Returning
            // to an unchanged applied target can restore without a new epoch.
            if snapshot.browser != self.browser {
                let error = ViewError::BrowserMismatch {
                    expected: self.browser,
                    actual: snapshot.browser,
                };
                self.record_error(&error);
                return Err(error);
            }
            if source_matches_viewport(&snapshot, next) {
                self.resync_attempts = self.resync_attempts.saturating_add(1);
                let restored = self.apply_update(window, snapshot)?;
                if changed || restored {
                    cx.notify();
                }
            } else {
                self.needs_resync = true;
            }
        }
        self.token.stamp().ok_or(ViewError::RetiredBinding)
    }

    pub(in crate::view) fn apply_popup_update(
        &mut self,
        window: &mut Window,
        popup: &SurfaceSnapshot,
    ) -> Result<bool, ViewError> {
        let bounds = (
            popup.bounds.x,
            popup.bounds.y,
            popup.bounds.width,
            popup.bounds.height,
        );
        let state_changed = self.popup_generation != popup.generation
            || self.popup_bounds != bounds
            || self.popup_visible != popup.visible;
        let had_image = self.popup_image.is_some();
        let changed = popup_requires_clear(
            self.popup_generation,
            self.popup_bounds,
            popup.generation,
            bounds,
            popup.visible,
        );
        self.popup_invalid |= changed;
        self.popup_generation = popup.generation;
        self.popup_bounds = bounds;
        self.popup_visible = popup.visible;
        // Revoke already-built paint closures even if the atlas clear fails.
        if changed && self.popup_image.is_some() {
            self.advance_binding()?;
        }
        if self.popup_invalid
            || self
                .popup_image
                .as_ref()
                .is_some_and(|slot| slot.generation != popup.generation)
        {
            self.popup_invalid = true;
            self.clear_popup(window)?;
            self.popup_invalid = false;
        }
        let state_changed = state_changed || (had_image && self.popup_image.is_none());
        if !popup.visible {
            return Ok(state_changed);
        }
        let Some(frame) = popup.frame.as_ref() else {
            return Ok(state_changed);
        };
        if !surface_frame_is_current(self.browser, popup, &frame.info, SurfaceKind::Popup) {
            return Ok(state_changed);
        }
        if self.popup_image.as_ref().is_some_and(|slot| {
            slot.generation == popup.generation && slot.sequence == frame.info.sequence
        }) {
            return Ok(state_changed);
        }
        let candidate = image_slot_from_surface(frame, SurfaceKind::Popup).map_err(|error| {
            let error = ViewError::Image(error);
            self.record_error(&error);
            error
        })?;
        match commit_image_change(&mut self.popup_image, Some(candidate), |old| {
            drop_atlas_image(window, old)
        }) {
            Ok(removed) => {
                if removed {
                    self.popup_released = self.popup_released.saturating_add(1);
                }
                self.popup_created = self.popup_created.saturating_add(1);
                self.advance_binding()?;
                window.refresh();
                if crate::native_view::is_window_in_sizemove(window) {
                    crate::native_view::request_sizemove_present(window);
                }
                Ok(true)
            }
            Err(message) => Err(self.window_error(message)),
        }
    }

    pub(in crate::view) fn apply_view_update(
        &mut self,
        window: &mut Window,
        update: &FrameUpdate,
    ) -> Result<bool, ViewError> {
        if update.browser != self.browser {
            self.needs_resync = false;
            let error = ViewError::BrowserMismatch {
                expected: self.browser,
                actual: update.browser,
            };
            self.record_error(&error);
            return Err(error);
        }

        // The coordinator handled Closed before invoking either surface path.
        if let Some(b) = crate::menu::project(&self.menu) {
            b.visible(update.view.visible);
        }
        if !update.view.visible {
            if self.active_drag.is_some() {
                self.cancel_active_osr_drag_in_window(window);
            }
            self.reset_input(InputResetReason::FocusLost);
            // Hiding is recoverable: clear the atlas entry but keep the token
            // live so a later show can present again.
            self.needs_resync = false;
            match self.clear_image(window) {
                Ok(()) => Ok(false),
                Err(error) => {
                    self.needs_resync = self.token.is_live();
                    Err(error)
                }
            }
        } else {
            // Pending/new generations retain the old good image. Paint anchors
            // it at its original 1:1 size and clips it; only a successful new
            // conversion may replace it. Old pixels never acknowledge the new
            // target.
            let Some(frame) = update.view.frame.as_ref() else {
                self.needs_resync = false;
                return Ok(false);
            };
            if !frame_is_current(self.browser, &update.view, &frame.info) {
                // A callback for the previous target, or a token that lost the
                // race with a resize/close, is normal; the good current image
                // (if any) stays untouched.
                self.needs_resync = false;
                return Ok(false);
            }
            if self.image.as_ref().is_some_and(|slot| {
                slot.generation == update.view.generation && slot.sequence == frame.info.sequence
            }) {
                self.needs_resync = false;
                return Ok(false);
            }

            let mut candidate = match image_slot_from_frame(frame) {
                Ok(candidate) => candidate,
                Err(error) => {
                    // The old good image is untouched. One explicit follow-up
                    // consume may snapshot again; no automatic wake is started.
                    self.needs_resync = true;
                    let error = ViewError::Image(error);
                    self.record_error(&error);
                    return Err(error);
                }
            };
            candidate.captured_scale = update.viewport.map(|v| v.scale);

            match commit_image_change(&mut self.image, Some(candidate), |old| {
                drop_atlas_image(window, old)
            }) {
                Ok(removed) => {
                    if removed {
                        self.released_images = self.released_images.saturating_add(1);
                    }
                    self.created_images = self.created_images.saturating_add(1);
                    self.latest_view_frame_seq =
                        self.latest_view_frame_seq.max(frame.info.sequence);
                    self.needs_resync = false;
                    self.in_flight_viewport.set(None);
                    if crate::native_view::is_window_in_sizemove(window)
                        && !self.minimized_hidden.get()
                        && let Some(latest_vp) = self.viewport_context
                        && self.sent_viewport.get() != Some(latest_vp)
                        && self.attachment.handle().snapshot().state == SessionState::Alive
                        && self
                            .attachment
                            .handle()
                            .submit(BrowserCommand::SetViewport(latest_vp))
                            .is_ok()
                    {
                        self.sent_viewport.set(Some(latest_vp));
                        self.in_flight_viewport
                            .set(Some((latest_vp, std::time::Instant::now())));
                    }
                    self.advance_binding()?;
                    window.refresh();
                    if crate::native_view::is_window_in_sizemove(window) {
                        crate::native_view::request_sizemove_present(window);
                    }
                    Ok(true)
                }
                Err(message) => {
                    // The new candidate was dropped and the old image/meta were
                    // restored. The next explicit consume may snapshot-retry.
                    self.needs_resync = true;
                    Err(self.window_error(message))
                }
            }
        }
    }

    /// Detaches the displayed owner into data-only cleanup state, retires the
    /// token, and defers exactly one atlas removal attempt.
    ///
    /// Window routing is by the original `AnyWindowHandle`, never by a strong
    /// Entity. The deferred callback runs at the end of the current effect
    /// cycle, after any entity/window currently on the stack is returned. A
    /// window that is already closed has had its atlas destroyed by GPUI, so
    /// the callback then only drops the CPU owner; no atlas removal is reported
    /// as successful in that case, and no loop or timer is created.
    pub(in crate::view) fn release_on_entity_release(
        &mut self,
        app: &mut App,
        window_handle: AnyWindowHandle,
    ) {
        self.clear_callbacks_and_filters();
        let drag_image = self.cancel_active_osr_drag_without_window();
        self.cancel_outbound_drags();
        self.zoom_timeout_task = None;
        self.zoom_gate.clear_in_flight();
        self.pointer_over_surface = false;
        self.pending_zoom = None;
        self.ax_snapshot = None;
        self.attachment.ax_tree().clear();
        self.attachment.cursor_slot().clear();
        self.attachment.native_context_menu().clear();
        crate::native_view::clear_surface_cursor(self.hwnd_raw, surface_cursor_key(self.browser));
        self.reset_input(InputResetReason::Closing);
        self.async_ops.retire_and_cancel_all();
        self.token.retire();
        self.needs_resync = false;
        let view = self.image.take();
        let popup = self.popup_image.take();
        let has_cpu = [&view, &popup]
            .into_iter()
            .flatten()
            .any(|slot| matches!(slot.content, PresentedContent::CpuImage(_)))
            || drag_image.is_some();
        if !has_cpu {
            // GpuTexture leases drop immediately here with no GPUI atlas entry to remove.
            return;
        }
        let diagnostics = self.paint.clone();
        app.defer(move |app| {
            let result = window_handle.update(app, |_, window, _| {
                if window.window_handle() != window_handle {
                    return Err("deferred image cleanup reached a foreign window".to_owned());
                }
                let mut error = None;
                for slot in [view, popup].into_iter().flatten() {
                    if let PresentedContent::CpuImage(image) = slot.content
                        && let Err(message) = drop_atlas_image(window, image)
                    {
                        error.get_or_insert(message);
                    }
                }
                if let Some(drag_image) = drag_image
                    && let Err(message) = drop_atlas_image(window, drag_image)
                {
                    error.get_or_insert(message);
                }
                error.map_or(Ok(()), Err)
            });
            let unexpected = match result {
                Ok(Ok(())) => None,
                Ok(Err(message)) => Some(message),
                // Fixed GPUI flushes deferred effects after returning windows to
                // the App. A missing closed window is a distinct, normal atlas
                // destruction boundary, not a successful drop_image call.
                Err(_) if !app.windows().contains(&window_handle) => None,
                Err(error) => Some(format!(
                    "deferred image cleanup could not access an open window: {error:#}"
                )),
            };
            if let Some(message) = unexpected {
                diagnostics.borrow_mut().last_error = Some(message);
            }
            // No retry task, retained Entity, or synthetic released_images
            // increment. Implicit teardown diagnostics are best effort; this
            // does not promise an observer API after the Entity has gone away.
        });
    }
}
