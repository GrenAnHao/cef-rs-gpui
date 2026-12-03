use super::*;

#[test]
fn obsolete_canvas_is_counted_without_erasing_real_errors_or_weakening_identity() {
    let token = WindowToken::new(WindowBinding {
        browser: browser(3),
        window: 7,
    });
    let stamp = token.stamp().unwrap();
    token.advance().unwrap();
    let mut diag = PaintDiagnostics::default();
    diag.reject_stamp(&token, stamp, 7, 7, "paint_image");
    assert_eq!(diag.rejected_paints, 1);
    assert!(diag.last_error.is_none());
    assert!(!token.permits(stamp, 7));
    diag.last_error = Some("real native image failure".into());
    diag.reject_stamp(&token, stamp, 7, 7, "paint_image");
    assert_eq!(diag.rejected_paints, 2);
    assert_eq!(
        diag.last_error.as_deref(),
        Some("real native image failure")
    );
    let mut wrong = PaintDiagnostics::default();
    wrong.reject_stamp(&token, stamp, 8, 7, "paint_image");
    assert_eq!(wrong.rejected_paints, 1);
    assert!(wrong.last_error.is_some());
    token.retire();
    let mut retired = PaintDiagnostics::default();
    retired.reject_stamp(&token, stamp, 7, 7, "paint_image");
    assert_eq!(retired.rejected_paints, 1);
    assert!(retired.last_error.is_some());
}

#[test]
fn mirror_changes_only_when_a_real_admission_returns_its_effect() {
    let mut composition = Some("old".to_owned());
    let mut selection = 0..3;
    let deferred = InputAdmission::Deferred;
    if let InputAdmission::Admitted(effect) = deferred {
        apply_mirror_state(&mut composition, &mut selection, effect);
    }
    assert_eq!(composition.as_deref(), Some("old"));
    assert_eq!(selection, 0..3);
    apply_mirror_state(
        &mut composition,
        &mut selection,
        Some(MirrorEffect::Mark {
            text: "😀".to_owned(),
            selection: 0..2,
        }),
    );
    assert_eq!(composition.as_deref(), Some("😀"));
    assert_eq!(selection, 0..2);
    apply_mirror_state(&mut composition, &mut selection, Some(MirrorEffect::Clear));
    assert_eq!(composition, None);
    assert_eq!(selection, 0..0);
}

#[test]
fn origin_only_change_revokes_input_even_when_viewport_extent_is_equal() {
    assert!(!input_geometry_changed(None, (200., 48., 100., 100.)));
    assert!(!input_geometry_changed(
        Some((200., 48., 100., 100.)),
        (200., 48., 100., 100.)
    ));
    assert!(input_geometry_changed(
        Some((200., 48., 100., 100.)),
        (201., 48., 100., 100.)
    ));
    assert_eq!(
        bounded_replacement(50_000..50_001),
        Some(Utf16Range {
            start: 50_000,
            end: 50_001
        })
    );
    assert_eq!(bounded_replacement(0..MAX_INPUT_RANGE_UTF16 + 1), None);
}

#[test]
fn input_coordinates_are_window_dip_minus_content_origin_once() {
    let bounds = (200., 48., 100., 100.);
    assert_eq!(translate_point(bounds, (265., 88.), false), Some((65, 40)));
    assert_eq!(translate_point(bounds, (310., 180.), false), None);
    assert_eq!(
        translate_point(bounds, (310., 180.), true),
        Some((110, 132))
    );
    assert_eq!(translate_point(bounds, (f32::NAN, 88.), true), None);
}

#[test]
fn popup_geometry_clips_without_repositioning_or_stretching() {
    let content = Bounds {
        origin: point(px(10.), px(20.)),
        size: size(px(40.), px(30.)),
    };
    let target = frame_target(popup_origin(content.origin, (-5, 7, 20, 10)), 40, 20, 2.0).unwrap();
    assert_eq!(bounds_dip(target), (5., 27., 20., 10.));
    assert_eq!(bounds_dip(content.intersect(&target)), (10., 27., 15., 10.));
}

