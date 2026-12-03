use super::*;

pub(in crate::view) fn apply_mirror_state(
    composition: &mut Option<String>,
    selection: &mut std::ops::Range<usize>,
    effect: Option<MirrorEffect>,
) {
    match effect {
        Some(MirrorEffect::Mark {
            text,
            selection: next,
        }) => {
            *composition = Some(text);
            *selection = next;
        }
        Some(MirrorEffect::Clear) => {
            *composition = None;
            *selection = 0..0;
        }
        None => {}
    }
}

pub(in crate::view) fn input_geometry_changed(
    previous: Option<(f32, f32, f32, f32)>,
    next: (f32, f32, f32, f32),
) -> bool {
    previous.is_some_and(|previous| previous != next)
}

pub(in crate::view) fn bounded_replacement(range: std::ops::Range<usize>) -> Option<Utf16Range> {
    if range.start > range.end || range.end > MAX_INPUT_RANGE_UTF16 {
        return None;
    }
    Some(Utf16Range {
        start: u32::try_from(range.start).ok()?,
        end: u32::try_from(range.end).ok()?,
    })
}

pub(crate) fn compute_surface_transform_params(
    bounds_dip: (f32, f32, f32, f32),
    angle_deg: f32,
    fit_to_bounds: bool,
) -> (f32, f32) {
    if !angle_deg.is_finite() || angle_deg.abs() <= 1e-4 {
        return (0.0, 1.0);
    }
    let rad = angle_deg.to_radians();
    let (_, _, w, h) = bounds_dip;
    if !fit_to_bounds || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return (rad, 1.0);
    }
    let c = rad.cos().abs();
    let s = rad.sin().abs();
    let denom_x = w * c + h * s;
    let denom_y = w * s + h * c;
    let scale = if denom_x > 1e-4 && denom_y > 1e-4 {
        (w / denom_x).min(h / denom_y).clamp(0.05, 1.0)
    } else {
        1.0
    };
    (rad, scale)
}

pub(crate) fn inverse_transform_surface_point(
    bounds: (f32, f32, f32, f32),
    position: (f32, f32),
    angle_deg: f32,
    fit_to_bounds: bool,
) -> (f32, f32) {
    let (x, y, width, height) = bounds;
    let (px, py) = position;
    if !angle_deg.is_finite()
        || angle_deg.abs() <= 1e-4
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || !px.is_finite()
        || !py.is_finite()
    {
        return position;
    }
    let (rad, fit_scale) = compute_surface_transform_params(bounds, angle_deg, fit_to_bounds);
    let cx = x + width * 0.5;
    let cy = y + height * 0.5;
    let dx = (px - cx) / fit_scale;
    let dy = (py - cy) / fit_scale;
    let (sin_r, cos_r) = rad.sin_cos();
    let ux = dx * cos_r + dy * sin_r;
    let uy = -dx * sin_r + dy * cos_r;
    (cx + ux, cy + uy)
}

pub(in crate::view) fn translate_point_transformed(
    bounds: (f32, f32, f32, f32),
    position: (f32, f32),
    angle_deg: f32,
    fit_to_bounds: bool,
    outside: bool,
) -> Option<(i32, i32)> {
    let mapped = inverse_transform_surface_point(bounds, position, angle_deg, fit_to_bounds);
    translate_point(bounds, mapped, outside)
}

pub(in crate::view) fn translate_point(
    bounds: (f32, f32, f32, f32),
    position: (f32, f32),
    outside: bool,
) -> Option<(i32, i32)> {
    let (x, y, width, height) = bounds;
    let (px, py) = position;
    if ![x, y, width, height, px, py, x + width, y + height]
        .into_iter()
        .all(f32::is_finite)
        || width <= 0.
        || height <= 0.
        || width >= i32::MAX as f32
        || height >= i32::MAX as f32
        || (px - x).abs() >= i32::MAX as f32
        || (py - y).abs() >= i32::MAX as f32
        || (!outside && (px < x || px >= x + width || py < y || py >= y + height))
    {
        return None;
    }
    let (vx, vy) = keymap::to_view_point(position, (x, y), (width, height))?;
    if outside {
        Some((vx, vy))
    } else {
        let max_x = (width.round() as i32 - 1).max(0);
        let max_y = (height.round() as i32 - 1).max(0);
        Some((vx.clamp(0, max_x), vy.clamp(0, max_y)))
    }
}

