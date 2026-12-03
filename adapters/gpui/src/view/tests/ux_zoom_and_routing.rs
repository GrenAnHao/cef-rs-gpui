use super::*;

#[test]
fn cursor_style_mapping_covers_all_21_standard_variants_and_custom_fallback() {
    let cases = [
        (BrowserCursor::Arrow, CursorStyle::Arrow),
        (BrowserCursor::IBeam, CursorStyle::IBeam),
        (BrowserCursor::Crosshair, CursorStyle::Crosshair),
        (BrowserCursor::ClosedHand, CursorStyle::ClosedHand),
        (BrowserCursor::OpenHand, CursorStyle::OpenHand),
        (BrowserCursor::PointingHand, CursorStyle::PointingHand),
        (BrowserCursor::ResizeLeft, CursorStyle::ResizeLeft),
        (BrowserCursor::ResizeRight, CursorStyle::ResizeRight),
        (BrowserCursor::ResizeLeftRight, CursorStyle::ResizeLeftRight),
        (BrowserCursor::ResizeUp, CursorStyle::ResizeUp),
        (BrowserCursor::ResizeDown, CursorStyle::ResizeDown),
        (BrowserCursor::ResizeUpDown, CursorStyle::ResizeUpDown),
        (
            BrowserCursor::ResizeUpLeftDownRight,
            CursorStyle::ResizeUpLeftDownRight,
        ),
        (
            BrowserCursor::ResizeUpRightDownLeft,
            CursorStyle::ResizeUpRightDownLeft,
        ),
        (BrowserCursor::ResizeColumn, CursorStyle::ResizeColumn),
        (BrowserCursor::ResizeRow, CursorStyle::ResizeRow),
        (
            BrowserCursor::IBeamVertical,
            CursorStyle::IBeamCursorForVerticalLayout,
        ),
        (
            BrowserCursor::OperationNotAllowed,
            CursorStyle::OperationNotAllowed,
        ),
        (BrowserCursor::DragLink, CursorStyle::DragLink),
        (BrowserCursor::DragCopy, CursorStyle::DragCopy),
        (BrowserCursor::ContextualMenu, CursorStyle::ContextualMenu),
        (BrowserCursor::CustomUnsupported, CursorStyle::Arrow),
    ];
    for (input, expected) in cases {
        assert_eq!(cursor_style_for(input), expected);
    }
}

#[test]
fn view_ux_state_updates_bounds_and_dispatches_edge_signals() {
    let mut ux = ViewUxState::default();
    assert_eq!(
        ux.apply_event(BrowserEvent::CursorChanged(BrowserCursor::IBeam)),
        (None, None)
    );
    assert_eq!(ux.cursor, BrowserCursor::IBeam);

    let long_tip = "提示".repeat(2000);
    ux.apply_event(BrowserEvent::TooltipChanged(long_tip));
    assert!(ux.tooltip.len() <= MAX_TOOLTIP_BYTES);
    assert!(std::str::from_utf8(ux.tooltip.as_bytes()).is_ok());

    ux.apply_event(BrowserEvent::FullscreenModeChanged(true));
    ux.apply_event(BrowserEvent::LoadingProgressChanged(1250));
    ux.apply_event(BrowserEvent::ZoomLevelChanged(1500));
    ux.apply_event(BrowserEvent::AudioMutedChanged(true));
    assert!(ux.fullscreen);
    assert_eq!(ux.loading_progress_per_mille, 1000);
    assert_eq!(ux.zoom_level_milli, 1500);
    assert!(ux.audio_muted);

    assert_eq!(
        ux.apply_event(BrowserEvent::FocusTaken { next: false }),
        (Some(false), None)
    );
    assert_eq!(
        ux.apply_event(BrowserEvent::HostShortcutTriggered { id: ShortcutId(9) }),
        (None, Some(ShortcutId(9)))
    );
}