#[test]
fn popup_transition_retires_hidden_moved_and_old_generations() {
    let bounds = (1, 2, 3, 4);
    assert!(!popup_requires_clear(4, bounds, 4, bounds, true));
    assert!(popup_requires_clear(4, bounds, 4, bounds, false));
    assert!(popup_requires_clear(4, bounds, 5, bounds, true));
    assert!(popup_requires_clear(4, bounds, 4, (2, 2, 3, 4), true));
    let owner = browser(3);
    let snapshot = surface(5, 2, 2);
    let mut frame = info(owner, 4, 2, 2);
    frame.surface = SurfaceKind::Popup;
    assert!(!surface_frame_is_current(
        owner,
        &snapshot,
        &frame,
        SurfaceKind::Popup
    ));
    frame.surface_generation = 5;
    assert!(surface_frame_is_current(
        owner,
        &snapshot,
        &frame,
        SurfaceKind::Popup
    ));
    assert!(!frame_is_current(owner, &snapshot, &frame));
    // Distinct scales have identical DIP and ceil pixel extents here.
    // Only exact producer-applied context can authorize restoration; queued
    // or rejected desired targets never change the source acknowledgement.
    let a = Viewport {
        width: 1,
        height: 1,
        scale: 1.1,
    };
    let b = Viewport {
        width: 1,
        height: 1,
        scale: 1.2,
    };
    let c = Viewport {
        width: 1,
        height: 1,
        scale: 1.3,
    };
    let source = FrameMailbox::new(owner);
    let target = SurfaceBounds {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    source
        .configure_view_with_scale(target, 2, 2, a.scale)
        .unwrap();
    assert!(source_matches_viewport(&source.snapshot(), a));
    assert!(!source_matches_viewport(&source.snapshot(), b));
    source
        .configure_view_with_scale(target, 2, 2, b.scale)
        .unwrap();
    assert!(source_matches_viewport(&source.snapshot(), b));
    assert!(!source_matches_viewport(&source.snapshot(), c));
    // Unknown legacy metadata cannot be inferred from those same pixels.
    source.configure_view(target, 2, 2).unwrap();
    assert!(!source_matches_viewport(&source.snapshot(), b));
}

#[test]
fn popup_conversion_uses_original_budget() {
    let budget = FrameBudget::new(8);
    let pixels = budget.allocate(4).unwrap();
    let mut identity = info(browser(3), 4, 1, 1);
    identity.surface = SurfaceKind::Popup;
    let frame = OwnedFrame::from_cpu_pixels(identity, pixels.freeze());
    let image = render_image_from_surface(&frame, SurfaceKind::Popup).unwrap();
    assert_eq!(budget.stats().used, 8);
    assert!(matches!(
        render_image_from_surface(&frame, SurfaceKind::Popup),
        Err(FrameError::BudgetExceeded)
    ));
    assert!(matches!(
        render_image_from_frame(&frame),
        Err(FrameError::WrongIdentity)
    ));
    drop(image);
}

#[test]
fn render_image_uses_the_browser_budget_until_its_last_owner_drops() {
    let budget = FrameBudget::new(32);
    let mut pixels = budget.allocate(16).unwrap();
    pixels.as_mut_slice().fill(123);
    let frame = OwnedFrame::from_cpu_pixels(info(browser(3), 4, 2, 2), pixels.freeze());
    let image = render_image_from_frame(&frame).unwrap();
    assert_eq!(budget.stats().used, 32);
    // A second consumer copy must be refused; it cannot escape this ledger.
    assert!(matches!(
        render_image_from_frame(&frame),
        Err(FrameError::BudgetExceeded)
    ));
    assert_eq!(frame.cpu_pixels().unwrap().as_slice(), &[123; 16]);
    drop(frame);
    assert_eq!(budget.stats().used, 16);
    let retained = image.clone();
    drop(image);
    assert_eq!(budget.stats().used, 16);
    drop(retained);
    assert_eq!(budget.stats().used, 0);
}

#[test]
fn viewport_rounds_dip_extent_and_clamps_to_one() {
    let bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(800.4), px(600.6)),
    };
    let viewport = viewport_for(bounds, 1.5).unwrap();
    assert_eq!(viewport.width, 800);
    assert_eq!(viewport.height, 601);
    assert_eq!(viewport.scale, 1.5);

    let collapsed = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(0.2), px(0.2)),
    };
    let viewport = viewport_for(collapsed, 1.25).unwrap();
    assert_eq!((viewport.width, viewport.height), (1, 1));
    assert_eq!(viewport.scale, 1.25);
}

#[test]
fn invalid_scale_is_refused_instead_of_reaching_cef() {
    for scale in [0.0, -2.0, f32::NAN, f32::INFINITY] {
        let bounds = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(10.), px(10.)),
        };
        assert_eq!(viewport_for(bounds, scale), Err(ViewError::InvalidGeometry));
    }
}

