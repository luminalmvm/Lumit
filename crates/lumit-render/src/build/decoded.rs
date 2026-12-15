use std::sync::Arc;

use lumit_core::model::Layer;
use uuid::Uuid;

use super::{LayerPixels, PixelsByLayer};
use crate::decode::{source::DecodedSource, CompLayerPixels};
use crate::draw::{DrawSource, ResidentInput};

pub(super) fn resident<'a>(pixels: &PixelsByLayer<'a>, layer: Uuid) -> Option<&'a CompLayerPixels> {
    let lp = pixels.get(&layer).copied()?;
    lp.source.texture()?;
    Some(lp)
}

pub(super) fn picture(
    lp: &CompLayerPixels,
    colour_space: Option<String>,
) -> crate::overlap::Picture {
    let source = match &lp.source {
        DecodedSource::Host(rgba) => DrawSource::Pixels {
            rgba: Arc::clone(rgba).into(),
            tex_w: lp.width,
            tex_h: lp.height,
            format: lp.format,
            colour_space,
        },
        DecodedSource::Gpu {
            texture,
            neighbours,
            motion,
        } => DrawSource::Resident {
            texture: texture.clone(),
            colour_space,
            coverage: None,
            neighbours: neighbours.clone(),
            motion: motion.clone(),
        },
    };
    (source, (lp.natural_w as f32, lp.natural_h as f32))
}

pub(super) fn masked_picture(
    lp: &CompLayerPixels,
    colour_space: Option<String>,
    layer: &Layer,
    lt: f64,
) -> crate::overlap::Picture {
    let (mut draw, natural) = picture(lp, colour_space);
    if let DrawSource::Resident { coverage, .. } = &mut draw {
        *coverage = mask_coverage(lp, layer, lt);
    }
    (draw, natural)
}

fn mask_coverage(lp: &CompLayerPixels, layer: &Layer, lt: f64) -> Option<Vec<u8>> {
    layer
        .masks
        .iter()
        .any(|mask| mask.does_something_at(lt))
        .then(|| {
            lumit_core::mask::combined_coverage(
                &layer.masks,
                lp.width,
                lp.height,
                f64::from(lp.natural_w),
                f64::from(lp.natural_h),
                lt,
            )
        })
}

pub(super) fn input(
    pixels: &PixelsByLayer<'_>,
    layer: &Layer,
    lt: f64,
    masks: bool,
    picture: impl FnOnce(&Layer) -> Option<LayerPixels<crate::draw::PicturePixels>>,
) -> Option<(
    LayerPixels<crate::draw::PicturePixels>,
    Option<ResidentInput>,
)> {
    let Some(lp) = resident(pixels, layer.id) else {
        let mut bare;
        let src = if masks || layer.masks.is_empty() {
            layer
        } else {
            bare = layer.clone();
            bare.masks.clear();
            &bare
        };
        return Some((picture(src)?, None));
    };
    let input = ResidentInput {
        texture: lp.source.texture()?.clone(),
        coverage: masks.then(|| mask_coverage(lp, layer, lt)).flatten(),
        source_key: lp.source_key,
    };
    Some((
        (
            Default::default(),
            lp.width,
            lp.height,
            (lp.natural_w as f32, lp.natural_h as f32),
            lp.format,
        ),
        Some(input),
    ))
}
pub(super) fn shutter_average(
    layer: &Layer,
    lp: &CompLayerPixels,
    rgba: &Arc<Vec<u8>>,
    lt: f64,
) -> Arc<Vec<u8>> {
    let offsets = match lumit_core::fx::temporal::stack_accumulation_mb(
        &layer.effects,
        layer.switches.fx,
        lt,
    ) {
        Some(p) if !layer.is_adjustment() => (p.sample_offsets(), p.mix),
        _ => return Arc::clone(rgba),
    };
    let (offsets, mix) = offsets;
    if offsets.is_empty() {
        return Arc::clone(rgba);
    }
    let n = rgba.len();
    let mut sum = vec![0u32; n];
    for bits in offsets.iter().map(|off| off.to_bits()) {
        let moment = match lp.shutter.iter().find(|(o, _)| o.to_bits() == bits) {
            Some((_, None)) => continue,
            Some((_, Some(m))) => m.source.host().filter(|bytes| bytes.len() == n),
            _ => None,
        };
        for (s, &b) in sum.iter_mut().zip(moment.unwrap_or(rgba).iter()) {
            *s += u32::from(b);
        }
    }
    let count = offsets.len() as u32;
    let average: Vec<u8> = sum
        .iter()
        .map(|&s| ((s + count / 2) / count) as u8)
        .collect();
    Arc::new(if mix >= 1.0 {
        average
    } else {
        lumit_core::pixels::blend_rgba(rgba, &average, mix as f32)
    })
}
