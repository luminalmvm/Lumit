//! What Audio spectrum reads of the sound: a level per band, or the wave itself.
//!
//! Done here rather than in the host so the picture and the points stream can't
//! read the sound differently, and so it can be tested against a made-up tone.
//! Deterministic per (sound, time, rows): the same samples through the same sums.

use std::sync::Arc;

use crate::expression::ExpressionContext;
use crate::fx::drivers::audio_level::{SOURCE_CLIP, SOURCE_LAYER};
use crate::fx::fft::{fft_inplace, Cx};
use crate::fx::registry::AudioTap;
use crate::model::{EffectInstance, EffectValue};

use super::{
    AudioSpectrum, BANDS_MAX, CHANNEL_LEFT, CHANNEL_RIGHT, SHAPE_WAVEFORM, SPAN_BETWEEN, SPAN_WHOLE,
};

/// The samples one measurement takes. At the tap's 48 kHz that is 85 ms, which
/// tells 12 Hz apart at the low end and still follows a drum.
const WINDOW: usize = 4096;

/// How far below full scale a band still shows, in dB. Quieter draws nothing.
const FLOOR_DB: f32 = -60.0;

const PEAK_FALL: f64 = 1.5;
const MOST_LOOKS: f64 = 60.0;

#[must_use]
pub fn silence(s: &AudioSpectrum) -> Vec<f32> {
    vec![0.0; s.bands.max(1) as usize * if s.peaks { 2 } else { 1 }]
}

/// This frame's reading of the instance's sound: `bands` numbers, nought to one
/// for a spectrum and minus one to one for a Waveform. All silence without a tap
/// or a sound, which is the same no-op a dangling reference gives everywhere.
///
/// `lt` is layer time, for the rows; the tap centres its window on the host's
/// own clock. The rows are read off the instance, so a driver wired into Bands
/// or a frequency moves the drawing but not the measurement.
#[must_use]
pub fn reading(
    inst: &EffectInstance,
    lt: f64,
    fps: f64,
    context: &Arc<ExpressionContext>,
    tap: Option<&dyn AudioTap>,
) -> Vec<f32> {
    let row = |id: &str, or: f64| {
        inst.float_at_with_context(id, lt, context.clone())
            .unwrap_or(or)
    };
    let bands = (row("bands", 64.0).round() as i64).clamp(2, i64::from(BANDS_MAX)) as usize;
    let wave = matches!(
        inst.param("shape"),
        Some(EffectValue::Choice(SHAPE_WAVEFORM))
    );
    let peaks = inst.bool_of("peaks").unwrap_or(false);
    let quiet = vec![0.0; if peaks { bands * 2 } else { bands }];
    let Some(tap) = tap else {
        return quiet;
    };
    let frames = row("smoothing", 2.0).round().clamp(0.0, 120.0) as usize;
    let step = 1.0 / tap.fps().unwrap_or(fps).max(1.0);
    let fall = row("fall", 0.0).clamp(0.0, 5.0);
    let hold = row("peak_hold", 0.4).clamp(0.0, 5.0);
    let kept = if peaks { hold + PEAK_FALL } else { 0.0 };
    let back = fall.max(kept);
    let half = if wave {
        step * (1 + frames) as f64 / 2.0
    } else {
        (step * frames as f64).max(back) + WINDOW as f64 / 48_000.0
    };
    let channel = match inst.param("channel") {
        Some(EffectValue::Choice(CHANNEL_LEFT)) => Channel::Left,
        Some(EffectValue::Choice(CHANNEL_RIGHT)) => Channel::Right,
        _ => Channel::Both,
    };
    let (layer, clip) = filters(inst);
    if wave {
        let reach = match inst.param("span") {
            Some(EffectValue::Choice(SPAN_WHOLE)) => Reach::Whole,
            Some(EffectValue::Choice(SPAN_BETWEEN)) => {
                Reach::Between(row("span_from", 0.0), row("span_to", 10.0))
            }
            _ => Reach::Around(half),
        };
        let mut found = Vec::with_capacity(bands);
        let heard = layer.is_some_and(|layer| {
            tap.peaks(
                Stretch {
                    layer,
                    clip,
                    reach,
                    channel,
                },
                bands,
                &mut found,
            )
        });
        return if heard && found.len() == bands {
            if peaks {
                found.resize(bands * 2, 0.0);
            }
            found
        } else {
            quiet
        };
    }
    let mut samples = Vec::new();
    let Some(rate) = layer.and_then(|layer| {
        let reach = Reach::Around(half);
        tap.stretch(
            Stretch {
                layer,
                clip,
                reach,
                channel,
            },
            &mut samples,
        )
    }) else {
        return quiet;
    };
    if samples.is_empty() || rate <= 0.0 {
        return quiet;
    }
    let low = row("start_frequency", 40.0).max(1.0);
    let high = row("end_frequency", 16000.0).max(low + 1.0);
    let edges = band_edges(bands, low, high);
    let mid = samples.len() / 2;
    let floor = row("floor", f64::from(FLOOR_DB)) as f32;
    let ceiling = (row("ceiling", 0.0) as f32).max(floor + 1.0);
    let measure = |centre: usize| {
        let bins = magnitudes(&samples, centre);
        let edges = edges.windows(2);
        edges.map(move |e| band_level(&bins, e[0], e[1], rate, (floor, ceiling)))
    };
    let apart = (step * rate).round() as usize;
    let mut sum = vec![0.0f32; bands];
    let mut count = 0.0f32;
    for k in 0..=frames {
        let Some(centre) = mid.checked_sub(k * apart) else {
            break;
        };
        for (level, now) in sum.iter_mut().zip(measure(centre)) {
            *level += now;
        }
        count += 1.0;
    }
    if count > 0.0 {
        for level in &mut sum {
            *level /= count;
        }
    }
    if back <= 0.0 {
        return sum;
    }
    let mut tops = if peaks { sum.clone() } else { Vec::new() };
    let look = step.max(back / MOST_LOOKS);
    let now = context.comp_time;
    let mut at = (now / look - 1e-6).floor() * look;
    while now - at <= back {
        let age = now - at;
        at -= look;
        let Some(centre) = mid.checked_sub((age * rate).round() as usize) else {
            break;
        };
        for (band, then) in measure(centre).enumerate() {
            if fall > 0.0 {
                sum[band] = sum[band].max(then - (age / fall) as f32);
            }
            if let Some(top) = tops.get_mut(band) {
                *top = top.max(then - ((age - hold).max(0.0) / PEAK_FALL) as f32);
            }
        }
    }
    for (top, level) in tops.iter_mut().zip(&sum) {
        *top = top.max(*level);
    }
    sum.extend(tops);
    sum
}