#[test]
fn js_events_queue_stays_independent_from_ux_queue_and_eval_forwards() {
    use cef_rs_core::ime::ImeSnapshot;
    use cef_rs_core::input::InputSnapshot;
    use cef_rs_core::ports::{BrowserControl, BrowserHandle};
    use std::sync::Mutex;

    struct StubControl {
        browser: BrowserId,
        ux: Mutex<Vec<BrowserEvent>>,
        js: Mutex<Vec<BrowserEvent>>,
        submitted: Mutex<Vec<BrowserCommand>>,
    }
    impl BrowserControl for StubControl {
        fn snapshot(&self) -> cef_rs_core::contracts::BrowserSnapshot {
            panic!("unused")
        }
        fn input_snapshot(&self) -> Result<InputSnapshot, EngineError> {
            Err(EngineError::NotReady)
        }
        fn ime_snapshot(&self) -> Result<ImeSnapshot, EngineError> {
            Err(EngineError::NotReady)
        }
        fn submit(&self, command: BrowserCommand) -> Result<CommandId, EngineError> {
            let seq = {
                let mut guard = self.submitted.lock().unwrap();
                guard.push(command);
                guard.len() as u64
            };
            Ok(CommandId {
                browser: self.browser,
                sequence: seq,
            })
        }
        fn evaluate_script(
            &self,
            _script: String,
            _frame_scope: JsFrameScope,
            _timeout_ms: u64,
        ) -> Result<EvalRequestId, EngineError> {
            Ok(EvalRequestId {
                browser: self.browser,
                sequence: 7,
            })
        }
        fn request_close(&self, _: CloseMode) -> cef_rs_core::ports::CloseTicket {
            cef_rs_core::ports::CloseTicket::pending(self.browser, 1).0
        }
        fn take_ux_events(&self) -> Vec<BrowserEvent> {
            std::mem::take(&mut *self.ux.lock().unwrap())
        }
        fn take_js_events(&self) -> Vec<BrowserEvent> {
            std::mem::take(&mut *self.js.lock().unwrap())
        }
    }

    let bid = browser(4);
    let control = Arc::new(StubControl {
        browser: bid,
        ux: Mutex::new(vec![BrowserEvent::TooltipChanged("tip".into())]),
        js: Mutex::new(vec![
            BrowserEvent::JsMessageReceived {
                origin: "app://demo".into(),
                payload_json: "{\"ok\":true}".into(),
            },
            BrowserEvent::EvalCompleted {
                id: EvalRequestId {
                    browser: bid,
                    sequence: 7,
                },
                outcome: EvalOutcome::Value("42".into()),
            },
        ]),
        submitted: Mutex::new(Vec::new()),
    });
    let handle = BrowserHandle::new(control);
    let id = handle
        .evaluate_script("42".into(), JsFrameScope::MainFrame, 1000)
        .unwrap();
    assert_eq!(id.sequence, 7);
    assert_eq!(handle.take_ux_events().len(), 1);
    assert_eq!(handle.take_js_events().len(), 2);
    assert!(handle.take_js_events().is_empty());
}

#[test]
fn compute_pinch_zoom_validates_and_clamps_bounds() {
    assert_eq!(compute_pinch_zoom(0.0, 0.0), None);
    assert_eq!(compute_pinch_zoom(0.0, f32::NAN), None);
    assert_eq!(compute_pinch_zoom(0.0, f32::INFINITY), None);
    assert_eq!(compute_pinch_zoom(f64::NAN, 0.2), None);

    let up = compute_pinch_zoom(0.0, 0.2).unwrap();
    assert!((up - 1.0).abs() < 1e-6);

    let down = compute_pinch_zoom(0.0, -0.2).unwrap();
    assert!(down < 0.0 && down > MIN_ZOOM_LEVEL);

    assert_eq!(
        compute_pinch_zoom(MAX_ZOOM_LEVEL, 5.0),
        Some(MAX_ZOOM_LEVEL)
    );
    assert_eq!(
        compute_pinch_zoom(MIN_ZOOM_LEVEL, -0.99),
        Some(MIN_ZOOM_LEVEL)
    );
}