pub(in crate::view) fn normalize_click_count(button: InputButton, raw_count: u8) -> u8 {
    if button == InputButton::Right || raw_count > 3 {
        1
    } else {
        raw_count
    }
}

pub(in crate::view) fn os_any_mouse_button_down() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetKeyState(nVirtKey: i32) -> i16;
    }
    // VK_LBUTTON (0x01), VK_RBUTTON (0x02), VK_MBUTTON (0x04),
    // VK_XBUTTON1 (0x05), VK_XBUTTON2 (0x06)
    unsafe {
        GetKeyState(0x01) < 0
            || GetKeyState(0x02) < 0
            || GetKeyState(0x04) < 0
            || GetKeyState(0x05) < 0
            || GetKeyState(0x06) < 0
    }
}

pub(in crate::view) fn input_button(button: MouseButton) -> Option<InputButton> {
    match button {
        MouseButton::Left => Some(InputButton::Left),
        MouseButton::Middle => Some(InputButton::Middle),
        MouseButton::Right => Some(InputButton::Right),
        MouseButton::Navigate(gpui::NavigationDirection::Back) => Some(InputButton::Back),
        MouseButton::Navigate(gpui::NavigationDirection::Forward) => Some(InputButton::Forward),
    }
}

pub(in crate::view) fn mouse_modifiers(modifiers: gpui::Modifiers) -> MouseModifiers {
    MouseModifiers {
        shift: modifiers.shift,
        control: modifiers.control,
        alt: modifiers.alt,
        platform: modifiers.platform,
    }
}

pub(crate) fn compute_pinch_zoom(current_level: f64, delta: f32) -> Option<f64> {
    if !current_level.is_finite() || !delta.is_finite() || delta == 0.0 {
        return None;
    }
    let factor = (1.0 + f64::from(delta)).max(0.05);
    let next = current_level + factor.ln() / 1.2_f64.ln();
    Some(next.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL))
}

pub(crate) fn align_view_frame_target(
    bounds: Bounds<Pixels>,
    frame_w: u32,
    frame_h: u32,
    window_scale: f32,
    captured_scale: Option<f32>,
) -> Result<Bounds<Pixels>, ViewError> {
    let window_scale = checked_scale(window_scale)?;
    let raw = frame_target(bounds.origin, frame_w, frame_h, window_scale)?;
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    if bw.is_finite() && bh.is_finite() && bw > 0.0 && bh > 0.0 {
        // Transitional frame captured at a previous monitor DPI: if it filled the
        // container at its capture scale, fill the container bounds instead of
        // shrinking into the top-left corner until the next DPI frame arrives.
        if let Some(cap) = captured_scale
            && cap.is_finite()
            && cap > 0.0
            && (cap - window_scale).abs() > 1e-3
        {
            let cap_w = frame_w as f32 / cap;
            let cap_h = frame_h as f32 / cap;
            if (cap_w - bw).abs() <= 2.0 && (cap_h - bh).abs() <= 2.0 {
                return Ok(bounds);
            }
        }
        // Same-DPI ceil/subpixel rounding tolerance (e.g. 1.25 / 1.5 / 1.75 DPI).
        if (f32::from(raw.size.width) - bw).abs() <= 1.5
            && (f32::from(raw.size.height) - bh).abs() <= 1.5
        {
            return Ok(bounds);
        }
    }
    Ok(raw)
}

