use rayon::prelude::*;
use std::sync::Arc;

const SHUTTER_RUN: usize = 16384;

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

pub(super) type Input = (LayerPixels, Option<ResidentInput>);

pub(super) fn input(
    pixels: &PixelsByLayer<'_>,
    layer: &Layer,
    lt: f64,
    masks: bool,
    picture: &impl Fn(&Layer) -> Option<LayerPixels>,
) -> Option<Input> {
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

pub(super) fn same_layout(one: &CompLayerPixels, other: &CompLayerPixels) -> bool {
    (one.width, one.height, one.format) == (other.width, other.height, other.format)
}

pub(super) fn shutter_average(
    layer: &Layer,
    lp: &CompLayerPixels,
    rgba: &Arc<Vec<u8>>,
    lt: f64,
) -> Arc<Vec<u8>> {
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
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
    if lp.format != lumit_media::decode::PixelFormat::Srgb8 {
        return wide_average(lp, rgba, &offsets, mix);
    }
    let n = rgba.len();
    let mut moments: Vec<(&[u8], u32)> = Vec::new();
    for bits in offsets.iter().map(|off| off.to_bits()) {
        let moment = match lp.shutter.iter().find(|(o, _)| o.to_bits() == bits) {
            Some((_, None)) => continue,
            Some((_, Some(m))) if same_layout(m, lp) => m
                .source
                .host()
                .filter(|v| v.len() == n)
                .unwrap_or(rgba)
                .as_slice(),
            _ => rgba.as_slice(),
        };
        match moments.iter_mut().find(|(m, _)| std::ptr::eq(*m, moment)) {
            Some((_, times)) => *times += 1,
            None => moments.push((moment, 1)),
        }
    }
    let count = offsets.len() as u32;
    let solid = |m: &[u8]| {
        m.par_chunks(SHUTTER_RUN)
            .all(|m| m[3..].iter().step_by(4).all(|a| *a == u8::MAX))
    };
    if moments.iter().map(|(_, times)| times).sum::<u32>() != count
        || !solid(rgba)
        || !moments.iter().all(|(m, _)| solid(m))
    {
        return wide_average(lp, rgba, &offsets, mix);
    }
    let mean: Vec<u8> = (0..=255 * count)
        .map(|s| ((s + count / 2) / count) as u8)
        .collect();
    let mut average = vec![0u8; n];
    average
        .par_chunks_mut(SHUTTER_RUN)
        .enumerate()
        .for_each(|(k, out)| {
            let from = k * SHUTTER_RUN;
            let mut sum = [0u32; SHUTTER_RUN];
            for (moment, times) in &moments {
                for (s, &b) in sum.iter_mut().zip(&moment[from..from + out.len()]) {
                    *s += u32::from(b) * times;
                }
            }
            for (out, s) in out.iter_mut().zip(sum) {
                *out = mean.get(s as usize).copied().unwrap_or(u8::MAX);
            }
        });
    Arc::new(if mix >= 1.0 {
        average
    } else {
        lumit_core::pixels::blend_rgba(rgba, &average, mix as f32)
    })
}

fn wide_average(
    lp: &CompLayerPixels,
    rgba: &Arc<Vec<u8>>,
    offsets: &[f64],
    mix: f64,
) -> Arc<Vec<u8>> {
    use lumit_media::decode::PixelFormat;
    let format = lp.format;
    let bytes = format.bytes_per_px() / 4;
    let read = |v: &[u8]| match format {
        PixelFormat::Srgb8 => f32::from(v[0]),
        PixelFormat::Srgb16 => f32::from(u16::from_le_bytes([v[0], v[1]])),
        PixelFormat::LinearF32 => f32::from_le_bytes([v[0], v[1], v[2], v[3]]),
    };
    let write = |v: &mut [u8], value: f32| match format {
        PixelFormat::Srgb8 => v[0] = value.round() as u8,
        PixelFormat::Srgb16 => v.copy_from_slice(&(value.round() as u16).to_le_bytes()),
        PixelFormat::LinearF32 => v.copy_from_slice(&value.to_le_bytes()),
    };
    let mix = mix.clamp(0.0, 1.0) as f32;
    let count = offsets.len() as f32;
    let mut moments: Vec<(&[u8], f32)> = offsets
        .iter()
        .filter_map(|off| {
            match lp
                .shutter
                .iter()
                .find(|(o, _)| o.to_bits() == off.to_bits())
            {
                Some((_, None)) => None,
                Some((_, Some(m))) if same_layout(m, lp) => Some((
                    m.source
                        .host()
                        .filter(|v| v.len() == rgba.len())
                        .unwrap_or(rgba)
                        .as_slice(),
                    mix,
                )),
                _ => Some((rgba.as_slice(), mix)),
            }
        })
        .collect();
    if mix < 1.0 {
        moments.push((rgba.as_slice(), (1.0 - mix) * count));
    }
    const RUN: usize = 1024;
    let mut out = vec![0u8; rgba.len()];
    let run = |(i, dst): (usize, &mut [u8])| {
        let start = i * bytes * 4 * RUN;
        let mut sum = [[0.0f32; 4]; RUN];
        for (moment, weight) in &moments {
            let src = &moment[start..start + dst.len()];
            for (sum, px) in sum.iter_mut().zip(src.chunks_exact(bytes * 4)) {
                let alpha = read(&px[bytes * 3..]) * weight;
                for (s, v) in sum.iter_mut().zip(px.chunks_exact(bytes).take(3)) {
                    *s += read(v) * alpha;
                }
                sum[3] += alpha;
            }
        }
        for (px, sum) in dst.chunks_exact_mut(bytes * 4).zip(&sum) {
            let [colour @ .., alpha] = sum;
            if *alpha > 0.0 {
                for (v, c) in px.chunks_exact_mut(bytes).zip(colour) {
                    write(v, c / alpha);
                }
                write(&mut px[bytes * 3..], alpha / count);
            }
        }
    };
    out.par_chunks_mut(bytes * 4 * RUN)
        .enumerate()
        .for_each(run);
    Arc::new(out)
}