#[test]
fn align_view_frame_target_fills_bounds_across_dpi_and_subpixel_rounding_without_stretching_resize()
{
    let bounds = Bounds {
        origin: Point {
            x: px(10.0),
            y: px(20.0),
        },
        size: size(px(1200.0), px(800.0)),
    };

    // Exact same-DPI match fills container bounds.
    assert_eq!(
        align_view_frame_target(bounds, 1200, 800, 1.0, Some(1.0)).unwrap(),
        bounds
    );

    // Fractional DPI (1.25 -> 1500x1000, or ceil rounding by 1px) snaps to bounds.
    assert_eq!(
        align_view_frame_target(bounds, 1501, 1001, 1.25, Some(1.25)).unwrap(),
        bounds
    );

    // Cross-monitor DPI transition: 1.0x frame (1200x800 px) displayed on 2.0x window
    // fills bounds instead of shrinking to 600x400 in the top-left corner.
    assert_eq!(
        align_view_frame_target(bounds, 1200, 800, 2.0, Some(1.0)).unwrap(),
        bounds
    );

    // Same-DPI mid-drag interactive resize stays unstretched 1:1 to avoid distortion.
    let resized = align_view_frame_target(bounds, 800, 600, 1.0, Some(1.0)).unwrap();
    assert_eq!(resized.origin, bounds.origin);
    assert_eq!(resized.size, size(px(800.0), px(600.0)));
}

#[test]
fn reconcile_zoom_prevents_stale_snapshot_snapback_and_clears_on_confirm_or_timeout() {
    let t0 = Instant::now();
    let mut ux = ViewUxState {
        zoom_level_milli: 523,
        ..ViewUxState::default()
    };
    let mut pending = Some(PendingZoom {
        target_milli: 523,
        submitted_at: t0,
    });

    // Stale snapshot 0 while target 523 is in flight must not revert ux.zoom_level_milli.
    reconcile_zoom_from_snapshot(0, t0 + Duration::from_millis(16), &mut ux, &mut pending);
    assert_eq!(ux.zoom_level_milli, 523);
    assert!(pending.is_some());

    // Matching snapshot confirms and clears pending immediately.
    reconcile_zoom_from_snapshot(523, t0 + Duration::from_millis(20), &mut ux, &mut pending);
    assert!(pending.is_none());
    assert_eq!(ux.zoom_level_milli, 523);

    // Timeout fallback after 500ms if CEF never reached target.
    let mut pending_timeout = Some(PendingZoom {
        target_milli: 1000,
        submitted_at: t0,
    });
    ux.zoom_level_milli = 1000;
    reconcile_zoom_from_snapshot(
        523,
        t0 + Duration::from_millis(520),
        &mut ux,
        &mut pending_timeout,
    );
    assert_eq!(ux.zoom_level_milli, 523);
    assert!(pending_timeout.is_none());
}

#[test]
fn sample_frame_backdrop_rgb_picks_edge_background_and_unpremultiplies() {
    let budget = FrameBudget::new(4096);
    let mut buf = budget.allocate(2 * 2 * 4).unwrap();
    // Fill 2x2 with premultiplied BGRA dark slate (#1e293b -> B=0x3b, G=0x29, R=0x1e, A=0xff).
    for px in buf.as_mut_slice().chunks_exact_mut(4) {
        px.copy_from_slice(&[0x3b, 0x29, 0x1e, 0xff]);
    }
    let dark_frame = OwnedFrame::from_cpu_pixels(info(browser(1), 1, 2, 2), buf.freeze());
    assert_eq!(sample_frame_backdrop_rgb(&dark_frame), 0x1e293b);

    let mut half_alpha = budget.allocate(4).unwrap();
    half_alpha
        .as_mut_slice()
        .copy_from_slice(&[0x40, 0x80, 0x80, 0x80]);
    let prem_frame = OwnedFrame::from_cpu_pixels(info(browser(1), 2, 1, 1), half_alpha.freeze());
    let sampled = sample_frame_backdrop_rgb(&prem_frame);
    assert_eq!(sampled >> 16, 0xff);
}