pub(in crate::view) fn reconcile_zoom_from_snapshot(
    nav_zoom_milli: i32,
    now: Instant,
    ux: &mut ViewUxState,
    pending_zoom: &mut Option<PendingZoom>,
) {
    if let Some(pending) = *pending_zoom {
        if (nav_zoom_milli - pending.target_milli).abs() <= 2 {
            ux.zoom_level_milli = nav_zoom_milli;
            *pending_zoom = None;
            return;
        }
        if now.saturating_duration_since(pending.submitted_at) >= Duration::from_millis(500) {
            ux.zoom_level_milli = nav_zoom_milli;
            *pending_zoom = None;
            return;
        }
        ux.zoom_level_milli = pending.target_milli;
        return;
    }
    ux.zoom_level_milli = nav_zoom_milli;
}

/// One snapshot/update read used by `consume`.
///
/// `Resync` is deliberately distinguishable from `Update`: a snapshot attempt
/// must not be counted as a new CEF frame. Only when there is no pending update
/// and the previous conversion asked for a retry is `snapshot()` consulted.
pub(in crate::view) enum SourcePoll {
    Update(FrameUpdate),
    Resync(FrameUpdate),
    Empty,
}

pub(in crate::view) fn poll_source(source: &dyn FrameSource, needs_resync: bool) -> SourcePoll {
    if let Some(update) = source.take_update() {
        return SourcePoll::Update(update);
    }
    if needs_resync {
        return SourcePoll::Resync(source.snapshot());
    }
    SourcePoll::Empty
}

/// Replaces or clears an image slot as one transaction.
///
/// The old owner is cloned for the window operation and remains in `slot`
/// until that operation succeeds. On failure the complete old slot (image and
/// metadata) is restored and the candidate is dropped; the caller reports the
/// error instead of accepting a half-updated image. `drop_old` is injected so
/// the real view path and the unit test exercise the same implementation.
pub(in crate::view) fn commit_image_change(
    slot: &mut Option<ImageSlot>,
    candidate: Option<ImageSlot>,
    mut drop_old: impl FnMut(Arc<RenderImage>) -> Result<(), String>,
) -> Result<bool, String> {
    let mark_candidate_presenting = |cand: &Option<ImageSlot>| {
        if let Some(next) = cand
            && let PresentedContent::GpuTexture(frame) = &next.content
            && let Some(gpu) = frame.gpu_texture()
        {
            gpu.lease.tracker().mark_presenting(gpu.slot_index);
        }
    };
    let Some(old) = slot.take() else {
        mark_candidate_presenting(&candidate);
        *slot = candidate;
        return Ok(false);
    };
    let drop_res = match &old.content {
        PresentedContent::CpuImage(image) => drop_old(image.clone()),
        PresentedContent::GpuTexture(_) => Ok(()),
    };
    match drop_res {
        Ok(()) => {
            mark_candidate_presenting(&candidate);
            *slot = candidate;
            Ok(true)
        }
        Err(error) => {
            *slot = Some(old);
            Err(error)
        }
    }
}

pub(in crate::view) fn drop_atlas_image(
    window: &mut Window,
    image: Arc<RenderImage>,
) -> Result<(), String> {
    window
        .drop_image(image)
        .map_err(|error| format!("drop_image failed: {error:#}"))
}

/// Builds the real `RenderImage` from a budgeted frame.
///
/// The exclusive CPU copy is reserved from the Browser's ledger, then moved
/// into `image::Frame` via `try_into_owner`. The ledger keeps a strong owner
/// reference, so the allocation is refunded only after the last `RenderImage`
/// Arc is actually destroyed. This mirrors the verified root UI adapter and
/// adds no parallel frame format or zero-copy assumption.
#[cfg(test)]
pub(in crate::view) fn render_image_from_frame(
    frame: &OwnedFrame,
) -> Result<Arc<RenderImage>, FrameError> {
    render_image_from_surface(frame, SurfaceKind::View)
}

