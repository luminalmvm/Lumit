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

pub(crate) fn stereo(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == 0 || to == 0 {
        return Vec::new();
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

    let frames = samples.len() / 2;
    let count = (frames as u64 * u64::from(to) / u64::from(from)) as usize;
    let mut out = Vec::with_capacity(count * 2);
    for i in 0..count as u64 {
        let at = i * down;
        let row = (at % up as u64) as usize * width;
        let row = taps.get(row..row + width).unwrap_or_default();
        let end = (at / up as u64) as usize + half + 1;
        let first = end.saturating_sub(width);
        let row = row.get(width - (end - first)..).unwrap_or_default();
        let read = samples.get(first * 2..end.min(frames) * 2);
        let (mut left, mut right) = (0.0f32, 0.0f32);
        for (pair, tap) in read.unwrap_or_default().chunks_exact(2).zip(row) {
            left += pair[0] * tap;
            right += pair[1] * tap;
        }
        out.extend([left, right]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
