use std::f64::consts::PI;

const TAPS: usize = 32;
const CUTOFF: f64 = 0.97;
const KAISER_BETA: f64 = 9.0;

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..32 {
        term *= (x / 2.0 / f64::from(k)).powi(2);
        sum += term;
    }
    sum
}

fn kernel(x: f64, cutoff: f64, half: f64) -> f64 {
    let edge = 1.0 - (x / half).powi(2);
    if edge <= 0.0 {
        return 0.0;
    }
    let turn = PI * cutoff * x;
    let sinc = if turn == 0.0 { 1.0 } else { turn.sin() / turn };
    sinc * bessel_i0(KAISER_BETA * edge.sqrt())
}

pub(crate) struct Resampler {
    from: u32,
    to: u32,
    up: usize,
    down: u64,
    half: usize,
    taps: Vec<f32>,
}

impl Resampler {
    pub(crate) fn new(from: u32, to: u32) -> Option<Self> {
        if from == 0 || to == 0 {
            return None;
        }
        let shared = gcd(from, to);
        let (up, down) = ((to / shared) as usize, u64::from(from / shared));
        let scale = (f64::from(to) / f64::from(from)).min(1.0);
        let half = (TAPS as f64 / 2.0 / scale).ceil() as usize;
        let width = half * 2;

        let mut taps = vec![0.0f32; up * width];
        for (phase, row) in taps.chunks_exact_mut(width).enumerate() {
            let late = phase as f64 / up as f64;
            let at = |j: usize| (j + 1) as f64 - half as f64 - late;
            let weigh = |j: usize| kernel(at(j), CUTOFF * scale, half as f64);
            let sum: f64 = (0..width).map(weigh).sum();
            for (j, tap) in row.iter_mut().enumerate() {
                *tap = (weigh(j) / sum) as f32;
            }
        }
        Some(Self {
            from,
            to,
            up,
            down,
            half,
            taps,
        })
    }

    pub(crate) fn made_of(&self, frames: u64) -> u64 {
        frames * u64::from(self.to) / u64::from(self.from)
    }

    fn reach(&self, i: u64) -> (u64, u64) {
        let end = i * self.down / self.up as u64 + self.half as u64 + 1;
        (end.saturating_sub(self.half as u64 * 2), end)
    }

    pub(crate) fn part(
        &self,
        frames: u64,
        start: u64,
        count: u64,
        read: impl FnOnce(u64, u64) -> Vec<f32>,
    ) -> Vec<f32> {
        let count = count.min(self.made_of(frames).saturating_sub(start));
        if count == 0 {
            return Vec::new();
        }
        let held_from = self.reach(start).0.min(frames);
        let held = read(held_from, self.reach(start + count - 1).1.min(frames));
        let width = self.half * 2;
        let mut out = Vec::with_capacity(count as usize * 2);
        for i in start..start + count {
            let (first, end) = self.reach(i);
            let row = (i * self.down % self.up as u64) as usize * width;
            let row = self.taps.get(row..row + width).unwrap_or_default();
            let row = row
                .get(width - (end - first) as usize..)
                .unwrap_or_default();
            let within = |frame: u64| (frame - held_from) as usize * 2;
            let read = held.get(within(first)..within(end.min(frames)));
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for (pair, tap) in read.unwrap_or_default().chunks_exact(2).zip(row) {
                left += pair[0] * tap;
                right += pair[1] * tap;
            }
            out.extend([left, right]);
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn stereo(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
        let frames = samples.len() as u64 / 2;
        let resampler = Resampler::new(from, to).unwrap();
        resampler.part(frames, 0, u64::MAX, |first, end| {
            samples[first as usize * 2..end as usize * 2].to_vec()
        })
    }

    #[test]
    fn a_stretch_is_the_same_as_that_part_of_the_whole() {
        let sound: Vec<f32> = (0..20_000)
            .map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0)
            .collect();
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000)] {
            let resampler = Resampler::new(from, to).unwrap();
            let whole = stereo(&sound, from, to);
            let frames = resampler.made_of(10_000);
            assert_eq!(whole.len() as u64, frames * 2);
            let mut parts = Vec::new();
            for start in (0..frames).step_by(997) {
                parts.extend(resampler.part(10_000, start, 997, |first, end| {
                    sound[first as usize * 2..end as usize * 2].to_vec()
                }));
            }
            assert_eq!(parts, whole);
            assert!(resampler
                .part(10_000, frames, 10, |_, _| unreachable!())
                .is_empty());
        }
    }

    #[test]
    fn high_notes_keep_their_level_and_add_no_others() {
        for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (96_000, 48_000)] {
            let tone = |rate: u32, frames: u32| -> Vec<f32> {
                let note = |i: u32, hz: f64| {
                    (2.0 * PI * hz * f64::from(i) / f64::from(rate)).sin() as f32 * 0.5
                };
                (0..frames)
                    .flat_map(|i| [note(i, 15_000.0), note(i, 440.0)])
                    .collect()
            };
            let got = stereo(&tone(from, from / 10), from, to);
            let want = tone(to, to / 10);
            assert_eq!(got.len(), want.len());
            let inside = 200..got.len() - 200;
            let worst = got[inside.clone()]
                .iter()
                .zip(&want[inside])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.001, "{from} to {to}: {worst}");
        }
    }

    #[test]
    fn a_note_the_new_rate_cannot_hold_is_left_out() {
        let tone: Vec<f32> = (0..9_600)
            .flat_map(|i| [(2.0 * PI * 30_000.0 * f64::from(i) / 96_000.0).sin() as f32; 2])
            .collect();
        let out = stereo(&tone, 96_000, 48_000);
        let loudest = out[200..out.len() - 200]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(loudest < 0.001, "{loudest}");
    }
}
