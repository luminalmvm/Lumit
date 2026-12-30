use super::FramePixels;
use lumit_media::decode::{depth, PixelFormat};
use rayon::prelude::*;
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

pub(super) fn fitted(p: FramePixels, like: &FramePixels) -> Option<FramePixels> {
    let (from, to) = ((p.width, p.height), (like.width, like.height));
    let rgba = if from == to {
        p.rgba
    } else {
        let whole = (to.0, to.1, 0, 0);
        Arc::new(crate::overlap::resized(
            &p.rgba,
            p.format,
            (from, to),
            whole,
        ))
    };
    Some(FramePixels {
        width: to.0,
        height: to.1,
        rgba: matching(rgba, p.format, like.format)?,
        format: like.format,
        frame: p.frame,
        item: p.item,
    })
}

pub(super) fn blend(a: &FramePixels, b: &FramePixels, w: f32) -> Arc<Vec<u8>> {
    let blend = match a.format {
        PixelFormat::Srgb8 => lumit_core::pixels::blend_rgba,
        PixelFormat::Srgb16 => lumit_core::pixels::blend_u16,
        PixelFormat::LinearF32 => lumit_core::pixels::blend_f32,
    };
    if [a, b].into_iter().all(solid) {
        return Arc::new(blend(&a.rgba, &b.rgba, w));
    }
    let deep = |p: &FramePixels| match p.format {
        PixelFormat::Srgb8 => depth::f32_codes_of(&depth::srgb16_of_bytes(&p.rgba)),
        PixelFormat::Srgb16 => depth::f32_codes_of(&p.rgba),
        PixelFormat::LinearF32 => p.rgba.to_vec(),
    };
    let mixed = lumit_flow::crossfade_as::<lumit_flow::Floats>(&deep(a), &deep(b), w);
    Arc::new(match a.format {
        PixelFormat::Srgb8 => depth::srgb8_of(&depth::srgb16_of_codes(&mixed)),
        PixelFormat::Srgb16 => depth::srgb16_of_codes(&mixed),
        PixelFormat::LinearF32 => mixed,
    })
}

fn solid(p: &FramePixels) -> bool {
    let size = p.format.bytes_per_px();
    let full: &[u8] = match p.format {
        PixelFormat::Srgb8 => &[255],
        PixelFormat::Srgb16 => &[255, 255],
        PixelFormat::LinearF32 => &[0, 0, 128, 63],
    };
    p.rgba
        .par_chunks(size << 14)
        .all(|run| run.chunks_exact(size).all(|px| px.ends_with(full)))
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
