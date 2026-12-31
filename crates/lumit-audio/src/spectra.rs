//! The timeline spectrogram: what a stretch of sound *contains*, by frequency,
//! summarised once and answerable at any zoom (docs/09 §4).
//!
//! In plain terms: a waveform says how loud each moment is; a spectrogram says
//! what is in it — kicks along the bottom, hats along the top, a voice in the
//! middle. This module runs the same short-window FFT the beat detector runs
//! (docs/impl/beat-detection.md's STFT sizing), folds each frame's spectrum
//! into a few dozen log-spaced bands, and keeps the result as a small grid of
//! bytes: one column per analysis hop, one row per band, brightness in dB.
//!
//! Like the waveform's peak pyramid ([`crate::peaks`]), the grid is kept at
//! **three levels of detail** — the analysis hop, then two tiers folded eight
//! times coarser each — so a lane fitted to a whole song and a lane zoomed to
//! one bar both answer with a handful of merges per pixel column. Folding
//! takes the **maximum**, not the mean: a transient is the thing worth seeing,
//! and averaging it away zoomed out would hide exactly what the lane is for.

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// Frequency bands per column. Enough to tell a kick from a snare from a hat
/// in a lane a few tens of pixels tall; a lane never has more rows of pixels
/// than this has bands at the heights the Timeline draws.
pub const BINS: usize = 40;

/// The top of the picture, in Hz — the board's own caption ("0–12 kHz").
/// Musical energy above it is hats and air, already summarised by the top
/// band's fold.
pub const MAX_HZ: f32 = 12_000.0;

/// The bottom of the log spacing, in Hz. Bands below it would each cover less
/// than one FFT bin at the analysis window and read as stretched noise.
const MIN_HZ: f32 = 40.0;

/// The dB floor: a byte of 0. Full scale is a byte of 255; the 60 dB span is
/// what a picture can show before the quiet end is one shade of black anyway.
const FLOOR_DB: f32 = -60.0;

const TIER_RATIO: usize = 8;

const TIERS: usize = 3;

/// One level of detail: `cols` columns of [`BINS`] bytes, column-major.
struct Tier {
    seconds_per_col: f64,
    cols: usize,
    values: Vec<u8>,
}

pub struct Spectrogram {
    tiers: Vec<Tier>,
    duration_seconds: f64,
}

/// STFT sizing for `rate` Hz — the beat detector's own (~43 ms window, a
/// quarter-window hop), so the two analyses describe the same moments.
fn window_hop(rate: u32) -> (usize, usize) {
    let target = (0.043 * f64::from(rate)).round() as usize;
    let window = target.next_power_of_two().clamp(256, 8192);
    (window, (window / 4).max(1))
}

pub struct SpectrogramBuilder {
    rate: u32,
    hop: usize,
    hann: Vec<f32>,
    band_of: Vec<usize>,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    waiting: Vec<f32>,
    frames: usize,
    finest: Vec<u8>,
}