#[test]
fn frame_target_divides_device_pixels_by_scale() {
    let target = frame_target(point(px(5.), px(7.)), 100, 50, 2.0).unwrap();
    assert_eq!(target.origin, point(px(5.), px(7.)));
    assert_eq!(target.size, size(px(50.), px(25.)));
    // A bad window scale must not silently invent another pixel geometry.
    assert_eq!(
        frame_target(point(px(0.), px(0.)), 100, 50, f32::NAN),
        Err(ViewError::InvalidGeometry)
    );
}

#[test]
fn frame_identity_requires_browser_surface_generation_target_and_format() {
    let owner = browser(3);
    let view = surface(4, 320, 200);
    assert!(frame_is_current(owner, &view, &info(owner, 4, 320, 200)));

    assert!(!frame_is_current(
        browser(4),
        &view,
        &info(owner, 4, 320, 200)
    ));
    assert!(!frame_is_current(owner, &view, &info(owner, 3, 320, 200)));
    assert!(!frame_is_current(owner, &view, &info(owner, 4, 640, 400)));

    let mut foreign_surface = info(owner, 4, 320, 200);
    foreign_surface.surface = SurfaceKind::Popup;
    assert!(!frame_is_current(owner, &view, &foreign_surface));

    let mut foreign_format = info(owner, 4, 320, 200);
    foreign_format.format = PixelFormat::PremultipliedBgra8;
    // The only supported format is BGRA; keep the assertion meaningful if
    // another format is ever introduced without updating this view.
    assert!(frame_is_current(owner, &view, &foreign_format));

    let mut zero_sequence = info(owner, 4, 320, 200);
    zero_sequence.sequence = 0;
    assert!(!frame_is_current(owner, &view, &zero_sequence));
}

#[test]
fn failed_atlas_transaction_keeps_old_image_owner_and_metadata() {
    let old_image = test_image(2, 2);
    let candidate_image = test_image(2, 2);
    let mut slot = Some(ImageSlot {
        content: PresentedContent::CpuImage(old_image.clone()),
        sequence: 9,
        generation: 4,
        width: 2,
        height: 2,
        captured_scale: None,
        backdrop_rgb: 0xffffff,
    });
    let candidate = ImageSlot {
        content: PresentedContent::CpuImage(candidate_image.clone()),
        sequence: 10,
        generation: 4,
        width: 2,
        height: 2,
        captured_scale: None,
        backdrop_rgb: 0xffffff,
    };

    let error = commit_image_change(&mut slot, Some(candidate), |_| {
        Err("drop_image failed".to_owned())
    })
    .expect_err("a failed old atlas removal is an error");
    assert_eq!(error, "drop_image failed");

    let kept = slot.as_ref().expect("old image is restored");
    assert_eq!((kept.sequence, kept.generation), (9, 4));
    assert_eq!((kept.width, kept.height), (2, 2));
    assert!(matches!(
        &kept.content,
        PresentedContent::CpuImage(img) if Arc::ptr_eq(img, &old_image)
    ));
    assert_eq!(
        Arc::strong_count(&candidate_image),
        1,
        "the rejected candidate owner is dropped"
    );
    assert_eq!(
        Arc::strong_count(&old_image),
        2,
        "the old owner stays in the slot and the test"
    );

    let error = commit_image_change(&mut slot, None, |_| Err("drop_image failed".to_owned()))
        .expect_err("a failed clear is an error");
    assert_eq!(error, "drop_image failed");
    let kept = slot.as_ref().expect("old image survives a failed clear");
    assert_eq!((kept.sequence, kept.generation), (9, 4));
    assert!(matches!(
        &kept.content,
        PresentedContent::CpuImage(img) if Arc::ptr_eq(img, &old_image)
    ));
}

#[test]
fn failed_conversion_keeps_the_previous_slot_and_owner() {
    // 8 bytes total: the published frame holds 4 and the first presentation
    // copy takes the remaining 4, so a second copy is a real budget failure.
    let budget = FrameBudget::new(8);
    let mut pixels = budget.allocate(4).unwrap();
    pixels.as_mut_slice().fill(7);
    let frame = Arc::new(OwnedFrame::from_cpu_pixels(
        info(browser(3), 4, 1, 1),
        pixels.freeze(),
    ));
    let old_image = test_image(1, 1);
    let mut slot = Some(ImageSlot {
        content: PresentedContent::CpuImage(old_image.clone()),
        sequence: 3,
        generation: 2,
        width: 1,
        height: 1,
        captured_scale: None,
        backdrop_rgb: 0xffffff,
    });

    let first = image_slot_from_frame(&frame).expect("first conversion fits");
    assert!(matches!(
        image_slot_from_frame(&frame),
        Err(FrameError::BudgetExceeded)
    ));
    assert_eq!(budget.stats().used, 8, "the failed copy was refunded");
    // The failed candidate never reached the slot: old pixels and metadata
    // are still the current presentation.
    let kept = slot.as_ref().expect("old slot remains");
    assert_eq!((kept.sequence, kept.generation), (3, 2));
    assert!(matches!(
        &kept.content,
        PresentedContent::CpuImage(img) if Arc::ptr_eq(img, &old_image)
    ));
    // A later successful transaction can still replace it.
    let replacement = commit_image_change(&mut slot, Some(first), |_| Ok(()))
        .expect("old atlas entry is removed");
    assert!(replacement);
    assert_eq!(slot.as_ref().map(|slot| slot.sequence), Some(9));
}

