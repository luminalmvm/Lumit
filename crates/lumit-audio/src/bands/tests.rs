use super::*;

const RATE: u32 = 48_000;

fn analyse(mono: &[f32]) -> BandSpectrogram {
    let mut listener = Listener::new(RATE);
    listener.hear(mono);
    listener.finish()
}

fn tone(hz: f64, seconds: f64, on: impl Fn(f64) -> f64) -> Vec<f32> {
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            ((std::f64::consts::TAU * hz * t).sin() * on(t)) as f32
        })
        .collect()
}

#[test]
fn a_range_hears_its_own_tone_and_not_another() {
    for (hz, own, other) in [
        (60.0, (40.0, 120.0), (500.0, 2000.0)),
        (1000.0, (500.0, 2000.0), (40.0, 120.0)),
        (320.0, (250.0, 400.0), (2000.0, 8000.0)),
        (9000.0, (6000.0, 12_000.0), (200.0, 1000.0)),
    ] {
        let grid = analyse(&tone(hz, 1.0, |_| 1.0));
        let step = grid.steps() / 2;
        let heard = grid.level_db(step, own.0, own.1);
        assert!((-3.0..0.5).contains(&heard), "{hz} Hz reads {heard} dB");
        let leaked = grid.level_db(step, other.0, other.1);
        assert!(leaked < -50.0, "{hz} Hz leaks {leaked} dB");
    }
}

#[test]
fn a_kick_is_told_from_a_held_bass_note() {
    let kicks = [0.5, 1.5, 2.5];
    let thump = |t: f64| {
        kicks
            .iter()
            .filter(|k| t >= **k)
            .map(|k| (-(t - k) * 20.0).exp())
            .sum::<f64>()
    };
    let kick = tone(60.0, 3.0, thump);
    let bass = tone(200.0, 3.0, |t| if t % 1.0 < 0.7 { 0.5 } else { 0.0 });
    let mixed: Vec<f32> = kick.iter().zip(&bass).map(|(a, b)| 0.5 * (a + b)).collect();
    let grid = analyse(&mixed);
    let track = grid.track_db(40.0, 120.0);
    let hits: Vec<f64> = (1..track.len())
        .filter(|i| track[*i] >= -20.0 && track[*i - 1] < -20.0)
        .map(|i| i as f64 * grid.step_seconds())
        .collect();
    assert_eq!(hits.len(), 3, "{hits:?}");
    for (hit, kick) in hits.iter().zip(kicks) {
        assert!((hit - kick).abs() < 0.04, "{hit} for {kick}");
    }
}

#[test]
fn a_wide_range_reads_no_louder_than_the_curve_drawn_in_it() {
    let mut seed = 1u32;
    let hiss: Vec<f32> = (0..RATE)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (f64::from(seed) / f64::from(u32::MAX) - 0.5) as f32
        })
        .collect();
    let grid = analyse(&hiss);
    let step = grid.steps() / 2;
    let curve = grid.curve_db(step, 96, 3000.0, 12_000.0);
    let top = curve.iter().copied().fold(FLOOR_DB, f32::max);
    assert_eq!(grid.level_db(step, 3000.0, 12_000.0), top);
    assert_eq!(grid.track_db(3000.0, 12_000.0)[step], top);
    let part = grid.level_db(step, 5000.0, 6000.0);
    assert!(part <= top && part > top - 12.0, "{part} under {top}");
}