pub(in crate::view) fn render_image_from_surface(
    frame: &OwnedFrame,
    kind: SurfaceKind,
) -> Result<Arc<RenderImage>, FrameError> {
    let info = frame.info;
    if info.surface != kind || info.format != PixelFormat::PremultipliedBgra8 {
        return Err(FrameError::WrongIdentity);
    }
    if info.width == 0 || info.height == 0 || info.sequence == 0 {
        return Err(FrameError::InvalidDimensions);
    }
    let expected = (info.width as usize)
        .checked_mul(info.height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(FrameError::InvalidDimensions)?;
    let pixels = frame.cpu_pixels().ok_or(FrameError::WrongIdentity)?;
    if pixels.len() != expected {
        return Err(FrameError::InvalidDimensions);
    }
    let (width, height) = (info.width, info.height);
    pixels.copy_buffer()?.try_into_owner(|pixels| {
        let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)
            .ok_or(FrameError::InvalidDimensions)?;
        Ok::<_, FrameError>(Arc::new(RenderImage::new(smallvec![Frame::new(buffer)])))
    })
}

pub(in crate::view) fn image_slot_from_frame(
    frame: &Arc<OwnedFrame>,
) -> Result<ImageSlot, FrameError> {
    image_slot_from_surface(frame, SurfaceKind::View)
}

pub(in crate::view) fn image_slot_from_surface(
    frame: &Arc<OwnedFrame>,
    kind: SurfaceKind,
) -> Result<ImageSlot, FrameError> {
    match &frame.payload {
        FramePayload::CpuBgra { .. } => {
            image_slot_with_image(frame, render_image_from_surface(frame, kind)?)
        }
        FramePayload::GpuSharedTexture(gpu) => {
            let info = frame.info;
            if info.surface != kind || info.format != PixelFormat::PremultipliedBgra8 {
                return Err(FrameError::WrongIdentity);
            }
            if info.width == 0
                || info.height == 0
                || info.sequence == 0
                || gpu.width != info.width
                || gpu.height != info.height
                || gpu.shared_handle == 0
            {
                return Err(FrameError::InvalidDimensions);
            }
            Ok(ImageSlot {
                content: PresentedContent::GpuTexture(Arc::clone(frame)),
                sequence: info.sequence,
                generation: info.surface_generation,
                width: info.width,
                height: info.height,
                captured_scale: None,
                backdrop_rgb: 0xffffff,
            })
        }
    }
}

