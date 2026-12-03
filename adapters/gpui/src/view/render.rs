use super::*;

impl Render for CefBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actual = window_identity(window);
        if window.window_handle() != self.window_handle {
            // Rendering in a foreign window would read this view's image and
            // paint it at the wrong surface; refuse and leave that window empty.
            self.note_rejected_paint(
                ViewError::WrongWindow {
                    expected: self.window_handle.window_id().as_u64(),
                    actual,
                }
                .to_string(),
            );
            return div().size_full().into_any_element();
        }
        if crate::native_view::is_window_in_sizemove(window)
            && !self.minimized_hidden.get()
            && self.token.is_live()
            && self.attachment.frame_source().has_pending_update()
            && let Some(update) = self.attachment.frame_source().take_update()
        {
            self.consumed_updates = self.consumed_updates.saturating_add(1);
            let _ = self.apply_update(window, update);
        }
        let Some(stamp) = self.token.stamp() else {
            self.note_rejected_paint(ViewError::RetiredBinding.to_string());
            return div().size_full().into_any_element();
        };
        if !self.token.permits(stamp, actual) {
            self.note_rejected_paint(ViewError::RetiredBinding.to_string());
            return div().size_full().into_any_element();
        }

        let backdrop_rgb = self
            .image
            .as_ref()
            .map_or(0xffffff, |slot| slot.backdrop_rgb);
        let surface_opacity = self.surface_opacity;
        let rotation_angle_deg = self.rotation_angle_deg;
        let nearest_neighbor_scaling = self.nearest_neighbor_scaling;
        let fit_rotated_to_bounds = self.fit_rotated_to_bounds;
        let use_opaque_backdrop = !self.transparent_backdrop
            && surface_opacity >= 1.0 - 1e-4
            && rotation_angle_deg.abs() <= 1e-4;
        let paint_frame = self.image.as_ref().map(|slot| PaintFrame {
            content: slot.content.clone(),
            sequence: slot.sequence,
            generation: slot.generation,
            captured_scale: slot.captured_scale,
            stamp,
        });
        let popup_frame = if self.popup_visible && !self.popup_invalid {
            self.popup_image.as_ref().map(|slot| PaintFrame {
                content: slot.content.clone(),
                sequence: slot.sequence,
                generation: slot.generation,
                captured_scale: None,
                stamp,
            })
        } else {
            None
        };
        let popup_bounds = self.popup_bounds;
        let file_hitbox = self.file_hitbox.clone();
        let diag_prepaint = self.paint.clone();
        let diag_paint = self.paint.clone();
        let diag_a11y = self.paint.clone();
        let ax_snapshot = self.ax_snapshot.clone().filter(|s| !s.nodes.is_empty());
        let token_prepaint = self.token.clone();
        let token_paint = self.token.clone();
        let expected_window = actual;
        let browser_key = surface_cursor_key(self.browser);
        let handle = self.attachment.handle().clone();
        let sent_viewport = self.sent_viewport.clone();
        let in_flight_viewport = self.in_flight_viewport.clone();
        let sent_screen_origin = self.sent_screen_origin.clone();
        let sent_client_offset = self.sent_client_offset.clone();
        let minimized_hidden = self.minimized_hidden.clone();
        let drop_surface_geometry = self.drop_surface_geometry.clone();

        let active_drag_op = self.active_drag.as_ref().map(|d| d.current_op);
        let drag_overlay = self.active_drag.as_ref().and_then(|d| {
            d.preview_image.as_ref().map(|img| DragPaintOverlay {
                cursor_win_dip: d.cursor_win_dip,
                preview_image: img.clone(),
                preview_size_dip: d.preview_size_dip,
                hotspot_dip: d.hotspot_dip,
            })
        });
        let drag_fallback_card = self.active_drag.as_ref().and_then(|d| {
            if d.preview_image.is_none() {
                d.fallback_label
                    .as_ref()
                    .map(|lbl| (d.cursor_win_dip.0, d.cursor_win_dip.1, lbl.clone()))
            } else {
                None
            }
        });
        let drag_flag_move = self.active_drag_flag.clone();

        self.sync_focus(window, cx);
        let focus = self.focus.clone();
        let input_paint = self.input.clone();
        let entity = cx.entity();
        let weak_down = entity.downgrade();
        let weak_up = weak_down.clone();
        let weak_move = weak_down.clone();
        let weak_context = weak_down.clone();
        let global_down = weak_down.clone();
        let root_div = div()
            .id(("cef-browser-input", cx.entity_id()))
            .relative()
            .size_full()
            .when(use_opaque_backdrop, |el| el.bg(gpui::rgb(backdrop_rgb)))
            .role(Role::WebView)
            .cursor(
                active_drag_op.map_or_else(|| cursor_style_for(self.ux.cursor), drag_cursor_style),
            )
            .track_focus(&focus)
            .on_any_mouse_down(move |event, window, app| {
                // Only eligible GPUI bubble/hitbox input may begin a click; an
                // overlaid host widget must not click through into CEF.
                if let Some(entity) = weak_down.upgrade() {
                    entity.update(app, |view, cx| view.pointer_down(event, window, cx));
                }
            })
            .on_drag_move::<ExternalPaths>(cx.listener(|view, event, window, _| {
                view.file_move(event, window);
            }))
            .on_drop::<ExternalPaths>(cx.listener(|view, paths, window, _| {
                view.file_drop(paths, window);
            }))
            .on_mouse_move(cx.listener(|view, event: &MouseMoveEvent, window, cx| {
                if view.active_drag.is_none()
                    && !view.active_drag_flag.get()
                    && !cx.has_active_drag()
                {
                    view.pointer_move(event, window, false);
                }
            }))
            .on_hover(cx.listener(|view, hovered: &bool, window, cx| {
                view.pointer_over_surface = *hovered;
                if view.active_drag.is_none() && !view.active_drag_flag.get() {
                    crate::native_view::set_surface_cursor_hover(
                        window,
                        surface_cursor_key(view.browser),
                        *hovered,
                    );
                }
                if !*hovered {
                    if view.active_drag.is_some() {
                        view.drag_pointer_leave(window, cx);
                    } else if !view.active_drag_flag.get() && !cx.has_active_drag() {
                        view.pointer_leave(window);
                    }
                }
            }))
            .on_scroll(cx.listener(|view, event: &ScrollEvent, window, cx| {
                view.pointer_scroll(event, window, cx);
            }))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                view.key_down(event, window, cx);
            }))
            .on_key_up(cx.listener(|view, event: &KeyUpEvent, window, _| {
                view.key_up(event, window);
            }))
            .on_pinch(cx.listener(|view, event: &PinchEvent, window, cx| {
                view.pointer_pinch(event, window, cx);
            }));
        let root_div = if let Some(snapshot) = ax_snapshot {
            root_div.a11y_synthetic_children(move |builder| {
                let diag = diag_a11y.borrow();
                crate::accessibility::project_ax_snapshot(
                    &snapshot,
                    (diag.surface_bounds.0, diag.surface_bounds.1),
                    diag.scale_factor,
                    builder,
                );
            })
        } else {
            root_div
        };
        root_div
            .child(
                canvas(
                    move |bounds, window, app| -> Option<PaintStamp> {
                        file_hitbox.borrow_mut().take();
                        let actual = window_identity(window);
                        if actual != expected_window || !token_prepaint.permits(stamp, actual) {
                            diag_prepaint.borrow_mut().reject_stamp(
                                &token_prepaint,
                                stamp,
                                actual,
                                expected_window,
                                "SetViewport",
                            );
                            return None;
                        }
                        let scale = window.scale_factor();
                        let next = match viewport_for(bounds, scale) {
                            Ok(next) => next,
                            Err(error) => {
                                diag_prepaint.borrow_mut().last_error = Some(error.to_string());
                                return None;
                            }
                        };
                        let Some(entity) = weak_context.upgrade() else {
                            return None;
                        };
                        let stamp = match entity.update(app, |view, cx| {
                            view.reconcile_popup_context(next, bounds, window, cx)
                        }) {
                            Ok(stamp) => stamp,
                            Err(error) => {
                                diag_prepaint.borrow_mut().last_error = Some(error.to_string());
                                return None;
                            }
                        };
                        {
                            let mut diag = diag_prepaint.borrow_mut();
                            let rect = bounds_dip(bounds);
                            diag.surface_bounds = rect;
                            diag.scale_factor = scale;
                            drop_surface_geometry.set((rect.0, rect.1, rect.2, rect.3, scale));
                            crate::native_view::update_surface_cursor_bounds(
                                window,
                                browser_key,
                                surface_bounds_to_px(rect, scale),
                            );
                        }
                        entity.update(app, |view, cx| view.refresh_ime(window, cx));
                        if !handle.is_fast_input_ready()
                            && handle.snapshot().state != SessionState::Alive
                        {
                            return Some(stamp);
                        }
                        // Public GPUI hitbox belongs to this actual prepaint frame.
                        // Capture drag_move bounds alone do not exclude host overlays.
                        if token_prepaint.permits(stamp, actual) {
                            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                            *file_hitbox.borrow_mut() = Some((stamp, hitbox));
                        }
                        let minimized = crate::native_view::is_gpui_window_minimized(window);
                        if minimized != minimized_hidden.get()
                            && handle
                                .submit(BrowserCommand::SetVisible(!minimized))
                                .is_ok()
                        {
                            minimized_hidden.set(minimized);
                        }
                        let in_sizemove = crate::native_view::is_window_in_sizemove(window);
                        if !in_sizemove || minimized {
                            in_flight_viewport.set(None);
                        }
                        let client_offset =
                            (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                        if sent_client_offset.get() != Some(client_offset)
                            && handle
                                .submit(BrowserCommand::SetClientOffset {
                                    x_dip: client_offset.0,
                                    y_dip: client_offset.1,
                                })
                                .is_ok()
                        {
                            sent_client_offset.set(Some(client_offset));
                        }
                        if !in_sizemove
                            && !minimized
                            && let Some((cx_px, cy_px)) =
                                crate::native_view::window_client_screen_origin(window)
                        {
                            let ox =
                                cx_px.saturating_add(
                                    (f32::from(bounds.origin.x) * scale).round() as i32
                                );
                            let oy =
                                cy_px.saturating_add(
                                    (f32::from(bounds.origin.y) * scale).round() as i32
                                );
                            let screen_origin = (ox, oy);
                            if sent_screen_origin.get() != Some(screen_origin)
                                && handle
                                    .submit(BrowserCommand::SetScreenOrigin {
                                        x_px: screen_origin.0,
                                        y_px: screen_origin.1,
                                    })
                                    .is_ok()
                            {
                                sent_screen_origin.set(Some(screen_origin));
                            }
                        }
                        if minimized || sent_viewport.get() == Some(next) {
                            return Some(stamp);
                        }
                        const IN_FLIGHT_VIEWPORT_TIMEOUT: std::time::Duration =
                            std::time::Duration::from_millis(180);
                        if in_sizemove
                            && let Some((inflight_vp, sent_at)) = in_flight_viewport.get()
                            && inflight_vp.scale == next.scale
                            && sent_at.elapsed() < IN_FLIGHT_VIEWPORT_TIMEOUT
                        {
                            return Some(stamp);
                        }
                        // Re-check immediately before handing the command to the
                        // Runtime: a retirement/replacement between render and
                        // prepaint must not post a stale viewport.
                        if !token_prepaint.permits(stamp, actual) {
                            let mut diag = diag_prepaint.borrow_mut();
                            diag.rejected_paints = diag.rejected_paints.saturating_add(1);
                            diag.last_error =
                                Some("SetViewport skipped: paint stamp was invalidated".to_owned());
                            return None;
                        }
                        // Owned command to the Runtime; no CEF object is touched here
                        // or in paint. Accepted values are remembered so a stable
                        // layout does not resubmit the same viewport every frame.
                        match handle.submit(BrowserCommand::SetViewport(next)) {
                            Ok(_) => {
                                sent_viewport.set(Some(next));
                                if in_sizemove {
                                    in_flight_viewport.set(Some((next, std::time::Instant::now())));
                                } else {
                                    in_flight_viewport.set(None);
                                }
                            }
                            Err(error) => {
                                diag_prepaint.borrow_mut().last_error =
                                    Some(format!("SetViewport rejected: {error:?}"));
                            }
                        }
                        Some(stamp)
                    },
                    move |bounds, prepaint_stamp: Option<PaintStamp>, window, app| {
                        // A paint-phase attempt is not confirmation GPUI installed a
                        // platform handler or delivered WM_CHAR to this entity.
                        if focus.is_focused(window) {
                            input_paint
                                .borrow_mut()
                                .note_focused_handler_paint_attempt();
                        }
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            app,
                        );
                        // Window capture receives outside release for an owned gesture;
                        // no overlay may start a new CEF gesture through these listeners.
                        let down = global_down.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, app| {
                            if phase == DispatchPhase::Capture {
                                if let Some(entity) = down.upgrade() {
                                    entity.update(app, |view, cx| {
                                        if view.active_drag.is_some() {
                                            view.finish_active_osr_drag(
                                                event.position,
                                                event.modifiers,
                                                true,
                                                window,
                                                cx,
                                            );
                                        }
                                        // An overlapping/overlay down invalidates an earlier held gesture.
                                        let has_ownership = {
                                            let input = view.input.borrow();
                                            input.held_button() || input.pending()
                                        };
                                        if has_ownership {
                                            let pending = view.input.borrow().pending();
                                            if pending {
                                                view.input.borrow_mut().note_overflow();
                                                view.clear_local_input();
                                            } else {
                                                view.reset_input(InputResetReason::FocusLost);
                                            }
                                        }
                                        view.click.borrow_mut().cancel();
                                        if !crate::native_view::is_window_effectively_active(window)
                                        {
                                            if view.attachment.native_context_menu().is_open() {
                                                view.cef_focus_accepted.set(false);
                                                view.right_mouse_down = false;
                                            } else {
                                                view.reset_input(InputResetReason::FocusLost);
                                            }
                                        }
                                    });
                                }
                            }
                        });
                        let file_exit = entity.downgrade();
                        window.on_mouse_event(move |event: &FileDropEvent, phase, window, app| {
                            if phase == DispatchPhase::Capture
                                && matches!(event, FileDropEvent::Exited | FileDropEvent::Ended)
                            {
                                let _ = file_exit.update(app, |view, _| {
                                    if view.check_window(window).is_ok() {
                                        view.cancel_file_drag();
                                    }
                                });
                            }
                        });
                        let file_up = entity.downgrade();
                        window.on_mouse_event(move |_event: &MouseUpEvent, phase, window, app| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let serial = file_up
                                .update(app, |view, _| view.file_release_fence(window))
                                .ok()
                                .flatten();
                            if let Some(serial) = serial {
                                let weak = file_up.clone();
                                // One finite post-dispatch fence, NOT an input retry/receiver consumer.
                                app.defer(move |app| {
                                    let _ = weak
                                        .update(app, |view, _| view.finish_file_release(serial));
                                });
                            }
                        });
                        let up = weak_up.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, app| {
                            if phase == DispatchPhase::Capture {
                                if let Some(entity) = up.upgrade() {
                                    entity
                                        .update(app, |view, cx| view.pointer_up(event, window, cx));
                                }
                            }
                        });
                        let moving = weak_move.clone();
                        let input_move = input_paint.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, app| {
                            if phase == DispatchPhase::Capture {
                                if drag_flag_move.get() {
                                    if let Some(entity) = moving.upgrade() {
                                        entity.update(app, |view, cx| {
                                            view.drag_pointer_move(event, window, cx)
                                        });
                                    }
                                } else if input_move.borrow().held_button()
                                    && !app.has_active_drag()
                                {
                                    if let Some(entity) = moving.upgrade() {
                                        entity.update(app, |view, _| {
                                            view.pointer_move(event, window, true)
                                        });
                                    }
                                }
                            }
                        });
                        let Some(prepaint_stamp) = prepaint_stamp else {
                            return;
                        };
                        for (frame, is_popup) in [(paint_frame, false), (popup_frame, true)] {
                            let Some(frame) = frame else {
                                continue;
                            };
                            let check_stamp = if is_popup {
                                frame.stamp
                            } else {
                                prepaint_stamp
                            };
                            // Re-check before reading the image or importing it into the
                            // atlas. An already-alive image Arc is not proof of liveness.
                            let actual = window_identity(window);
                            if actual != expected_window
                                || !token_paint.permits(check_stamp, actual)
                            {
                                diag_paint.borrow_mut().reject_stamp(
                                    &token_paint,
                                    check_stamp,
                                    actual,
                                    expected_window,
                                    "paint_image",
                                );
                                if is_popup {
                                    continue;
                                }
                                return;
                            }
                            let scale = window.scale_factor();
                            let (frame_w, frame_h) = frame.content.size_px();
                            let target = if is_popup {
                                frame_target(
                                    popup_origin(bounds.origin, popup_bounds),
                                    frame_w,
                                    frame_h,
                                    scale,
                                )
                            } else {
                                align_view_frame_target(
                                    bounds,
                                    frame_w,
                                    frame_h,
                                    scale,
                                    frame.captured_scale,
                                )
                            };
                            let target = match target {
                                Ok(target) => target,
                                Err(error) => {
                                    diag_paint.borrow_mut().last_error = Some(error.to_string());
                                    return;
                                }
                            };
                            let has_transform = rotation_angle_deg.abs() > 1e-4;
                            if has_transform {
                                if f32::from(bounds.size.width) <= 0.0
                                    || f32::from(bounds.size.height) <= 0.0
                                    || f32::from(target.size.width) <= 0.0
                                    || f32::from(target.size.height) <= 0.0
                                {
                                    continue;
                                }
                            } else {
                                let visible = bounds.intersect(&target);
                                if f32::from(visible.size.width) <= 0.0
                                    || f32::from(visible.size.height) <= 0.0
                                {
                                    continue;
                                }
                            }
                            if !token_paint.permits(check_stamp, window_identity(window)) {
                                diag_paint.borrow_mut().reject_stamp(
                                    &token_paint,
                                    check_stamp,
                                    window_identity(window),
                                    expected_window,
                                    "paint_image",
                                );
                                continue;
                            }
                            let (rad, fit_scale) = compute_surface_transform_params(
                                bounds_dip(bounds),
                                rotation_angle_deg,
                                fit_rotated_to_bounds,
                            );
                            let transformation = if has_transform {
                                let cx_px = (f32::from(bounds.origin.x)
                                    + f32::from(bounds.size.width) * 0.5)
                                    * scale;
                                let cy_px = (f32::from(bounds.origin.y)
                                    + f32::from(bounds.size.height) * 0.5)
                                    * scale;
                                let center = gpui::point(
                                    gpui::ScaledPixels(cx_px),
                                    gpui::ScaledPixels(cy_px),
                                );
                                let neg_center = gpui::point(
                                    gpui::ScaledPixels(-cx_px),
                                    gpui::ScaledPixels(-cy_px),
                                );
                                gpui::TransformationMatrix::unit()
                                    .translate(center)
                                    .rotate(gpui::Radians(rad))
                                    .scale(gpui::size(fit_scale, fit_scale))
                                    .translate(neg_center)
                            } else {
                                gpui::TransformationMatrix::unit()
                            };
                            // `bounds` clips; `target` keeps the frame at its captured
                            // device-pixel size divided by the window scale, anchored at
                            // the surface origin. No stretching of a stale image.
                            let paint_result = match &frame.content {
                                PresentedContent::CpuImage(image) => window
                                    .paint_image_transformed(
                                        bounds,
                                        target,
                                        Corners::default(),
                                        image.clone(),
                                        0,
                                        false,
                                        Some(surface_opacity),
                                        transformation,
                                        nearest_neighbor_scaling,
                                    ),
                                PresentedContent::GpuTexture(owned) => {
                                    #[cfg(target_os = "windows")]
                                    {
                                        if let Some(gpu) = owned.gpu_texture() {
                                            window.paint_shared_texture_transformed(
                                                bounds,
                                                target,
                                                gpui::WindowsSharedTexture {
                                                    pool_id: gpu.pool_id,
                                                    slot_index: gpu.slot_index,
                                                    generation: gpu.generation,
                                                    shared_handle: gpu.shared_handle as usize,
                                                    is_nt_handle: gpu.is_nt_handle,
                                                    keyed_mutex_key: gpu.keyed_mutex_key,
                                                    width: gpu.width,
                                                    height: gpu.height,
                                                    src_origin: gpui::point(
                                                        gpui::DevicePixels(0),
                                                        gpui::DevicePixels(0),
                                                    ),
                                                    src_size: gpui::size(
                                                        gpui::DevicePixels(gpu.width as i32),
                                                        gpui::DevicePixels(gpu.height as i32),
                                                    ),
                                                    resource_keepalive: gpu
                                                        .resource_keepalive
                                                        .clone(),
                                                    handle_guard: Some(Arc::clone(
                                                        &gpu.handle_owner,
                                                    )),
                                                },
                                                Some(surface_opacity),
                                                transformation,
                                                nearest_neighbor_scaling,
                                            );
                                        }
                                        Ok(())
                                    }
                                    #[cfg(not(target_os = "windows"))]
                                    {
                                        let _ = owned;
                                        Ok(())
                                    }
                                }
                            };
                            match paint_result {
                                Ok(()) => {
                                    let mut diag = diag_paint.borrow_mut();
                                    if is_popup {
                                        diag.popup_calls = diag.popup_calls.saturating_add(1);
                                        diag.popup_sequence = frame.sequence;
                                        diag.popup_generation = frame.generation;
                                        diag.popup_bounds = bounds_dip(target);
                                    } else {
                                        diag.paint_calls = diag.paint_calls.saturating_add(1);
                                        diag.painted_sequence = frame.sequence;
                                        diag.painted_generation = frame.generation;
                                        #[cfg(feature = "validation")]
                                        if let Some(timing) = diag.view_timing.as_mut()
                                            && timing.generation == frame.generation
                                            && timing.last_sequence < frame.sequence
                                            && timing.samples.len()
                                                < crate::test_support::VIEW_COPY_SAMPLE_CAPACITY
                                        {
                                            timing.last_sequence = frame.sequence;
                                            timing.samples.push(ViewPaintSample {
                                                browser: token_paint.binding().browser,
                                                window: actual,
                                                generation: frame.generation,
                                                sequence: frame.sequence,
                                                width: frame_w,
                                                height: frame_h,
                                                paint_finished_at: std::time::Instant::now(),
                                            });
                                        }
                                    }
                                }
                                Err(error) => {
                                    diag_paint.borrow_mut().last_error.get_or_insert_with(|| {
                                        format!("paint_image failed: {error:#}")
                                    });
                                }
                            }
                        }
                        if let Some(overlay) = drag_overlay
                            && overlay.preview_size_dip.0 > 0.0
                            && overlay.preview_size_dip.1 > 0.0
                            && token_paint.permits(prepaint_stamp, window_identity(window))
                        {
                            let ghost_bounds = Bounds {
                                origin: gpui::point(
                                    px(overlay.cursor_win_dip.0 - overlay.hotspot_dip.0),
                                    px(overlay.cursor_win_dip.1 - overlay.hotspot_dip.1),
                                ),
                                size: size(
                                    px(overlay.preview_size_dip.0),
                                    px(overlay.preview_size_dip.1),
                                ),
                            };
                            let client_bounds = Bounds {
                                origin: gpui::point(px(0.0), px(0.0)),
                                size: window.viewport_size(),
                            };
                            let visible = client_bounds.intersect(&ghost_bounds);
                            if f32::from(visible.size.width) > 0.0
                                && f32::from(visible.size.height) > 0.0
                            {
                                let _ = window.paint_image(
                                    visible,
                                    ghost_bounds,
                                    Corners::default(),
                                    overlay.preview_image,
                                    0,
                                    false,
                                );
                            }
                        }
                    },
                )
                .size_full(),
            )
            .when(
                self.active_drag.is_none()
                    && !self.ux.tooltip.is_empty()
                    && !self.popup_visible
                    && !self.input.borrow().held_button()
                    && self.last_hover_dip.is_some(),
                |el| {
                    let (hx, hy) = self.last_hover_dip.unwrap_or((16.0, 16.0));
                    let (_, _, sw, sh) = self.paint.borrow().surface_bounds;
                    let max_x = if sw > 260.0 { sw - 260.0 } else { 4.0 };
                    let max_y = if sh > 36.0 { sh - 36.0 } else { 4.0 };
                    let left = (hx + 12.0).clamp(4.0, max_x.max(4.0));
                    let top = (hy + 20.0).clamp(4.0, max_y.max(4.0));
                    el.child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .max_w(px(420.0))
                            .px_2()
                            .py_1()
                            .rounded(px(4.0))
                            .bg(rgb(0x1e222a))
                            .border_1()
                            .border_color(rgb(0x3e4452))
                            .text_xs()
                            .text_color(rgb(0xf0f3f8))
                            .child(self.ux.tooltip.clone()),
                    )
                },
            )
            .when_some(drag_fallback_card, |el, (cx_dip, cy_dip, label)| {
                let (sx, sy, _, _) = self.paint.borrow().surface_bounds;
                el.child(
                    div()
                        .absolute()
                        .left(px((cx_dip - sx + 14.0).max(0.0)))
                        .top(px((cy_dip - sy + 14.0).max(0.0)))
                        .max_w(px(280.0))
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(gpui::rgba(0x1e222ad8))
                        .border_1()
                        .border_color(gpui::rgba(0x94a3b8aa))
                        .text_xs()
                        .text_color(rgb(0xf8fafc))
                        .child(label),
                )
            })
            .into_any_element()
    }
}