#[test]
fn zoom_gate_allows_first_then_coalesces_burst_until_frame_ack_and_flushes_final_once() {
    let mut gate = ZoomGate::default();
    let t0 = Instant::now();
    let seq = 10;

    let z1 = step_canonical_zoom_level(0.0, 1);
    assert_eq!(gate.plan_request(z1, seq, t0), Some(z1));
    gate.commit_sent(z1, seq, t0, None);

    let mut target = z1;
    for i in 2..=15 {
        target = step_canonical_zoom_level(target, 1);
        let t = t0 + Duration::from_millis(i * 4);
        assert_eq!(gate.plan_request(target, seq, t), None);
    }

    assert_eq!(gate.stats().requests, 15);
    assert_eq!(gate.stats().dispatched, 1);
    assert_eq!(gate.stats().coalesced, 14);
    assert!(gate.has_deferred_tail());
    assert!((gate.desired_zoom_level() - target).abs() < 1e-9);

    // No new frame at +65ms: remain gated cleanly.
    assert_eq!(
        gate.poll_flush(seq, t0 + Duration::from_millis(65)),
        ZoomFlushAction::Idle
    );

    // New committed frame (seq 11) unlocks and flushes ONLY final desired level.
    let t_ack = t0 + Duration::from_millis(70);
    assert_eq!(
        gate.poll_flush(seq + 1, t_ack),
        ZoomFlushAction::Dispatch {
            level: target,
            via_timeout: false,
        }
    );
    gate.commit_sent(target, seq + 1, t_ack, Some(false));
    assert_eq!(gate.stats().dispatched, 2);
    assert_eq!(gate.stats().frame_ack_flushes, 1);
    assert!(!gate.has_deferred_tail());

    // Second frame ack completes the cycle cleanly with zero extra sends.
    assert_eq!(
        gate.poll_flush(seq + 2, t0 + Duration::from_millis(140)),
        ZoomFlushAction::UnlockedNoTail
    );
    assert!(!gate.is_busy());
    assert_eq!(gate.stats().dispatched, 2);
}

#[test]
fn zoom_gate_fallback_timeout_at_120ms_unlocks_and_flushes_latest_without_frame_ack() {
    let mut gate = ZoomGate::default();
    let t0 = Instant::now();
    let seq = 5;

    let z1 = step_canonical_zoom_level(0.0, 1);
    assert_eq!(gate.plan_request(z1, seq, t0), Some(z1));
    gate.commit_sent(z1, seq, t0, None);

    let mut target = z1;
    for step in 1..=5 {
        target = step_canonical_zoom_level(target, 1);
        assert_eq!(
            gate.plan_request(target, seq, t0 + Duration::from_millis(step * 15)),
            None
        );
    }

    // At exactly 120ms, still within in-flight window.
    assert_eq!(
        gate.poll_flush(seq, t0 + Duration::from_millis(120)),
        ZoomFlushAction::Idle
    );

    // Past 120ms with no new frame, fallback timeout unlocks and flushes latest.
    let t_timeout = t0 + Duration::from_millis(121);
    assert_eq!(
        gate.poll_flush(seq, t_timeout),
        ZoomFlushAction::Dispatch {
            level: target,
            via_timeout: true,
        }
    );
    gate.commit_sent(target, seq, t_timeout, Some(true));
    assert_eq!(gate.stats().timeout_flushes, 1);
    assert_eq!(gate.stats().dispatched, 2);
}

#[test]
fn zoom_gate_noops_when_burst_returns_to_last_sent_level() {
    let mut gate = ZoomGate::default();
    let t0 = Instant::now();
    let seq = 20;

    let z1 = step_canonical_zoom_level(0.0, 1);
    assert_eq!(gate.plan_request(z1, seq, t0), Some(z1));
    gate.commit_sent(z1, seq, t0, None);

    let z2 = step_canonical_zoom_level(z1, 1);
    let z3 = step_canonical_zoom_level(z2, 1);
    assert_eq!(
        gate.plan_request(z2, seq, t0 + Duration::from_millis(5)),
        None
    );
    assert_eq!(
        gate.plan_request(z3, seq, t0 + Duration::from_millis(10)),
        None
    );
    // User scrolls back to z1 before frame ack arrives.
    assert_eq!(
        gate.plan_request(z1, seq, t0 + Duration::from_millis(15)),
        None
    );
    assert!(!gate.has_deferred_tail());

    // Frame ack unlocks cleanly with no redundant dispatch.
    assert_eq!(
        gate.poll_flush(seq + 1, t0 + Duration::from_millis(50)),
        ZoomFlushAction::UnlockedNoTail
    );
    assert!(!gate.is_busy());
    assert_eq!(gate.stats().dispatched, 1);
}