pub(in crate::view) fn sample_frame_backdrop_rgb(frame: &OwnedFrame) -> u32 {
    let w = frame.info.width as usize;
    let h = frame.info.height as usize;
    let Some(bytes) = frame.cpu_pixels().map(|buffer| buffer.as_slice()) else {
        return 0xffffff;
    };
    if w == 0 || h == 0 || bytes.len() < w.saturating_mul(h).saturating_mul(4) {
        return 0xffffff;
    }
    let read_px = |x: usize, y: usize| -> u32 {
        let idx = (y * w + x) * 4;
        let (b, g, r, a) = (bytes[idx], bytes[idx + 1], bytes[idx + 2], bytes[idx + 3]);
        if a == 0 {
            return 0xffffff;
        }
        if a == 255 {
            return ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
        let unprem = |c: u8| ((c as u32 * 255 + (a as u32 / 2)) / a as u32).min(255);
        (unprem(r) << 16) | (unprem(g) << 8) | unprem(b)
    };
    let c0 = read_px(w - 1, h / 2);
    let c1 = read_px(w / 2, h - 1);
    let c2 = read_px(w - 1, h - 1);
    if c0 == c1 || c0 == c2 { c0 } else { c1 }
}

pub(in crate::view) fn image_slot_with_image(
    frame: &OwnedFrame,
    image: Arc<RenderImage>,
) -> Result<ImageSlot, FrameError> {
    Ok(ImageSlot {
        content: PresentedContent::CpuImage(image),
        sequence: frame.info.sequence,
        generation: frame.info.surface_generation,
        width: frame.info.width,
        height: frame.info.height,
        captured_scale: None,
        backdrop_rgb: sample_frame_backdrop_rgb(frame),
    })
}

/// Whether a retained frame may be presented for this exact VIEW target.
/// A frame from another Browser, surface, generation or pixel target is stale
/// and must not replace good pixels.
pub(in crate::view) fn frame_is_current(
    browser: BrowserId,
    view: &SurfaceSnapshot,
    info: &FrameInfo,
) -> bool {
    surface_frame_is_current(browser, view, info, SurfaceKind::View)
}

pub(in crate::view) fn surface_frame_is_current(
    browser: BrowserId,
    view: &SurfaceSnapshot,
    info: &FrameInfo,
    kind: SurfaceKind,
) -> bool {
    info.browser == browser
        && info.surface == kind
        && info.surface_generation == view.generation
        && info.width == view.pixel_width
        && info.height == view.pixel_height
        && info.format == PixelFormat::PremultipliedBgra8
        && info.sequence != 0
}

/// VIEW DIP extent uses the original adapter's rounding. Invalid platform
/// geometry is refused rather than silently inventing a scale of one.
pub(in crate::view) fn viewport_for(
    bounds: Bounds<Pixels>,
    scale: f32,
) -> Result<Viewport, ViewError> {
    let width = f32::from(bounds.size.width).round().max(1.0);
    let height = f32::from(bounds.size.height).round().max(1.0);
    if !f32::from(bounds.size.width).is_finite()
        || !f32::from(bounds.size.height).is_finite()
        || width >= i32::MAX as f32
        || height >= i32::MAX as f32
    {
        return Err(ViewError::InvalidGeometry);
    }
    Ok(Viewport {
        width: width as i32,
        height: height as i32,
        scale: checked_scale(scale)?,
    })
}

/// 1:1 placement of a captured frame inside the surface. Device pixels divided
/// by the window scale give the DIP box the frame was painted for.
pub(in crate::view) fn frame_target(
    origin: Point<Pixels>,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<Bounds<Pixels>, ViewError> {
    let scale = checked_scale(scale)?;
    Ok(Bounds {
        origin,
        size: size(px(width as f32 / scale), px(height as f32 / scale)),
    })
}

pub(in crate::view) fn source_matches_viewport(source: &FrameUpdate, target: Viewport) -> bool {
    let width = (target.width as f32 * target.scale).ceil();
    let height = (target.height as f32 * target.scale).ceil();
    source.viewport == Some(target)
        && width.is_finite()
        && height.is_finite()
        && width > 0.
        && height > 0.
        && source.view.bounds.width == target.width
        && source.view.bounds.height == target.height
        && source.view.pixel_width == width as u32
        && source.view.pixel_height == height as u32
}

pub(in crate::view) fn popup_requires_clear(
    old_generation: u64,
    old_bounds: (i32, i32, i32, i32),
    generation: u64,
    bounds: (i32, i32, i32, i32),
    visible: bool,
) -> bool {
    !visible || old_generation != generation || old_bounds != bounds
}

pub(in crate::view) fn popup_origin(
    origin: Point<Pixels>,
    bounds: (i32, i32, i32, i32),
) -> Point<Pixels> {
    gpui::point(
        origin.x + px(bounds.0 as f32),
        origin.y + px(bounds.1 as f32),
    )
}

pub(crate) fn checked_scale(scale: f32) -> Result<f32, ViewError> {
    if scale.is_finite() && scale > 0.0 {
        Ok(scale)
    } else {
        Err(ViewError::InvalidGeometry)
    }
}

pub(crate) fn window_identity(window: &Window) -> u64 {
    window.window_handle().window_id().as_u64()
}

pub(crate) fn bounds_dip(bounds: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

pub(in crate::view) fn surface_cursor_key(browser: BrowserId) -> u64 {
    browser.runtime().value().rotate_left(32) ^ browser.local()
}

pub(in crate::view) fn surface_bounds_to_px(
    bounds: (f32, f32, f32, f32),
    scale: f32,
) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = bounds;
    if ![x, y, w, h, scale].into_iter().all(f32::is_finite) || scale <= 0.0 || w <= 0.0 || h <= 0.0
    {
        return (0, 0, 0, 0);
    }
    let left = (x * scale).floor() as i32;
    let top = (y * scale).floor() as i32;
    let right = ((x + w) * scale).ceil() as i32;
    let bottom = ((y + h) * scale).ceil() as i32;
    (left, top, right, bottom)
}
