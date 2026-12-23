use lumit_core::model::Layer;
use lumit_media::decode::PixelFormat;
use std::sync::Arc;

pub(super) fn stamped(
    layer: &Layer,
    (lt, raster): (f64, Option<u128>),
    origin: Option<(f32, f32)>,
    rgba: crate::draw::Bytes,
    (w, h, natural): (u32, u32, (f32, f32)),
    format: PixelFormat,
) -> crate::draw::Bytes {
    let name = raster
        .filter(|_| !super::outlines_only())
        .and_then(|r| stamp_name(r, layer, lt, origin, (w, h, natural), format));
    let Some(name) = name else {
        let mut made = rgba.into_arc();
        stamp(layer, lt, origin, &mut made, (w, h, natural), format);
        return made.into();
    };
    if let Some(alive) = super::kept_raster::later_held(name) {
        return alive;
    }
    let (masks, paint) = super::kept_raster::moved_art(layer, origin);
    let (masks, paint) = (masks.into_owned(), paint.into_owned());
    let make = move || {
        super::kept_raster::kept_stamp(name, (w, h, natural), || {
            let mut made = rgba.transient();
            stamp_art((&masks, &paint), lt, &mut made, (w, h, natural), format);
            made
        })
    };
    super::kept_raster::file_later(name, crate::draw::Bytes::raster(name, None, Box::new(make)))
}

fn stamp_name(
    raster: u128,
    layer: &Layer,
    lt: f64,
    origin: Option<(f32, f32)>,
    (w, h, natural): (u32, u32, (f32, f32)),
    format: PixelFormat,
) -> Option<u128> {
    let mut hash = blake3::Hasher::new();
    hash.update(b"stamp/1/");
    hash.update(&raster.to_le_bytes());
    hash.update(&lt.to_bits().to_le_bytes());
    let (x, y) = origin.unwrap_or_default();
    for v in [x, y, natural.0, natural.1] {
        hash.update(&v.to_bits().to_le_bytes());
    }
    hash.update(&w.to_le_bytes());
    hash.update(&h.to_le_bytes());
    hash.update(format!("{format:?}").as_bytes());
    hash.update(&serde_json::to_vec(&layer.masks).ok()?);
    hash.update(&serde_json::to_vec(&layer.paint).ok()?);
    Some(crate::extrude::name_of(&hash))
}

pub(super) fn stamp(
    layer: &Layer,
    lt: f64,
    origin: Option<(f32, f32)>,
    rgba: &mut Arc<Vec<u8>>,
    sizes: (u32, u32, (f32, f32)),
    format: PixelFormat,
) {
    let (masks, paint) = super::kept_raster::moved_art(layer, origin);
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
