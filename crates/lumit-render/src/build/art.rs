use super::kept_raster::moved_art;
use lumit_core::model::Layer;
use lumit_media::decode::PixelFormat;
use std::sync::Arc;

pub(super) fn stamp(
    layer: &Layer,
    lt: f64,
    origin: Option<(f32, f32)>,
    rgba: &mut Arc<Vec<u8>>,
    sizes: (u32, u32, (f32, f32)),
    format: PixelFormat,
) {
    let (masks, paint) = moved_art(layer, origin);
    stamp_art((&masks, &paint), lt, rgba, sizes, format);
}

fn stamp_art(
    (masks, paint): (&[lumit_core::mask::Mask], &[lumit_core::paint::PaintStroke]),
    lt: f64,
    rgba: &mut Arc<Vec<u8>>,
    (w, h, natural): (u32, u32, (f32, f32)),
    format: PixelFormat,
) {
    let rgba = Arc::make_mut(rgba);
    let paint_at = |rgba: &mut [u8], strokes: fn(&mut [u8], u32, u32, f64, f64, &[_], f64)| {
        let (nw, nh) = (f64::from(natural.0), f64::from(natural.1));
        strokes(rgba, w, h, nw, nh, paint, lt);
    };
    match format {
        PixelFormat::LinearF32 => paint_at(rgba, lumit_core::paint::apply_strokes_f32),
        PixelFormat::Srgb8 => paint_at(rgba, lumit_core::paint::apply_strokes),
        PixelFormat::Srgb16 if !paint.is_empty() => {
            let mut linear = lumit_media::decode::depth::linear_f32_of(rgba);
            paint_at(&mut linear, lumit_core::paint::apply_strokes_f32);
            *rgba = lumit_media::decode::depth::srgb16_of_linear(&linear);
        }
        PixelFormat::Srgb16 => {}
    }
    let gate = match format {
        PixelFormat::LinearF32 => lumit_core::mask::apply_masks_f32,
        PixelFormat::Srgb8 => lumit_core::mask::apply_masks,
        PixelFormat::Srgb16 => apply_masks_u16,
    };
    gate(
        rgba,
        w,
        h,
        f64::from(natural.0),
        f64::from(natural.1),
        masks,
        lt,
    );
}

fn apply_masks_u16(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    natural_w: f64,
    natural_h: f64,
    masks: &[lumit_core::mask::Mask],
    t: f64,
) {
    if masks.is_empty() {
        return;
    }
    let total = lumit_core::mask::combined_coverage(masks, w, h, natural_w, natural_h, t);
    for (px, cov) in rgba.chunks_exact_mut(8).zip(total) {
        let a = u32::from(u16::from_le_bytes([px[6], px[7]])) * u32::from(cov) / 255;
        px[6..8].copy_from_slice(&(a as u16).to_le_bytes());
    }
}

fn melts(layer: &Layer) -> bool {
    let dressed = !layer.masks.is_empty() || !layer.paint.is_empty() || layer.puppet.is_some();
    let live = |e: &lumit_core::model::EffectInstance| {
        e.enabled
            && lumit_core::fx::temporal::effect_flow_neighbour(&e.effect.match_name) == Some(-1)
    };
    dressed && layer.switches.fx && layer.effects.iter().any(live)
}

pub(super) fn before(
    layer: &Layer,
    neighbours: &[(i32, Arc<Vec<u8>>, u32, u32)],
    lt: f64,
    source: &crate::draw::DrawSource,
    natural: (f32, f32),
    solo_at: &impl Fn(&Layer, f64) -> Option<super::LayerPixels>,
) -> Option<Arc<Vec<u8>>> {
    let (_, rgba, w, h) = neighbours.iter().find(|(o, ..)| *o == -1)?;
    if !melts(layer) {
        return None;
    }
    let format = match source {
        crate::draw::DrawSource::Pixels { format, .. } => *format,
        _ => PixelFormat::Srgb8,
    };
    let sizes = (*w, *h, natural);
    let mut rgba = Arc::clone(rgba);
    stamp(layer, lt, None, &mut rgba, sizes, format);
    let mut made = (rgba, *w, *h, natural, format);
    super::puppet_warp::apply(&mut made, layer, lt, solo_at, false);
    Some(made.0)
}
