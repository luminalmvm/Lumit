//! Beat detection: spectral-flux onsets and a BPM estimate
//! (docs/impl/beat-detection.md). The boring, well-trodden MIR pipeline done
//! carefully — no neural models.
//!
//! In plain terms: we slide a short window along the audio, and each step ask
//! "how much *new* energy appeared since the last step?" (the spectral flux).
//! Sudden jumps — a kick, a snare — make that number spike, and the spikes are
//! the beats. Autocorrelating the spike train recovers the tempo (BPM).

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// One detected onset: time in seconds and a 0..1 confidence (its prominence).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Onset {
    pub time: f64,
    pub confidence: f32,
}

#[derive(Debug, Clone)]
pub struct BeatAnalysis {
    /// Detected onsets in time order.
    pub onsets: Vec<Onset>,
    pub weights: Vec<f32>,
    /// Estimated tempo in beats per minute (0.0 if indeterminate).
    pub bpm: f64,
    /// Onset-envelope frame rate (frames per second), for callers that want
    /// to draw the curve.
    pub env_fps: f64,
}

/// STFT frame sizing for `rate` Hz: ~43 ms window (a power of two) and a
/// quarter-window hop (~10.7 ms → ~93.75 fps at 48 kHz).
fn window_hop(rate: u32) -> (usize, usize) {
    let target = (0.043 * f64::from(rate)).round() as usize;
    let window = target.next_power_of_two().clamp(256, 8192);
    (window, (window / 4).max(1))
}

/// Average interleaved stereo (L R L R…) down to mono.
pub fn downmix_stereo(interleaved: &[f32]) -> Vec<f32> {
    mono_of(interleaved).collect()
}

fn mono_of(interleaved: &[f32]) -> impl Iterator<Item = f32> + '_ {
    interleaved.chunks_exact(2).map(|s| 0.5 * (s[0] + s[1]))
}

/// Where the low band stops and the top band starts, in hertz: the bands the
/// Audio level driver reads.
pub const LOW_BAND_HZ: f32 = 200.0;
pub const HIGH_BAND_HZ: f32 = 4000.0;

/// A whole sound read step by step, once, for the Beat trigger driver: its
/// onset envelope and its level, for the whole band and for the low and top
/// bands, in that order.
#[derive(Debug, Clone, Default)]
pub struct BandAnalysis {
    rate: u32,
    window: usize,
    hop: usize,
    /// Positive spectral flux per step.
    flux: [Vec<f32>; 3],
    scales: [OnsetScale; 3],
    /// RMS level per step.
    pub level: [Vec<f32>; 3],
}

impl BandAnalysis {
    /// The moment step `i` stands for, in seconds from the sound's start: the
    /// middle of its window.
    #[must_use]
    pub fn step_time(&self, i: usize) -> f64 {
        (i * self.hop + self.window / 2) as f64 / f64::from(self.rate.max(1))
    }

    /// The onsets of `band` up to `until` seconds, each picked at the δ
    /// `delta` gives at its own time (see [`delta_from_sensitivity`]).
    #[must_use]
    pub fn onsets(&self, band: usize, until: f64, delta: &dyn Fn(f64) -> f32) -> Vec<Onset> {
        let Some(env) = self.flux.get(band) else {
            return Vec::new();
        };
        let env_fps = f64::from(self.rate) / self.hop as f64;
        pick_onsets_by(
            env,
            self.scales[band],
            env_fps,
            self.window,
            self.hop,
            until,
            delta,
        )
    }
}

#[must_use]
pub fn analyse_bands(mono: &[f32], rate: u32) -> BandAnalysis {
    analyse_band_samples(mono.iter().copied(), rate)
}

#[must_use]
pub fn analyse_band_samples(mono: impl IntoIterator<Item = f32>, rate: u32) -> BandAnalysis {
    let (window, hop) = window_hop(rate);
    let mut pass = SpectralPass::new(window, hop, rate);
    pass.push(mono.into_iter());
    BandAnalysis {
        rate,
        window,
        hop,
        scales: pass.flux.each_ref().map(|band| onset_scale(band)),
        flux: pass.flux,
        level: pass.level,
    }
}