#[test]
fn zoom_gate_sync_external_blocked_while_busy_and_applies_when_idle() {
    let mut gate = ZoomGate::default();
    let t0 = Instant::now();

    let z1 = step_canonical_zoom_level(0.0, 1);
    assert_eq!(gate.plan_request(z1, 1, t0), Some(z1));
    gate.commit_sent(z1, 1, t0, None);

    // Busy while in flight: external sync must be ignored.
    gate.sync_external(1.5);
    assert!((gate.desired_zoom_level() - z1).abs() < 1e-9);

    // Ack clears in-flight; now external sync updates both desired & last_sent.
    assert_eq!(
        gate.poll_flush(2, t0 + Duration::from_millis(30)),
        ZoomFlushAction::UnlockedNoTail
    );
    assert!(!gate.is_busy());
    gate.sync_external(1.5);
    assert!((gate.desired_zoom_level() - 1.5).abs() < 1e-9);
    assert!(!gate.is_busy());
}

#[test]
fn right_mouse_button_maps_to_input_right_for_down_and_up() {
    assert_eq!(input_button(MouseButton::Right), Some(InputButton::Right));
    let mods = mouse_modifiers(gpui::Modifiers::default());
    assert!(!mods.shift && !mods.control && !mods.alt && !mods.platform);
}

#[test]
fn translate_point_clamps_extreme_corners_inside_view_rect_and_normalizes_right_click_count() {
    let bounds = (0.0, 44.0, 1200.0, 762.0);
    // Fractional 150%-DPI positions near the bottom-right corner round to (1200, 762)
    // in raw float arithmetic, so inside-bounds translation must clamp inside [0..1199, 0..761].
    assert_eq!(translate_point(bounds, (0.2, 44.2), false), Some((0, 0)));
    assert_eq!(
        translate_point(bounds, (1199.6667, 805.6667), false),
        Some((1199, 761))
    );
    assert_eq!(normalize_click_count(InputButton::Right, 1), 1);
    assert_eq!(normalize_click_count(InputButton::Right, 2), 1);
    assert_eq!(normalize_click_count(InputButton::Right, 3), 1);
    assert_eq!(normalize_click_count(InputButton::Left, 2), 2);
    assert_eq!(normalize_click_count(InputButton::Left, 4), 1);
}

#[test]
fn surface_transform_inverse_mouse_mapping_roundtrips_and_rejects_watermark_corners() {
    let bounds = (100.0, 50.0, 800.0, 600.0);
    let cx = 500.0_f32;
    let cy = 350.0_f32;

    // 0 deg is identity.
    assert_eq!(
        translate_point_transformed(bounds, (260.0, 190.0), 0.0, true, false),
        Some((160, 140))
    );

    // Any angle preserves the center.
    for angle in [-180.0_f32, -90.0, -32.5, 25.0, 90.0, 180.0] {
        let center_hit = translate_point_transformed(bounds, (cx, cy), angle, true, false);
        assert_eq!(center_hit, Some((400, 300)), "angle={angle}");

        // Forward transform local point (600, 150) -> (500, 100) in view coords, then invert.
        let (rad, fit_scale) = compute_surface_transform_params(bounds, angle, true);
        let local_x = 100.0_f32; // offset from center
        let local_y = -120.0_f32;
        let (sin_r, cos_r) = rad.sin_cos();
        let screen_x = cx + fit_scale * (local_x * cos_r - local_y * sin_r);
        let screen_y = cy + fit_scale * (local_x * sin_r + local_y * cos_r);
        let mapped = translate_point_transformed(bounds, (screen_x, screen_y), angle, true, false)
            .expect("rotated quad interior must hit");
        assert!((mapped.0 - 500).abs() <= 1, "angle={angle} x={}", mapped.0);
        assert!((mapped.1 - 180).abs() <= 1, "angle={angle} y={}", mapped.1);
    }

    // Exposed watermark corner at 35 deg falls outside rotated quad when outside=false.
    assert_eq!(
        translate_point_transformed(bounds, (105.0, 55.0), 35.0, true, false),
        None
    );
}

