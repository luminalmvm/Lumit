use super::*;

const RATE: u32 = 48_000;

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
        let grid = BandSpectrogram::analyse(tone(hz, 1.0, |_| 1.0), RATE);
        let step = grid.steps() / 2;
        let heard = grid.level_db(step, own.0, own.1);
        assert!(heard.abs() < 0.5, "{hz} Hz reads {heard} dB");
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
    let mixed = kick.iter().zip(&bass).map(|(a, b)| 0.5 * (a + b));
    let grid = BandSpectrogram::analyse(mixed, RATE);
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