#[test]
fn gpu_shared_texture_slot_marks_presenting_without_atlas_or_budget() {
    use cef_rs_core::ports::{GpuSharedTextureFrame, SharedTextureSlotTracker, TextureFormat};

    let tracker = Arc::new(SharedTextureSlotTracker::new());
    let keepalive = Arc::new(());
    let s0 = tracker.acquire_write_slot().unwrap();
    let f0 = Arc::new(OwnedFrame {
        info: info(browser(5), 2, 128, 72),
        payload: FramePayload::GpuSharedTexture(GpuSharedTextureFrame {
            pool_id: 1,
            shared_handle: 0x1000,
            is_nt_handle: true,
            keyed_mutex_key: Some(0),
            width: 128,
            height: 72,
            format: TextureFormat::Bgra8888,
            frame_seq: 1,
            slot_index: s0,
            generation: 1,
            resource_keepalive: Arc::downgrade(&keepalive),
            handle_owner: Arc::new(()),
            lease: tracker.lease(s0),
        }),
    });
    let slot0 = image_slot_from_frame(&f0).expect("valid gpu frame");
    let mut active: Option<ImageSlot> = None;
    let removed = commit_image_change(&mut active, Some(slot0), |_| {
        panic!("GpuTexture replacement must not invoke drop_atlas_image")
    })
    .unwrap();
    assert!(!removed);
    assert_eq!(tracker.presenting_slot(), Some(s0));
    assert_eq!(tracker.consumer_ref_count(s0), 1);

    let cleared = commit_image_change(&mut active, None, |_| {
        panic!("GpuTexture clear must not invoke drop_atlas_image")
    })
    .unwrap();
    assert!(cleared);
    drop(f0);
    assert_eq!(tracker.presenting_slot(), None);
    assert_eq!(tracker.consumer_ref_count(s0), 0);
}

#[test]
fn snapshot_retry_is_explicit_and_never_claims_a_new_frame() {
    let owner = browser(3);
    let mailbox = FrameMailbox::with_budget(owner, FrameBudget::new(64));
    mailbox
        .configure_view(
            SurfaceBounds {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            2,
            2,
        )
        .unwrap();
    let _ = mailbox.take_update();

    let token = mailbox.capture_token(SurfaceKind::View, 2, 2).unwrap();
    let frame = mailbox.copy_frame(&token, &[9u8; 16]).unwrap();
    mailbox.publish(frame).unwrap();

    assert!(matches!(
        poll_source(&mailbox, false),
        SourcePoll::Update(_)
    ));
    // The published update was acknowledged; a normal poll is empty even
    // though `latest` still exists.
    assert!(matches!(poll_source(&mailbox, false), SourcePoll::Empty));

    // Only an explicit needs_resync poll reads snapshot(), and that does
    // not consume a future update or fabricate a frame.
    match poll_source(&mailbox, true) {
        SourcePoll::Resync(update) => {
            assert_eq!(update.browser, owner);
            assert!(!update.closed);
            assert!(update.view.visible);
            assert!(update.view.frame.is_some());
        }
        _ => panic!("expected an explicit snapshot retry"),
    }
    assert!(matches!(poll_source(&mailbox, false), SourcePoll::Empty));

    // Hidden and closed states are visible through the same snapshot path.
    mailbox.set_visible(false).unwrap();
    let _ = mailbox.take_update();
    match poll_source(&mailbox, true) {
        SourcePoll::Resync(update) => assert!(!update.view.visible),
        _ => panic!("expected a hidden snapshot"),
    }

    let _ = mailbox.close();
    let _ = mailbox.take_update();
    match poll_source(&mailbox, true) {
        SourcePoll::Resync(update) => assert!(update.closed),
        _ => panic!("expected a closed snapshot"),
    }
}
