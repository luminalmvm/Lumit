use super::*;
use crate::anim::{Animation, Keyframe, SideInterp};
use crate::fx::drivers::frequency_band::track::{BandRange, BandTrack, BandWant};
use crate::time::Rational;

struct Knocks;

impl AudioTap for Knocks {
    fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn band_track(&self, want: &BandWant<'_>) -> Option<BandTrack> {
        let step = 0.01;
        let db = (0..400).map(|i| {
            let t = f64::from(i) * step;
            let low = match want.range {
                BandRange::Fixed(low, _) => low,
                BandRange::Moving { at, .. } => at(t).0,
            };
            let on = (1.0..1.2).contains(&t) || (2.0..2.2).contains(&t);
            if on && low < 100.0 {
                -10.0
            } else {
                -120.0
            }
        });
        Some(BandTrack {
            first: 0.0,
            step,
            db: db.collect(),
            runs: Default::default(),
        })
    }
}

fn read(node: &EffectInstance, port: &str, lt: f64) -> f32 {
    let context = staged(Vec::new(), LayerGraph::default());
    driver_out(node, port, lt, context, Some(&Knocks))
}

#[test]
fn a_band_counts_hits_and_holds_its_total_between_them() {
    let mut node = inst("frequency_band");
    assert_eq!(
        [0.5, 1.1, 1.5, 2.1].map(|t| read(&node, "level", t)),
        [0.0, 1.0, 0.0, 1.0]
    );
    assert_eq!(
        [0.5, 1.1, 1.5, 2.1].map(|t| read(&node, "gate", t)),
        [0.0, 1.0, 0.0, 1.0]
    );
    assert_eq!(
        [0.5, 1.1, 1.5, 2.1, 9.0].map(|t| read(&node, "count", t)),
        [0.0, 1.0, 1.0, 2.0, 2.0]
    );
    assert!((read(&node, "since", 1.5) - 0.5).abs() < 0.011);
    let held = read(&node, "total", 1.4);
    assert!((held - 0.2).abs() < 0.011, "{held}");
    assert_eq!(read(&node, "total", 1.9), held);

    set(&mut node, "decay", 2.0);
    assert!((read(&node, "level", 1.69) - (-0.25f32).exp()).abs() < 0.01);
    assert_eq!(
        read(&node, "count", 2.1),
        2.0,
        "a long release joins no hits"
    );
    let tail = read(&node, "total", 20.0);
    assert!((read(&node, "total", 60.0) - tail).abs() < 0.01);

    set(&mut node, "decay", 0.0);
    set(&mut node, "offset", 0.5);
    assert_eq!([1.1, 1.6].map(|t| read(&node, "gate", t)), [0.0, 1.0]);
}

#[test]
fn a_keyed_range_is_read_at_each_moment() {
    let mut node = inst("frequency_band");
    let key = |tenths: i64, value: f64| Keyframe {
        time: Rational::new(tenths, 10).unwrap(),
        value,
        interp_in: SideInterp::Hold,
        interp_out: SideInterp::Hold,
    };
    for p in node.params.iter_mut().filter(|p| p.id == "from") {
        if let crate::model::EffectValue::Float(v) = &mut p.value {
            v.animation = Animation::Keyframed(vec![key(0, 40.0), key(15, 110.0)]);
        }
    }
    assert_eq!(
        [1.1, 2.1, 3.0].map(|t| read(&node, "count", t)),
        [1.0, 1.0, 1.0]
    );
}

struct Kept(BandTrack);

impl AudioTap for Kept {
    fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn band_track(&self, _: &BandWant<'_>) -> Option<BandTrack> {
        Some(self.0.clone())
    }
}

#[test]
fn keyed_rows_read_the_same_from_a_kept_track_in_any_order() {
    let mut node = inst("frequency_band");
    let key = |time: i64, value: f64| Keyframe {
        time: Rational::new(time, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    for p in &mut node.params {
        let to = match p.id.as_str() {
            "threshold" => 90.0,
            "decay" => 1.0,
            _ => continue,
        };
        if let crate::model::EffectValue::Float(v) = &mut p.value {
            v.animation = Animation::Keyframed(vec![key(0, 10.0 * to / 90.0), key(4, to)]);
        }
    }
    let range = BandRange::Fixed(40.0, 120.0);
    let want = BandWant {
        layer: None,
        clip: None,
        range,
    };
    let kept = Kept(Knocks.band_track(&want).unwrap());
    for t in [2.1, 0.5, 1.1, 3.0, 1.5, 2.1] {
        for port in ["level", "gate", "count", "total", "since"] {
            let context = staged(Vec::new(), LayerGraph::default());
            let got = driver_out(&node, port, t, context, Some(&kept));
            assert_eq!(got, read(&node, port, t), "{port} at {t}");
        }
    }
}
