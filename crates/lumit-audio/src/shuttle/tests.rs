use super::{Cursor, Mode};
use crate::{block::MixWork, fill, plan_of, Scrub, Shared};
use lumit_media::audio::AudioBuffer;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[test]
fn continuous_shuttle_preserves_pitch_or_transposes_and_stops() {
    let (rate, hz) = (48_000u32, 337.0f32);
    let samples: Vec<f32> = (0..rate as usize * 16)
        .flat_map(|n| {
            let v = (std::f32::consts::TAU * hz * n as f32 / rate as f32).sin() * 0.4;
            [v, -v * 0.5]
        })
        .collect();
    let shared = Shared::new(Some(plan_of(Arc::new(AudioBuffer { rate, samples }))));
    let (mut scrub, mut work) = (Scrub::new(rate), MixWork::new(rate));
    let mut plans = crate::held::Plans::new(rate, &shared);
    let mut out = vec![0.0f32; 251 * 2];
    for mode in [Mode::Speech, Mode::Spectral, Mode::VariSpeed] {
        for percent in [150, -150, 125, -235, 200, -300, 400, 800, -1600, 3200, -100] {
            let start = if percent < 0 { 15 } else { 1 } * rate as usize;
            let cursor = Cursor::new(start, percent, mode);
            shared.shuttle.store(cursor.encode(), Ordering::Release);
            let mut left = Vec::new();
            for n in 0..80 {
                fill(
                    &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
                );
                if n >= 12 {
                    assert!(out
                        .chunks_exact(2)
                        .all(|p| (p[0] + 2.0 * p[1]).abs() < 0.0001));
                    assert!(out.iter().any(|v| v.abs() > 0.05), "gap at {percent}%");
                    left.extend(out.chunks_exact(2).map(|p| p[0]));
                }
            }
            let rising = left
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count();
            let pitch = rising as f32 * rate as f32 / left.len() as f32;
            let wanted = if mode == Mode::VariSpeed {
                hz * percent.unsigned_abs() as f32 / 100.
            } else {
                hz
            };
            assert!(
                (pitch - wanted).abs() < 0.02 * wanted,
                "mode {} {percent}% heard {pitch} Hz",
                mode as u8
            );
            assert_eq!(
                shared.shuttle.load(Ordering::Acquire),
                cursor.advance(80 * 251).encode()
            );
            assert_eq!(shared.playhead.load(Ordering::Relaxed), 0);
            shared.shuttle.store(0, Ordering::Release);
            fill(
                &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
            );
            assert!(out[256..].iter().all(|s| *s == 0.0));
        }
    }
}

#[test]
fn a_loud_mix_is_limited_and_never_cut_while_shuttling() {
    let rate = 48_000u32;
    let samples: Vec<f32> = (0..rate as usize * 4)
        .flat_map(|n| [(std::f32::consts::TAU * 337.0 * n as f32 / rate as f32).sin() * 2.0; 2])
        .collect();
    let shared = Shared::new(Some(plan_of(Arc::new(AudioBuffer { rate, samples }))));
    let (mut scrub, mut work) = (Scrub::new(rate), MixWork::new(rate));
    let mut plans = crate::held::Plans::new(rate, &shared);
    let mut out = vec![0.0f32; 480 * 2];
    let ceiling = crate::mix::MASTER_CEILING;
    for mode in [Mode::Speech, Mode::Spectral, Mode::VariSpeed] {
        shared.shuttle.store(
            Cursor::new(rate as usize, 150, mode).encode(),
            Ordering::Release,
        );
        let mut heard = Vec::new();
        for n in 0..60 {
            fill(
                &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
            );
            if n >= 12 {
                heard.extend(out.chunks_exact(2).map(|p| p[0].abs()));
            }
        }
        let flat = heard.iter().filter(|v| **v > ceiling * 0.99).count();
        assert!(heard.iter().all(|v| *v <= ceiling));
        assert!(heard.iter().any(|v| *v > ceiling * 0.8));
        assert!(
            flat * 5 < heard.len(),
            "mode {} sits at the ceiling for {flat} of {}",
            mode as u8,
            heard.len()
        );
        shared.shuttle.store(0, Ordering::Release);
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
    }
}