/// The onset envelope: positive spectral flux per STFT frame, on a
/// log-compressed magnitude spectrum (`L = ln(1 + 100·|X|)`), Hann-windowed.
struct SpectralPass {
    window: usize,
    hop: usize,
    rate: u32,
    hann: Vec<f32>,
    norm: f32,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    log: Vec<f32>,
    waiting: Vec<f32>,
    prev_log: Vec<f32>,
    flux: [Vec<f32>; 3],
    level: [Vec<f32>; 3],
}

/// The onset envelope and the level per STFT frame, whole, low and top band.
/// The whole band's flux is summed bin by bin in the order it always was, so
/// [`analyse_mono`] finds the beats it always found. A `rate` of nought leaves
/// the two bands empty.
impl SpectralPass {
    fn new(window: usize, hop: usize, rate: u32) -> Self {
        let hann: Vec<f32> = (0..window)
            .map(|i| {
                0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (window as f32 - 1.0)).cos())
            })
            .collect();
        // Parseval: a one-sided bin's energy counts twice, bar the two ends, and
        // the Hann window's own energy is divided back out to give an RMS.
        let norm = window as f32 * hann.iter().map(|w| w * w).sum::<f32>();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(window);
        Self {
            window,
            hop,
            rate,
            hann,
            norm,
            input: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            log: Vec::new(),
            fft,
            waiting: Vec::with_capacity(window),
            prev_log: Vec::new(),
            flux: Default::default(),
            level: Default::default(),
        }
    }

    fn push(&mut self, mono: impl Iterator<Item = f32>) {
        for sample in mono {
            self.waiting.push(sample);
            if self.waiting.len() == self.window {
                self.step();
                self.waiting.drain(..self.hop);
            }
        }
    }

    fn step(&mut self) {
        let bands = if self.rate > 0 { 3 } else { 1 };
        if self.waiting.iter().all(|v| *v == 0.0) {
            self.prev_log.clear();
            self.prev_log.resize(self.spectrum.len(), 0.0);
            let level = self.level.iter_mut().filter(|_| bands == 3);
            for out in self.flux.iter_mut().take(bands).chain(level) {
                out.push(0.0);
            }
            return;
        }
        for (i, w) in self.hann.iter().enumerate() {
            self.input[i] = self.waiting[i] * w;
        }
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .is_err()
        {
            return;
        }
        let (rate, window, bins) = (self.rate, self.window, self.spectrum.len());
        let hz = |k: usize| k as f32 * rate as f32 / window as f32;
        let band = |k: usize| -> Option<usize> {
            match rate {
                0 => None,
                _ if hz(k) < LOW_BAND_HZ => Some(1),
                _ if hz(k) >= HIGH_BAND_HZ => Some(2),
                _ => None,
            }
        };
        let log = self.spectrum.iter().map(|c| (1.0 + 100.0 * c.norm()).ln());
        self.log.clear();
        self.log.extend(log);
        if rate > 0 {
            let weight = |k: usize| if k == 0 || k == bins - 1 { 1.0 } else { 2.0 };
            let mut energy = [0f32; 3];
            for (k, c) in self.spectrum.iter().enumerate() {
                let e = weight(k) * c.norm_sqr();
                energy[0] += e;
                if let Some(b) = band(k) {
                    energy[b] += e;
                }
            }
            for (out, e) in self.level.iter_mut().zip(energy) {
                out.push((e / self.norm.max(1e-12)).sqrt());
            }
        }
        // The first frame has no predecessor to difference against, and is
        // nought (else it reads as one giant false onset).
        let mut sums = [0f32; 3];
        for (k, (now, before)) in self.log.iter().zip(&self.prev_log).enumerate() {
            let d = now - before;
            if d > 0.0 {
                sums[0] += d;
                if let Some(b) = band(k) {
                    sums[b] += d;
                }
            }
        }
        std::mem::swap(&mut self.prev_log, &mut self.log);
        for (out, s) in self.flux.iter_mut().zip(sums).take(bands) {
            out.push(s);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OnsetScale {
    lambda: f32,
    peak: f32,
}

fn onset_scale(env: &[f32]) -> OnsetScale {
    if env.is_empty() {
        return OnsetScale::default();
    }
    let mut values = env.to_vec();
    let idx = (0.9 * (values.len() - 1) as f64).round() as usize;
    let (_, p90, rest) = values.select_nth_unstable_by(idx, f32::total_cmp);
    // λ is the small additive term that keeps a near-flat envelope from
    // peaking, and it needs an absolute floor as well as a relative one: over
    // digital silence every flux is exactly zero, so the local-max test passes
    // everywhere (0 ≥ 0), the adaptive mean is zero, and a purely relative
    // threshold is a threshold of nothing. Measured, the flux of real audio
    // runs in the hundreds even for a signal at a single 16-bit LSB, so a floor
    // this far below that rejects silence and nothing else.
    OnsetScale {
        lambda: (0.05 * *p90).max(1e-3),
        peak: rest.iter().copied().fold(*p90, f32::max).max(1e-9),
    }
}

/// Peak-pick onsets from the envelope with an adaptive threshold
/// (docs/impl/beat-detection.md §2). `sensitivity` is δ (default 1.5; lower =
/// more markers). Times use the frame centre and parabolic sub-frame refining.
fn pick_onsets(
    env: &[f32],
    env_fps: f64,
    window: usize,
    hop: usize,
    sensitivity: f32,
) -> Vec<Onset> {
    pick_onsets_by(
        env,
        onset_scale(env),
        env_fps,
        window,
        hop,
        f64::INFINITY,
        &|_| sensitivity,
    )
}

/// [`pick_onsets`] with δ read at each candidate's own time, stopping past
/// `until` seconds.
fn pick_onsets_by(
    env: &[f32],
    scale: OnsetScale,
    env_fps: f64,
    window: usize,
    hop: usize,
    until: f64,
    sensitivity: &dyn Fn(f64) -> f32,
) -> Vec<Onset> {
    let n = env.len();
    if n < 8 {
        return Vec::new();
    }
    let local = 3usize; // ±32 ms local-max window
    let win = ((0.46 * env_fps).round() as usize).max(1); // ±460 ms adaptive window
    let debounce = 3usize;
    // Frame centre in samples → seconds, so an onset lands on the transient,
    // not a half-window early.
    let centre = window as f64 / 2.0;

    let mut onsets = Vec::new();
    let mut last: Option<usize> = None;
    for i in local..n.saturating_sub(local) {
        if env[i] < scale.lambda || !(i - local..=i + local).all(|j| env[i] >= env[j]) {
            continue;
        }
        let lo = i.saturating_sub(win);
        let hi = (i + win + 1).min(n);
        let mean = env[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        let at = (i as f64 * hop as f64 + centre) / (env_fps * hop as f64);
        // A step past `until` can still refine back to before it.
        if at > until + 1.0 / env_fps {
            break;
        }
        let delta = sensitivity(at).max(0.1);
        if env[i] < mean * delta + scale.lambda {
            continue;
        }
        if let Some(l) = last {
            if i - l < debounce {
                continue;
            }
        }
        let (a, b, c) = (env[i - 1], env[i], env[i + 1]);
        let denom = a - 2.0 * b + c;
        let offset = if denom.abs() > 1e-9 {
            f64::from(0.5 * (a - c) / denom)
        } else {
            0.0
        };
        let time = ((i as f64 + offset) * hop as f64 + centre) / (env_fps * hop as f64);
        if time > until {
            break;
        }
        onsets.push(Onset {
            time,
            confidence: (env[i] / scale.peak).clamp(0.0, 1.0),
        });
        last = Some(i);
    }
    onsets
}

/// Estimate BPM by autocorrelating the (mean-removed, half-wave-rectified)
/// envelope with a harmonic comb, preferring the octave in 70–180 BPM
/// (docs/impl/beat-detection.md §3). Parabolic peak refining gives sub-lag
/// precision so the estimate isn't quantised to the frame rate.
fn estimate_bpm(env: &[f32], env_fps: f64) -> f64 {
    let n = env.len();
    if n < 16 || env_fps <= 0.0 {
        return 0.0;
    }
    // Each peak spread over two frames either side first. A beat is rarely a
    // whole number of frames long, so a sharp peak train lines up with itself
    // at two beats better than at one, and 120 BPM used to read as 60.
    const SPREAD: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    let env: Vec<f32> = (0..n)
        .map(|i| {
            SPREAD
                .iter()
                .enumerate()
                .map(|(k, w)| w * env[(i + k).saturating_sub(2).min(n - 1)])
                .sum()
        })
        .collect();
    let mean = env.iter().sum::<f32>() / n as f32;
    let x: Vec<f32> = env.iter().map(|v| (v - mean).max(0.0)).collect();
    let autocorr = |lag: usize| -> f32 {
        if lag == 0 || lag >= n {
            return 0.0;
        }
        (lag..n).map(|i| x[i] * x[i - lag]).sum()
    };
    let comb = |lag: usize| autocorr(lag) + 0.5 * autocorr(2 * lag) + 0.33 * autocorr(3 * lag);

    let lag_min = ((env_fps * 60.0 / 240.0).round() as usize).max(1);
    let lag_max = ((env_fps * 60.0 / 30.0).round() as usize).min(n - 1);
    if lag_min >= lag_max {
        return 0.0;
    }
    // The comb score is a sum of products of non-negative terms, so it is zero
    // only for a flat envelope — silence. Starting the search at zero rather
    // than f32::MIN leaves `best.0` unset in that case, and the check below
    // reports the tempo as indeterminate instead of naming the fastest lag.
    let mut best = (0usize, 0.0f32);
    for lag in lag_min..=lag_max {
        let bpm = env_fps * 60.0 / lag as f64;
        let pref = if (70.0..=180.0).contains(&bpm) {
            1.0
        } else {
            0.85
        };
        let s = comb(lag) * pref;
        if s > best.1 {
            best = (lag, s);
        }
    }
    if best.0 == 0 {
        return 0.0;
    }
    let l = best.0;
    let refined = if l > lag_min && l < lag_max {
        let (a, b, c) = (comb(l - 1), comb(l), comb(l + 1));
        let denom = a - 2.0 * b + c;
        l as f64
            + if denom.abs() > 1e-9 {
                f64::from(0.5 * (a - c) / denom)
            } else {
                0.0
            }
    } else {
        l as f64
    };
    env_fps * 60.0 / steady_lag(&x, refined)
}

fn steady_lag(x: &[f32], lag: f64) -> f64 {
    let n = x.len();
    let likeness = |lag: usize| -> f64 {
        let pairs = x[lag..].iter().zip(x);
        pairs.map(|(a, b)| f64::from(a * b)).sum::<f64>() / (n - lag) as f64
    };
    let (mut beat, mut beats, mut at_one) = (lag, 1.0_f64, 0.0);
    loop {
        let near = (beat * beats).round() as usize;
        if near < 3 || near + 2 >= n / 2 {
            return beat;
        }
        let v: [f64; 5] = std::array::from_fn(|k| likeness(near + k - 2));
        let k = (1..4).fold(2, |best, k| if v[k] > v[best] { k } else { best });
        if beats == 1.0 {
            at_one = v[k];
        }
        if v[k] < 0.8 * at_one || v[k] < v[k - 1] || v[k] < v[k + 1] {
            return beat;
        }
        let bend = v[k - 1] - 2.0 * v[k] + v[k + 1];
        let nudge = if bend < 0.0 {
            0.5 * (v[k - 1] - v[k + 1]) / bend
        } else {
            0.0
        };
        beat = ((near + k - 2) as f64 + nudge) / beats;
        beats *= 2.0;
    }
}

/// Grid assist (docs/impl/beat-detection.md §3): snap onset times to the tempo
/// grid implied by `bpm`. Each onset within `tolerance` seconds of a grid line
/// moves onto it; the rest stay. `phase` is where the grid's lines fall, from
/// [`grid_phase`] or typed by hand. Returns the onsets unchanged if `bpm <= 0`
/// or there is no phase.
pub fn snap_to_grid(onsets: &[f64], bpm: f64, tolerance: f64, phase: Option<f64>) -> Vec<f64> {
    let Some(phi) = phase.filter(|_| bpm > 0.0) else {
        return onsets.to_vec();
    };
    let period = 60.0 / bpm;
    onsets
        .iter()
        .map(|&t| {
            let k = ((t - phi) / period).round();
            let grid = phi + k * period;
            if (t - grid).abs() <= tolerance {
                grid
            } else {
                t
            }
        })
        .collect()
}

pub fn grid_phase(onsets: &[f64], weights: &[f32], bpm: f64) -> Option<f64> {
    const NEAR: f64 = 0.045;
    const PLACES: usize = 128;
    if bpm <= 0.0 || onsets.len() < 2 {
        return None;
    }
    let period = 60.0 / bpm;
    // The place in the beat with the most onsets near it, then their mean, so
    // hits between the beats don't pull the grid off them.
    let near = |place: f64| {
        let all = onsets.iter().zip(weights);
        all.filter_map(move |(t, w)| {
            let off = (t - place + period / 2.0).rem_euclid(period) - period / 2.0;
            (off.abs() < NEAR).then_some((off, f64::from(*w)))
        })
    };
    let (_, place) = (0..PLACES)
        .map(|k| {
            let place = k as f64 / PLACES as f64 * period;
            let score: f64 = near(place).map(|(off, w)| w * (NEAR - off.abs())).sum();
            (score, place)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    let (sum, weight) = near(place).fold((0.0, 0.0), |(s, all), (off, w)| (s + off * w, all + w));
    (weight > 0.0).then(|| (place + sum / weight).rem_euclid(period))
}

/// Map a user-facing sensitivity percentage (0–100, higher = more beats) to
/// the peak-picking δ the detector wants (higher δ = fewer beats, so the two
/// run opposite ways). docs/09-AUDIO.md §5 asks for a 0–100 slider rather than
/// fixed presets. Anchored so the familiar presets fall on round numbers:
/// **50 % → δ 1.5** (the old "Standard") and **70 % → δ 1.1** (the old "More
/// markers"). Linear in between, clamped to the useful δ band [0.5, 2.5].
#[must_use]
pub fn delta_from_sensitivity(percent: u8) -> f32 {
    // δ(p) = 2.5 − 0.02·p : p=0 → 2.5 (sparse), p=50 → 1.5, p=100 → 0.5 (dense).
    let p = f32::from(percent.min(100));
    (2.5 - 0.02 * p).clamp(0.5, 2.5)
}

/// Analyse a mono buffer at `rate` Hz for onsets and tempo. `sensitivity` is
/// the peak-picking δ (1.5 is a sensible default; see [`delta_from_sensitivity`]
/// to derive it from a 0–100 slider).
pub fn analyse_mono(mono: &[f32], rate: u32, sensitivity: f32) -> BeatAnalysis {
    let mut finder = BeatFinder::new(rate);
    finder.pass.push(mono.iter().copied());
    finder.finish(sensitivity)
}

pub struct BeatFinder {
    left: Option<f32>,
    rate: u32,
    pass: SpectralPass,
}

impl BeatFinder {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let (window, hop) = window_hop(rate);
        Self {
            rate,
            left: None,
            pass: SpectralPass::new(window, hop, rate),
        }
    }

    pub fn hear(&mut self, interleaved: &[f32]) {
        if interleaved.is_empty() {
            return;
        }
        let rest = if let Some(left) = self.left.take() {
            self.pass
                .push(std::iter::once(0.5 * (left + interleaved[0])));
            &interleaved[1..]
        } else {
            interleaved
        };
        self.left = rest.chunks_exact(2).remainder().first().copied();
        self.pass.push(mono_of(rest));
    }

    #[must_use]
    pub fn finish(self, sensitivity: f32) -> BeatAnalysis {
        let (window, hop) = (self.pass.window, self.pass.hop);
        let env_fps = f64::from(self.rate) / hop as f64;
        let ([env, ..], [_, low, _]) = (self.pass.flux, self.pass.level);
        let onsets = pick_onsets(&env, env_fps, window, hop, sensitivity);
        let step = |o: &Onset| (o.time * env_fps - 0.5 * window as f64 / hop as f64).round();
        let weight = |o: &Onset| {
            let lows = low.iter().skip(step(o) as usize).take(3);
            o.confidence * (lows.copied().fold(0.0, f32::max) + 1e-6)
        };
        BeatAnalysis {
            weights: onsets.iter().map(weight).collect(),
            onsets,
            bpm: estimate_bpm(&env, env_fps),
            env_fps,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn clicks(rate: u32, beat_times: &[f64], secs: f64) -> Vec<f32> {
        let n = (secs * f64::from(rate)) as usize;
        let mut buf = vec![0f32; n];
        let mut seed = 0x1234_5678u32;
        for s in buf.iter_mut() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *s = ((seed >> 8) as f32 / f32::from(u16::MAX) - 0.5) * 0.01;
        }
        for &t in beat_times {
            let start = (t * f64::from(rate)) as usize;
            for k in 0..(rate as usize / 100) {
                let i = start + k;
                if i >= n {
                    break;
                }
                let env = (-(k as f32) / (rate as f32 * 0.003)).exp();
                let seed2 = (i as u32).wrapping_mul(2_246_822_519);
                let noise = (seed2 >> 8) as f32 / f32::from(u16::MAX) - 0.5;
                buf[i] += env * noise * 2.0;
            }
        }
        buf
    }

    #[test]
    fn finds_120bpm_clicks_accurately() {
        let rate = 48_000;
        // 120 BPM for long enough that a beat of 23.4 envelope frames, not a
        // whole number, would read as 60 without the smoothing.
        let beats: Vec<f64> = (0..32).map(|i| 0.5 + i as f64 * 0.5).collect();
        let audio = clicks(rate, &beats, 16.5);
        let a = analyse_mono(&audio, rate, 1.5);

        // Every beat is matched within ~2 envelope frames (raw onsets carry an
        // inherent analysis latency of up to a frame or two; the grid-snap that
        // §3 layers on top removes the residual, this just proves detection).
        for &b in &beats {
            let hit = a.onsets.iter().any(|o| (o.time - b).abs() <= 0.025);
            assert!(hit, "missed beat at {b}s; onsets = {:?}", a.onsets);
        }
        assert!(
            a.onsets.len() <= beats.len() + 1,
            "too many onsets: {:?}",
            a.onsets
        );
        assert!((a.bpm - 120.0).abs() < 2.0, "bpm was {}", a.bpm);
    }

    #[test]
    fn digital_silence_yields_no_onsets_at_any_sensitivity() {
        // Regression: a silent buffer longer than one window used to fill with
        // markers. Zero flux is a local maximum everywhere and the adaptive
        // mean is zero too, so every frame cleared a purely relative threshold
        // and the debounce alone decided how many "beats" a silent clip had.
        let rate = 48_000;
        let silence = vec![0f32; rate as usize * 5];
        for percent in [0u8, 50, 70, 80, 100] {
            let a = analyse_mono(&silence, rate, delta_from_sensitivity(percent));
            assert!(
                a.onsets.is_empty(),
                "silence gave {} onsets at sensitivity {percent}",
                a.onsets.len()
            );
            assert_eq!(a.bpm, 0.0, "silence claimed {} BPM", a.bpm);
            let times: Vec<f64> = a.onsets.iter().map(|o| o.time).collect();
            assert_eq!(grid_phase(&times, &a.weights, 120.0), None);
        }
    }

    #[test]
    fn a_sound_heard_in_pieces_has_the_beats_of_the_whole() {
        let rate = 48_000;
        let beats: Vec<f64> = (0..16).map(|i| 0.5 + i as f64 * 0.5).collect();
        let stereo: Vec<f32> = clicks(rate, &beats, 8.77)
            .iter()
            .flat_map(|s| [*s, s * 0.25])
            .collect();
        let whole = analyse_mono(&downmix_stereo(&stereo), rate, 1.5);
        assert!(whole.onsets.len() >= beats.len() - 1);
        for samples in [1, 511, 2_048, 65_536] {
            let mut finder = BeatFinder::new(rate);
            for piece in stereo.chunks(samples) {
                finder.hear(piece);
            }
            let pieces = finder.finish(1.5);
            assert_eq!(pieces.onsets, whole.onsets, "{samples} at a time");
            assert_eq!(pieces.bpm, whole.bpm, "{samples} at a time");
        }
    }

    #[test]
    fn grid_snap_aligns_jittered_onsets() {
        let snap = |onsets: &[f64], bpm| {
            let phase = grid_phase(onsets, &[1.0; 5], bpm);
            snap_to_grid(onsets, bpm, 0.045, phase)
        };
        let late = grid_phase(&[0.2, 0.7, 1.2, 1.7], &[1.0; 4], 120.0).expect("a phase");
        assert!((late - 0.2).abs() < 1e-9, "{late}");
        let onsets = [0.008, 0.494, 1.006, 1.997, 2.489];
        let snapped = snap(&onsets, 120.0);
        for w in snapped.windows(2) {
            let gap = w[1] - w[0];
            let beats = (gap / 0.5).round();
            assert!(
                (gap - beats * 0.5).abs() < 1e-6,
                "gap {gap} not on the grid: {snapped:?}"
            );
        }
        for (o, s) in onsets.iter().zip(&snapped) {
            assert!((o - s).abs() <= 0.045 + 1e-9);
        }
        let out = snap(&[0.0, 0.5, 0.73], 120.0);
        assert!((out[2] - 0.73).abs() < 1e-9);
        assert_eq!(snap(&[1.0], 120.0), vec![1.0]);
        assert_eq!(snap(&[1.0, 2.0], 0.0), vec![1.0, 2.0]);
    }

    fn off_the_beat(a: &BeatAnalysis, bpm: f64, first: f64) -> f64 {
        let times: Vec<f64> = a.onsets.iter().map(|o| o.time).collect();
        let phase = grid_phase(&times, &a.weights, bpm).unwrap();
        let period = 60.0 / bpm;
        (phase - first + period / 2.0).rem_euclid(period) - period / 2.0
    }

    #[test]
    fn a_steady_song_reads_to_a_tenth_of_a_beat_a_minute() {
        for bpm in [97.3, 111.11, 128.0, 150.0, 174.0] {
            let beats: Vec<f64> = (0..75).map(|i| 0.4 + f64::from(i) * 60.0 / bpm).collect();
            let a = analyse_mono(&clicks(48_000, &beats, 30.0), 48_000, 1.5);
            assert!((a.bpm - bpm).abs() < 0.1, "{bpm} read as {}", a.bpm);
            let off = off_the_beat(&a, a.bpm, 0.4);
            assert!(off.abs() < 0.025, "{bpm}: the grid is {off} s off the beat");
        }
    }

    #[test]
    fn a_song_that_speeds_up_reads_as_its_average() {
        let mut beats = vec![0.4];
        while let Some(last) = beats.last().copied().filter(|t| *t < 59.0) {
            beats.push(last + 60.0 / (120.0 + last * 0.3));
        }
        let a = analyse_mono(&clicks(48_000, &beats, 60.0), 48_000, 1.5);
        let average = 60.0 * (beats.len() - 1) as f64 / (beats[beats.len() - 1] - beats[0]);
        assert!((a.bpm - average).abs() < 1.0, "{average} read as {}", a.bpm);
    }

    #[test]
    fn hits_between_the_beats_leave_the_grid_on_them() {
        let rate = 48_000;
        let hits: Vec<f64> = (0..120).map(|i| 0.4 + f64::from(i) * 0.2).collect();
        let mut song = clicks(rate, &hits, 25.0);
        for beat in 0..60 {
            let start = ((0.4 + f64::from(beat) * 0.4) * f64::from(rate)) as usize;
            for (i, s) in song[start..].iter_mut().take(rate as usize / 6).enumerate() {
                let t = i as f32 / rate as f32;
                *s += 0.6 * (-t * 18.0).exp() * (std::f32::consts::TAU * 60.0 * t).sin();
            }
        }
        let a = analyse_mono(&song, rate, 1.5);
        let off = off_the_beat(&a, 150.0, 0.4);
        assert!(off.abs() < 0.03, "the grid is {off} s off the beat");
    }
}