impl SpectrogramBuilder {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let (window, hop) = window_hop(rate.max(1));
        let hann: Vec<f32> = (0..window)
            .map(|i| {
                0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (window as f32 - 1.0)).cos())
            })
            .collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(window);
        let input = fft.make_input_vec();
        let spectrum = fft.make_output_vec();

        // Which band each FFT bin folds into, worked out once: log-spaced
        // between MIN_HZ and MAX_HZ, everything below the bottom into band 0,
        // everything above the top dropped.
        let hz_per_bin = rate as f32 / window as f32;
        let ratio = (MAX_HZ / MIN_HZ).ln() / BINS as f32;
        let band_of = (0..spectrum.len())
            .map(|bin| bin as f32 * hz_per_bin)
            .take_while(|hz| *hz <= MAX_HZ)
            .map(|hz| {
                if hz <= MIN_HZ {
                    0
                } else {
                    (((hz / MIN_HZ).ln() / ratio) as usize).min(BINS - 1)
                }
            })
            .collect();
        Self {
            rate,
            hop,
            hann,
            band_of,
            fft,
            input,
            spectrum,
            waiting: Vec::new(),
            frames: 0,
            finest: Vec::new(),
        }
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        let mono = crate::beat::downmix_stereo(interleaved);
        self.frames += mono.len();
        self.waiting.extend(mono);
        let window = self.hann.len();
        // A full-scale sine under a Hann window lands about window/4 in its
        // bin; dividing by that reads full scale as 0 dB whatever the rate.
        let scale = 4.0 / window as f32;
        let mut start = 0;
        while let Some(span) = self.waiting.get(start..start + window) {
            for ((into, sample), w) in self.input.iter_mut().zip(span).zip(&self.hann) {
                *into = sample * w;
            }
            let mut bands = [0f32; BINS];
            if self
                .fft
                .process(&mut self.input, &mut self.spectrum)
                .is_ok()
            {
                for (c, &b) in self.spectrum.iter().zip(&self.band_of) {
                    let mag = c.norm() * scale;
                    if mag > bands[b] {
                        bands[b] = mag;
                    }
                }
            }
            self.finest.extend(bands.map(|mag| {
                let db = if mag > 0.0 {
                    20.0 * mag.log10()
                } else {
                    FLOOR_DB
                };
                let unit = ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0);
                (unit * 255.0).round() as u8
            }));
            start += self.hop;
        }
        self.waiting.drain(..start);
    }

    #[must_use]
    pub fn finish(self) -> Spectrogram {
        let duration_seconds = self.frames as f64 / f64::from(self.rate.max(1));
        let mut finest = self.finest;
        if finest.is_empty() {
            return Spectrogram {
                tiers: Vec::new(),
                duration_seconds,
            };
        }
        finest.shrink_to_fit();
        let mut tiers = vec![Tier {
            seconds_per_col: self.hop as f64 / f64::from(self.rate),
            cols: finest.len() / BINS,
            values: finest,
        }];
        for _ in 1..TIERS {
            let below = &tiers[tiers.len() - 1];
            let cols = below.cols.div_ceil(TIER_RATIO);
            let mut values = vec![0u8; cols * BINS];
            for (c, col) in values.chunks_exact_mut(BINS).enumerate() {
                for src in c * TIER_RATIO..((c + 1) * TIER_RATIO).min(below.cols) {
                    let from = &below.values[src * BINS..(src + 1) * BINS];
                    for (b, v) in col.iter_mut().enumerate() {
                        *v = (*v).max(from[b]);
                    }
                }
            }
            tiers.push(Tier {
                seconds_per_col: below.seconds_per_col * TIER_RATIO as f64,
                cols,
                values,
            });
        }
        Spectrogram {
            tiers,
            duration_seconds,
        }
    }
}

