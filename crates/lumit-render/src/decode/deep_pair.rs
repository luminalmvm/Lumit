use super::FramePixels;
use lumit_media::decode::{depth, PixelFormat};
use std::sync::Arc;

pub(super) fn matching(
    rgba: Arc<Vec<u8>>,
    from: PixelFormat,
    to: PixelFormat,
) -> Option<Arc<Vec<u8>>> {
    match (from, to) {
        (PixelFormat::Srgb8, PixelFormat::Srgb16) => Some(Arc::new(depth::srgb16_of_bytes(&rgba))),
        (PixelFormat::Srgb16, PixelFormat::Srgb8) => Some(Arc::new(depth::srgb8_of(&rgba))),
        _ if from == to => Some(rgba),
        _ => None,
    }
}

pub(super) fn blend(a: &FramePixels, b: &FramePixels, w: f32) -> Arc<Vec<u8>> {
    let blend = match a.format {
        PixelFormat::Srgb8 => lumit_core::pixels::blend_rgba,
        PixelFormat::Srgb16 => lumit_core::pixels::blend_u16,
        PixelFormat::LinearF32 => lumit_core::pixels::blend_f32,
    };
    Arc::new(blend(&a.rgba, &b.rgba, w))
}

pub(super) fn synthesise(
    a: &FramePixels,
    b: &FramePixels,
    paint: impl FnOnce(&[u8], &[u8]) -> Vec<u8>,
) -> Vec<u8> {
    if a.format == PixelFormat::LinearF32 {
        return paint(&a.rgba, &b.rgba);
    }
    let painted = paint(&depth::f32_codes_of(&a.rgba), &depth::f32_codes_of(&b.rgba));
    depth::srgb16_of_codes(&painted)
}

pub(super) fn grays(
    a: &FramePixels,
    b: &FramePixels,
    (w, h): (usize, usize),
    set: &lumit_flow::FlowSettings,
) -> (lumit_flow::Gray, lumit_flow::Gray, bool) {
    match a.format {
        PixelFormat::Srgb16 => lumit_flow::flow_grays(
            &depth::srgb8_of(&a.rgba),
            &depth::srgb8_of(&b.rgba),
            w,
            h,
            set,
        ),
        PixelFormat::LinearF32 => lumit_flow::flow_grays_f32(&a.rgba, &b.rgba, w, h, set),
        PixelFormat::Srgb8 => lumit_flow::flow_grays(&a.rgba, &b.rgba, w, h, set),
    }
}