fn filters(inst: &EffectInstance) -> (Option<Option<uuid::Uuid>>, Option<uuid::Uuid>) {
    let layer = inst.layer_ref("audio");
    match inst.param("source") {
        Some(EffectValue::Choice(SOURCE_LAYER)) => (layer.map(Some), None),
        Some(EffectValue::Choice(SOURCE_CLIP)) => match (layer, inst.clip_ref("clip")) {
            (Some(l), Some(c)) => (Some(Some(l)), Some(c)),
            _ => (None, None),
        },
        _ => (Some(None), None),
    }
}

/// `bands + 1` edges spaced evenly in pitch from `low` to `high` hertz, which is
/// how the ear spaces them: an octave at the bottom gets as many bars as an
/// octave at the top.
fn band_edges(bands: usize, low: f64, high: f64) -> Vec<f64> {
    let ratio = high / low;
    (0..=bands)
        .map(|i| low * ratio.powf(i as f64 / bands as f64))
        .collect()
}

/// One Hann-windowed measurement centred on `centre`: each bin's magnitude, with
/// a full-scale sine reading 1. Samples off either end read as silence.
fn magnitudes(samples: &[f32], centre: usize) -> Vec<f32> {
    let start = centre as i64 - (WINDOW / 2) as i64;
    let mut data = Vec::with_capacity(WINDOW);
    let mut gain = 0.0f64;
    for i in 0..WINDOW {
        let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (WINDOW - 1) as f64).cos();
        gain += hann;
        let at = start + i as i64;
        let sample = usize::try_from(at)
            .ok()
            .and_then(|at| samples.get(at))
            .copied()
            .unwrap_or(0.0);
        data.push(Cx::new(f64::from(sample) * hann, 0.0));
    }
    fft_inplace(&mut data, false);
    // The transform is unitary, so a bin comes back √N down on the plain sum.
    let scale = 2.0 * (WINDOW as f64).sqrt() / gain.max(1e-9);
    data[..WINDOW / 2]
        .iter()
        .map(|c| (c.norm_sq().sqrt() * scale) as f32)
        .collect()
}

/// The loudest bin between two pitches, as nought to one in dB. A band too narrow
/// to hold a bin, as the low ones are, reads the bin it falls in.
fn band_level(bins: &[f32], low: f64, high: f64, rate: f64, (floor, ceiling): (f32, f32)) -> f32 {
    let per_bin = rate / WINDOW as f64;
    let last = bins.len().saturating_sub(1);
    let from = ((low / per_bin).floor() as usize).min(last);
    let to = ((high / per_bin).ceil() as usize).clamp(from + 1, bins.len().max(from + 1));
    let peak = bins[from..to.min(bins.len())]
        .iter()
        .copied()
        .fold(0.0f32, f32::max);
    if peak <= 0.0 {
        return 0.0;
    }
    ((20.0 * peak.log10() - floor) / (ceiling - floor)).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reach {
    Around(f64),
    Whole,
    Between(f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    Both,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    pub layer: Option<uuid::Uuid>,
    pub clip: Option<uuid::Uuid>,
    pub reach: Reach,
    pub channel: Channel,
}

/// The wave cut into `count` blocks, each giving the sample furthest from nought
/// with its sign, so a short sound still fills the line and a peak isn't averaged
/// away.
pub struct Blocks {
    n: usize,
    held: Vec<f32>,
    next: usize,
}

impl Blocks {
    #[must_use]
    pub fn new(n: usize, count: usize) -> Self {
        Self {
            n,
            held: vec![0.0; count],
            next: 0,
        }
    }

    fn range(&self, i: usize) -> (usize, usize) {
        let count = self.held.len();
        let a = i * self.n / count;
        (a, ((i + 1) * self.n / count).max(a + 1).min(self.n))
    }

    pub fn feed(&mut self, at: usize, chunk: &[f32]) {
        let end = at + chunk.len();
        for i in self.next..self.held.len() {
            let (a, b) = self.range(i);
            if a >= end {
                break;
            }
            let (from, to) = (a.max(at) - at, b.min(end).saturating_sub(at));
            if let Some(part) = chunk.get(from..to.max(from)) {
                let held = &mut self.held[i];
                for &s in part {
                    if s.abs() > held.abs() {
                        *held = s;
                    }
                }
            }
            if b <= end {
                self.next = i + 1;
            }
        }
    }

    pub fn fill(samples: &[f32], count: usize, out: &mut Vec<f32>) -> bool {
        if samples.is_empty() {
            return false;
        }
        let mut blocks = Self::new(samples.len(), count);
        blocks.feed(0, samples);
        out.extend(blocks.peaks());
        true
    }

    #[must_use]
    pub fn peaks(&self) -> Vec<f32> {
        self.held.iter().map(|s| s.clamp(-1.0, 1.0)).collect()
    }
}