impl Spectrogram {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tiers.is_empty()
    }

    #[must_use]
    pub fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        self.tiers.iter().map(|t| t.values.len()).sum()
    }

    /// The window `[start_s, end_s)` in `cols` columns of [`BINS`] bytes,
    /// column-major — the lane's ask, one column per pixel.
    ///
    /// Columns outside the audio come back silent rather than missing, so a
    /// caller's column index and a byte offset always agree.
    #[must_use]
    pub fn range(&self, start_s: f64, end_s: f64, cols: usize) -> Vec<u8> {
        let mut out = vec![0u8; cols * BINS];
        if self.tiers.is_empty() || end_s <= start_s || !(end_s - start_s).is_finite() || cols == 0
        {
            return out;
        }
        let step = (end_s - start_s) / cols as f64;
        for (c, col) in out.chunks_exact_mut(BINS).enumerate() {
            let a = start_s + step * c as f64;
            self.window_into(a, a + step, col);
        }
        out
    }

    /// The loudest each band gets across `[a, b)`, written into `out` — the
    /// per-column query a retimed caller maps through its own clock.
    pub fn window_into(&self, a: f64, b: f64, out: &mut [u8]) {
        out.fill(0);
        if self.tiers.is_empty() || b <= a || !(b - a).is_finite() {
            return;
        }
        // The coarsest tier whose columns are still finer than the ask, so a
        // column costs at most TIER_RATIO merges; a window finer than the
        // finest tier reads the one column it lands in.
        let tier = self
            .tiers
            .iter()
            .rev()
            .find(|t| t.seconds_per_col <= (b - a))
            .unwrap_or(&self.tiers[0]);
        let first = (a / tier.seconds_per_col).floor().max(0.0) as usize;
        let last = ((b / tier.seconds_per_col).ceil() as usize).min(tier.cols);
        for src in first..last.max(first + 1).min(tier.cols) {
            let from = &tier.values[src * BINS..(src + 1) * BINS];
            for (i, v) in out.iter_mut().enumerate().take(BINS) {
                *v = (*v).max(from[i]);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sine(hz: f32, seconds: f32, rate: u32) -> Vec<f32> {
        let n = (seconds * rate as f32) as usize;
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let s = (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin();
            out.push(s);
            out.push(s);
        }
        out
    }

    fn built(interleaved: &[f32], rate: u32, frames: usize) -> Spectrogram {
        let mut builder = SpectrogramBuilder::new(rate);
        for chunk in interleaved.chunks(frames * 2) {
            builder.push(chunk);
        }
        builder.finish()
    }

    fn built_from_the_whole(interleaved: &[f32], rate: u32) -> Vec<(f64, usize, Vec<u8>)> {
        let mono = crate::beat::downmix_stereo(interleaved);
        let (window, hop) = window_hop(rate);
        if mono.len() < window {
            return Vec::new();
        }
        let hann: Vec<f32> = (0..window)
            .map(|i| {
                0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (window as f32 - 1.0)).cos())
            })
            .collect();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(window);
        let mut input = fft.make_input_vec();
        let mut spectrum = fft.make_output_vec();
        let hz_per_bin = rate as f32 / window as f32;
        let cols = (mono.len() - window) / hop + 1;
        let mut finest = vec![0u8; cols * BINS];
        for (f, col) in finest.chunks_exact_mut(BINS).enumerate() {
            for (i, w) in hann.iter().enumerate() {
                input[i] = mono[f * hop + i] * w;
            }
            fft.process(&mut input, &mut spectrum).unwrap();
            let mut bands = [0f32; BINS];
            for (bin, c) in spectrum.iter().enumerate() {
                let hz = bin as f32 * hz_per_bin;
                if hz <= MAX_HZ {
                    let mag = c.norm() * (4.0 / window as f32);
                    bands[band(hz)] = bands[band(hz)].max(mag);
                }
            }
            for (into, mag) in col.iter_mut().zip(bands) {
                let db = if mag > 0.0 {
                    20.0 * mag.log10()
                } else {
                    FLOOR_DB
                };
                *into = (((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        let mut tiers = vec![(hop as f64 / f64::from(rate), cols, finest)];
        for _ in 1..TIERS {
            let (seconds, below, values) = tiers.last().unwrap();
            let folded: Vec<u8> = values
                .chunks(TIER_RATIO * BINS)
                .flat_map(|cols| {
                    (0..BINS)
                        .map(move |b| cols.iter().skip(b).step_by(BINS).copied().max().unwrap())
                })
                .collect();
            let tier = (
                seconds * TIER_RATIO as f64,
                below.div_ceil(TIER_RATIO),
                folded,
            );
            tiers.push(tier);
        }
        tiers
    }

    #[test]
    fn a_sound_read_in_pieces_makes_the_same_picture_as_the_whole() {
        let mut state = 1u32;
        let sound: Vec<f32> = (0..2 * 50_003)
            .map(|i| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let loud = (i as f32 / 9_000.0).sin();
                loud * loud * (state as f32 / u32::MAX as f32 - 0.5)
            })
            .collect();
        for rate in [44_100, 48_000] {
            let whole = built_from_the_whole(&sound, rate);
            for frames in [777, 2_048, 1 << 14, 1 << 16] {
                let grid = built(&sound, rate, frames);
                let tiers: Vec<_> = grid
                    .tiers
                    .iter()
                    .map(|t| (t.seconds_per_col, t.cols, t.values.clone()))
                    .collect();
                assert!(tiers == whole, "{rate} Hz in pieces of {frames}");
                assert_eq!(grid.duration_seconds(), 50_003.0 / f64::from(rate));
            }
        }
        let (window, _) = window_hop(48_000);
        assert!(built(&sound[..window * 2 - 2], 48_000, 100).is_empty());
        assert_eq!(built(&sound[..window * 2], 48_000, 100).tiers[0].cols, 1);
    }

    #[test]
    fn a_long_sound_is_let_go_of_as_it_is_read() {
        let mut builder = SpectrogramBuilder::new(48_000);
        let (window, _) = window_hop(48_000);
        for _ in 0..200 {
            builder.push(&[0.25; 2_000]);
            assert!(builder.waiting.len() < window);
        }
        assert!(builder.waiting.capacity() < 4 * window);
    }

    fn band(hz: f32) -> usize {
        let ratio = (MAX_HZ / MIN_HZ).ln() / BINS as f32;
        if hz <= MIN_HZ {
            0
        } else {
            (((hz / MIN_HZ).ln() / ratio) as usize).min(BINS - 1)
        }
    }

    #[test]
    fn a_tone_lights_its_own_band_and_not_the_others() {
        let grid = built(&sine(1_000.0, 1.0, 48_000), 48_000, 1 << 16);
        assert!(!grid.is_empty());
        let cols = grid.range(0.25, 0.75, 8);
        assert_eq!(cols.len(), 8 * BINS);
        let lit = band(1_000.0);
        for c in 0..8 {
            let col = &cols[c * BINS..(c + 1) * BINS];
            assert!(col[lit] > 200, "the tone's band is bright: {}", col[lit]);
            assert!(col[band(100.0)] < 60, "a distant band stays dark");
        }
    }
}
