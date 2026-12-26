use super::mel::{slaney, HOP, RATE};
use crate::error::MlError;
use realfft::RealFftPlanner;

pub(super) const MAX_SAMPLES: usize = 35 * RATE;

fn htk() -> Vec<f32> {
    let freq = |i: usize| 700. * ((1. + 8000. / 700f64).powf(i as f64 / 65.) - 1.);
    let mut weights = vec![0.; 64 * 161];
    for (i, row) in weights.chunks_mut(161).enumerate() {
        let (a, b, c) = (freq(i), freq(i + 1), freq(i + 2));
        for (k, v) in row.iter_mut().enumerate() {
            let f = k as f64 * 50.;
            *v = ((f - a) / (b - a)).min((c - f) / (c - b)).max(0.) as f32;
        }
    }
    weights
}

pub(super) enum Frontend {
    Cohere,
    VoiceActivity,
    GigaSpeech,
}

pub(super) fn extract(x: &[f32], mode: Frontend) -> Result<(usize, Vec<f32>), MlError> {
    let cohere = matches!(mode, Frontend::Cohere);
    let hop = if matches!(mode, Frontend::GigaSpeech) {
        128
    } else {
        HOP
    };
    let minimum = if cohere { 480 } else { 320 };
    if x.len() < minimum || x.len() > MAX_SAMPLES {
        return Err(MlError::ShapeMismatch);
    }
    let (n, w, bands, frames, weights) = if cohere {
        (512, 400, 128, x.len() / HOP, slaney(128, 512))
    } else {
        (320, 320, 64, 1 + (x.len() - 320) / hop, htk())
    };
    let bins = n / 2 + 1;
    let filters: Vec<_> = weights
        .chunks_exact(bins)
        .map(|row| {
            row.iter()
                .enumerate()
                .filter(|(_, v)| **v > 0.)
                .map(|(i, v)| (i, *v))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut plan = RealFftPlanner::<f32>::new();
    let fft = plan.plan_fft_forward(n);
    let mut buf = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let hann: Vec<_> = (0..w)
        .map(|i| {
            0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (w - usize::from(cohere)) as f32).cos()
        })
        .collect();
    let mut data = vec![0f32; frames * bands];
    for t in 0..frames {
        buf.fill(0.);
        for (i, &win) in hann.iter().enumerate() {
            let pos = t * hop + i;
            let sample = if cohere {
                if let Some(k) = pos.checked_sub(w / 2).filter(|k| *k < x.len()) {
                    x[k] - if k > 0 { 0.97 * x[k - 1] } else { 0. }
                } else {
                    0.
                }
            } else {
                x[pos]
            };
            buf[(n - w) / 2 + i] = sample * win;
        }
        fft.process_with_scratch(&mut buf, &mut spectrum, &mut scratch)
            .map_err(|_| MlError::ShapeMismatch)?;
        for (b, filter) in filters.iter().enumerate() {
            let power = filter
                .iter()
                .map(|&(i, v)| spectrum[i].norm_sqr() * v)
                .sum::<f32>();
            if cohere {
                data[t * bands + b] = (power + 2f32.powi(-24)).ln();
            } else {
                data[b * frames + t] = power.clamp(1e-9, 1e9).ln();
            }
        }
    }
    if cohere {
        for b in 0..bands {
            let col = || data[b..].iter().step_by(bands);
            let mean = col().sum::<f32>() / frames as f32;
            let variance = col().map(|v| (v - mean).powi(2)).sum::<f32>() / (frames - 1) as f32;
            let gain = 1. / (variance.sqrt() + 1e-5);
            for v in data[b..].iter_mut().step_by(bands) {
                *v = (*v - mean) * gain
            }
        }
    }
    Ok((frames, data))
}
