use super::kept_raster::{file_later, kept, later_held, lent, moved_art};
use crate::draw::pixels::Raster;
use crate::draw::PicturePixels;
use lumit_core::model::Layer;
use lumit_media::decode::PixelFormat;
use std::sync::Arc;

pub(super) fn stamped(
    layer: &Layer,
    lt: f64,
    origin: Option<(f32, f32)>,
    rgba: PicturePixels,
    (w, h, natural): (u32, u32, (f32, f32)),
    format: PixelFormat,
) -> PicturePixels {
    let Some(raster) = rgba.name() else {
        let mut made = rgba.into_bytes();
        stamp(layer, lt, origin, &mut made, (w, h, natural), format);
        return made.into();
    };
    let (masks, paint) = moved_art(layer, origin);
    let (nw, nh) = (f64::from(natural.0), f64::from(natural.1));
    let coverage = lumit_core::mask::coverage_name(&masks, w, h, nw, nh, lt);
    let mut hash = blake3::Hasher::new();
    hash.update(b"stamp/2/");
    hash.update(&raster.to_le_bytes());
    hash.update(&coverage.to_le_bytes());
    hash.update(&(format.bytes_per_px() as u64).to_le_bytes());
    if !paint.is_empty() {
        hash.update(&lt.to_bits().to_le_bytes());
        lumit_core::naming::feed(&mut hash, &*paint);
    }
    let name = crate::extrude::name_of(&hash);
    if let Some(alive) = later_held(name) {
        return alive;
    }
    let (masks, paint) = (masks.into_owned(), paint.into_owned());
    let make = move || {
        let stamp = || {
            let mut made = rgba.transient().bytes();
            stamp_art((&masks, &paint), lt, &mut made, (w, h, natural), format);
            Raster::Bytes(made)
        };
        match paint.is_empty() && lumit_core::mask::coverage_is_held(coverage) {
            true => kept(name, stamp),
            false => lent(name, stamp),
        }
    };
    file_later(name, PicturePixels::generated(name, None, Box::new(make)))
}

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
) -> Option<PicturePixels> {
    let (_, rgba, w, h) = neighbours.iter().find(|(o, ..)| *o == -1)?;
    if !melts(layer) {
        return None;
    }
    let format = match source {
        crate::draw::DrawSource::Pixels { format, .. } => *format,
        _ => PixelFormat::Srgb8,
    };
    let sizes = (*w, *h, natural);
    let rgba = stamped(layer, lt, None, Arc::clone(rgba).into(), sizes, format);
    let mut made = (rgba, *w, *h, natural, format);
    super::puppet_warp::apply(&mut made, layer, (lt, false), solo_at);
    Some(made.0)
}
