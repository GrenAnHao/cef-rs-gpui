use super::*;
use cef_rs_core::{
    contracts::RuntimeGeneration,
    frame_budget::FrameBudget,
    mailbox::{FrameMailbox, SurfaceBounds},
};
use gpui::point;

fn browser(local: u64) -> BrowserId {
    BrowserId::new(RuntimeGeneration::new(7), local)
}

fn surface(generation: u64, pixel_width: u32, pixel_height: u32) -> SurfaceSnapshot {
    SurfaceSnapshot {
        generation,
        bounds: SurfaceBounds {
            x: 0,
            y: 0,
            width: pixel_width as i32,
            height: pixel_height as i32,
        },
        visible: true,
        pixel_width,
        pixel_height,
        frame: None,
    }
}

fn info(browser: BrowserId, generation: u64, width: u32, height: u32) -> FrameInfo {
    FrameInfo {
        browser,
        surface: SurfaceKind::View,
        surface_generation: generation,
        sequence: 9,
        width,
        height,
        format: PixelFormat::PremultipliedBgra8,
    }
}

fn test_image(width: u32, height: u32) -> Arc<RenderImage> {
    let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(
        width,
        height,
        vec![0u8; (width as usize) * (height as usize) * 4],
    )
    .expect("test image dimensions are valid");
    Arc::new(RenderImage::new(smallvec![Frame::new(buffer)]))
}

mod surface_and_popup;
mod ux_zoom_and_routing;