#[test]
fn browser_handle_routes_popup_policy_filters_and_ui_listener() {
    use cef_rs_core::host_capabilities::{
        DragEnterDecision, FocusDecision, KeyEventDecision, NavigationDecision, NavigationFilter,
        PopupDecision, PopupDisposition, PopupFilter, PopupPolicy, PreKeyDecision,
        ProtocolExecutionDecision,
    };
    use cef_rs_core::ime::ImeSnapshot;
    use cef_rs_core::input::InputSnapshot;
    use cef_rs_core::ports::{BrowserControl, BrowserHandle, EXT_EVENT_FRAME_LIFECYCLE};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    };

    struct RoutingStub {
        policy: Mutex<PopupPolicy>,
        ui_active: AtomicBool,
        popup_filter_set: AtomicBool,
        nav_filter_set: AtomicBool,
        extended_mask: AtomicU32,
        drag_filter_set: AtomicBool,
        focus_filter_set: AtomicBool,
        pre_key_filter_set: AtomicBool,
        key_filter_set: AtomicBool,
        protocol_filter_set: AtomicBool,
    }

    impl BrowserControl for RoutingStub {
        fn snapshot(&self) -> cef_rs_core::contracts::BrowserSnapshot {
            panic!("unused")
        }
        fn input_snapshot(&self) -> Result<InputSnapshot, EngineError> {
            Err(EngineError::NotReady)
        }
        fn ime_snapshot(&self) -> Result<ImeSnapshot, EngineError> {
            Err(EngineError::NotReady)
        }
        fn submit(&self, _: BrowserCommand) -> Result<CommandId, EngineError> {
            Err(EngineError::NotReady)
        }
        fn evaluate_script(
            &self,
            _: String,
            _: JsFrameScope,
            _: u64,
        ) -> Result<EvalRequestId, EngineError> {
            Err(EngineError::NotReady)
        }
        fn request_close(&self, _: CloseMode) -> cef_rs_core::ports::CloseTicket {
            cef_rs_core::ports::CloseTicket::pending(browser(9), 1).0
        }
        fn take_ux_events(&self) -> Vec<BrowserEvent> {
            Vec::new()
        }
        fn take_js_events(&self) -> Vec<BrowserEvent> {
            Vec::new()
        }
        fn set_popup_policy(&self, policy: PopupPolicy) {
            *self.policy.lock().unwrap() = policy;
        }
        fn popup_policy(&self) -> PopupPolicy {
            *self.policy.lock().unwrap()
        }
        fn set_popup_filter(&self, filter: Option<PopupFilter>) {
            self.popup_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
        fn set_popup_ui_listener_active(&self, active: bool) {
            self.ui_active.store(active, Ordering::Release);
        }
        fn set_navigation_filter(&self, filter: Option<NavigationFilter>) {
            self.nav_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
        fn set_extended_event_mask(&self, mask: u32) {
            self.extended_mask.store(mask, Ordering::Release);
        }
        fn set_drag_enter_filter(
            &self,
            filter: Option<cef_rs_core::host_capabilities::DragEnterFilter>,
        ) {
            self.drag_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
        fn set_focus_filter(&self, filter: Option<cef_rs_core::host_capabilities::SetFocusFilter>) {
            self.focus_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
        fn set_pre_key_filter(&self, filter: Option<cef_rs_core::host_capabilities::PreKeyFilter>) {
            self.pre_key_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
        fn set_key_event_filter(
            &self,
            filter: Option<cef_rs_core::host_capabilities::KeyEventFilter>,
        ) {
            self.key_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
        fn set_protocol_execution_filter(
            &self,
            filter: Option<cef_rs_core::host_capabilities::ProtocolExecutionFilter>,
        ) {
            self.protocol_filter_set
                .store(filter.is_some(), Ordering::Release);
        }
    }

    let stub = Arc::new(RoutingStub {
        policy: Mutex::new(PopupPolicy::Auto),
        ui_active: AtomicBool::new(false),
        popup_filter_set: AtomicBool::new(false),
        nav_filter_set: AtomicBool::new(false),
        extended_mask: AtomicU32::new(0),
        drag_filter_set: AtomicBool::new(false),
        focus_filter_set: AtomicBool::new(false),
        pre_key_filter_set: AtomicBool::new(false),
        key_filter_set: AtomicBool::new(false),
        protocol_filter_set: AtomicBool::new(false),
    });
    let handle = BrowserHandle::new(stub.clone());
    assert_eq!(handle.popup_policy(), PopupPolicy::Auto);
    handle.set_popup_policy(PopupPolicy::NavigateCurrentTab);
    assert_eq!(handle.popup_policy(), PopupPolicy::NavigateCurrentTab);

    handle.set_popup_ui_listener_active(true);
    assert!(stub.ui_active.load(Ordering::Acquire));
    handle.set_extended_event_mask(EXT_EVENT_FRAME_LIFECYCLE);
    assert_eq!(
        stub.extended_mask.load(Ordering::Acquire),
        EXT_EVENT_FRAME_LIFECYCLE
    );

    let pfilter: PopupFilter = Arc::new(|req| {
        assert_eq!(req.disposition, PopupDisposition::NewForegroundTab);
        PopupDecision::NavigateCurrentTab
    });
    handle.set_popup_filter(Some(pfilter));
    assert!(stub.popup_filter_set.load(Ordering::Acquire));

    let nfilter: NavigationFilter = Arc::new(|req| {
        if req.url.contains("block") {
            NavigationDecision::Cancel
        } else {
            NavigationDecision::Allow
        }
    });
    handle.set_navigation_filter(Some(nfilter));
    assert!(stub.nav_filter_set.load(Ordering::Acquire));

    handle.set_drag_enter_filter(Some(Arc::new(|_| DragEnterDecision::Allow)));
    handle.set_focus_filter(Some(Arc::new(|_, _| FocusDecision::Allow)));
    handle.set_pre_key_filter(Some(Arc::new(|_, _| PreKeyDecision::PassThrough)));
    handle.set_key_event_filter(Some(Arc::new(|_, _| KeyEventDecision::PassThrough)));
    handle.set_protocol_execution_filter(Some(Arc::new(|_, _| {
        ProtocolExecutionDecision::AllowOsExecution
    })));
    assert!(stub.drag_filter_set.load(Ordering::Acquire));
    assert!(stub.focus_filter_set.load(Ordering::Acquire));
    assert!(stub.pre_key_filter_set.load(Ordering::Acquire));
    assert!(stub.key_filter_set.load(Ordering::Acquire));
    assert!(stub.protocol_filter_set.load(Ordering::Acquire));

    clear_routing_and_filters(&handle);
    assert!(!stub.ui_active.load(Ordering::Acquire));
    assert_eq!(stub.extended_mask.load(Ordering::Acquire), 0);
    assert!(!stub.popup_filter_set.load(Ordering::Acquire));
    assert!(!stub.nav_filter_set.load(Ordering::Acquire));
    assert!(!stub.drag_filter_set.load(Ordering::Acquire));
    assert!(!stub.focus_filter_set.load(Ordering::Acquire));
    assert!(!stub.pre_key_filter_set.load(Ordering::Acquire));
    assert!(!stub.key_filter_set.load(Ordering::Acquire));
    assert!(!stub.protocol_filter_set.load(Ordering::Acquire));
}

#[test]
fn view_ux_state_apply_snapshot_updates_extended_cefsharp_fields() {
    let mut ux = ViewUxState::default();
    let mut nav = NavigationSnapshot::default();
    nav.address = "https://example.test/page".into();
    nav.title = "Example Page".into();
    nav.is_loading = true;
    nav.can_go_back = true;
    nav.can_go_forward = false;
    nav.main_http_status = Some(200);
    nav.last_main_frame_error = Some(-105);
    nav.cursor = BrowserCursor::PointingHand;
    nav.tooltip = "Open link".into();
    nav.status_message = "Connecting".into();
    nav.favicon_urls = vec!["https://example.test/favicon.ico".into()];
    nav.fullscreen = true;
    nav.loading_progress_per_mille = 1450;
    nav.zoom_level_milli = 1250;
    nav.audio_muted = true;

    ux.apply_snapshot(&nav);
    assert_eq!(ux.address, "https://example.test/page");
    assert_eq!(ux.title, "Example Page");
    assert!(ux.is_loading);
    assert!(ux.can_go_back);
    assert!(!ux.can_go_forward);
    assert_eq!(ux.main_http_status, Some(200));
    assert_eq!(ux.last_main_frame_error, Some(-105));
    assert_eq!(ux.cursor, BrowserCursor::PointingHand);
    assert_eq!(ux.tooltip, "Open link");
    assert_eq!(ux.status_text, "Connecting");
    assert_eq!(ux.favicon_urls, vec!["https://example.test/favicon.ico"]);
    assert!(ux.fullscreen);
    assert_eq!(ux.loading_progress_per_mille, 1000);
    assert_eq!(ux.zoom_level_milli, 1250);
    assert!(ux.audio_muted);
}
