#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use super::draw::{laid_out, render};
use super::sound::reading;
use super::*;
use crate::anim::Property;
use crate::expression::ExpressionContext;
use crate::fx::markers::MarkerContext;
use crate::fx::registry::AudioTap;
use crate::model::EffectValue;

struct Tone(f64, Option<f64>);

impl AudioTap for Tone {
    fn fps(&self) -> Option<f64> {
        self.1
    }

    fn samples(&self, _: uuid::Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn strip(
        &self,
        _: Option<uuid::Uuid>,
        _: Option<uuid::Uuid>,
        _: f64,
        half: f64,
        out: &mut Vec<f32>,
    ) -> Option<f64> {
        let rate = 48_000.0;
        let n = (half * 2.0 * rate) as usize;
        out.extend((0..n).map(|i| (std::f64::consts::TAU * self.0 * i as f64 / rate).sin() as f32));
        Some(rate)
    }
}

fn instance() -> crate::model::EffectInstance {
    crate::fx::builtins::instantiate(MATCH_NAME).unwrap()
}

fn set(e: &mut crate::model::EffectInstance, id: &str, v: f64) {
    for p in &mut e.params {
        if p.id == id {
            p.value = EffectValue::Float(Property::fixed(v));
        }
    }
}

fn context() -> Arc<ExpressionContext> {
    Arc::new(ExpressionContext::detached())
}

#[test]
fn a_tone_lights_the_band_it_is_in() {
    let mut e = instance();
    set(&mut e, "bands", 32.0);
    let levels = reading(&e, 0.0, 30.0, &context(), Some(&Tone(1000.0, None)));
    assert_eq!(levels.len(), 32);
    let (loudest, peak) =
        levels.iter().enumerate().fold(
            (0, 0.0f32),
            |held, (i, l)| if *l > held.1 { (i, *l) } else { held },
        );
    let expected = (32.0 * (1000.0f64 / 40.0).log2() / (16000.0f64 / 40.0).log2()) as usize;
    assert!(
        loudest.abs_diff(expected) <= 1,
        "band {loudest}, wanted {expected}"
    );
    assert!(
        peak > 0.9,
        "a full-scale tone reads near the top, got {peak}"
    );
    assert!(levels[0] < 0.2 && levels[31] < 0.2, "{levels:?}");
}

#[test]
fn a_waveform_reads_signed_samples_and_no_sound_is_silence() {
    let mut e = instance();
    for p in &mut e.params {
        if p.id == "shape" {
            p.value = EffectValue::Choice(SHAPE_WAVEFORM);
        }
    }
    let wave = reading(&e, 0.0, 30.0, &context(), Some(&Tone(90.0, None)));
    assert!(
        wave.iter().any(|s| *s > 0.5) && wave.iter().any(|s| *s < -0.5),
        "{wave:?}"
    );
    let quiet = reading(&e, 0.0, 30.0, &context(), None);
    assert!(quiet.iter().all(|s| *s == 0.0));
}

#[test]
fn smoothing_is_counted_in_the_frames_of_the_comp_that_is_heard() {
    let mut e = instance();
    set(&mut e, "smoothing", 4.0);
    let read = |fps, heard| reading(&e, 0.0, fps, &context(), Some(&Tone(1000.0, heard)));
    assert_ne!(read(10.0, None), read(60.0, None));
    assert_eq!(read(10.0, Some(24.0)), read(60.0, Some(24.0)));
    assert_eq!(read(10.0, Some(24.0)), read(24.0, None));
}

#[test]
fn a_bar_at_full_level_reaches_height_in_the_outside_colour() {
    let e = instance();
    let ops = crate::fx::resolved::resolve_stack(
        std::slice::from_ref(&e),
        0.0,
        1000.0,
        1.0,
        &MarkerContext::NONE,
        context(),
    );
    let mut s = AudioSpectrum::read(ops.get(0).unwrap().params);
    s.bands = 2;
    s.thickness = 8.0;
    s.height = 100.0;
    s.from_x = 0.0;
    s.to_x = 200.0;
    s.from_y = 150.0;
    s.to_y = 150.0;
    s.inside_colour = [0.0, 0.0, 1.0, 1.0];
    s.outside_colour = [1.0, 0.0, 0.0, 1.0];
    let (w, h) = (200u32, 200u32);
    let laid = laid_out(&s, 1.0, &[1.0, 0.0], &MaskPolyline::default(), w, h);
    let mut rgba = vec![0.0; (w * h * 4) as usize];
    render(&mut rgba, w, h, &laid);
    let at = |x: u32, y: u32| {
        let i = (y * w + x) as usize * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    assert!(at(50, 148)[2] > 0.9, "{:?}", at(50, 148));
    assert!(at(50, 53)[0] > 0.9, "{:?}", at(50, 53));
    assert_eq!(at(50, 40)[3], 0.0);
    assert!(at(150, 150)[3] > 0.9);
    assert_eq!(at(150, 120)[3], 0.0);
}

#[test]
fn the_points_socket_hands_on_the_tips() {
    let mut e = instance();
    set(&mut e, "bands", 16.0);
    let id = e.id;
    let graph = crate::graph::LayerGraph::default();
    let mut doc = crate::model::Document::new();
    let comp = crate::model::Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: uuid::Uuid::now_v7(),
        name: "c".into(),
        width: 1920,
        height: 1080,
        frame_rate: crate::time::FrameRate::new(60, 1).unwrap(),
        duration: crate::time::Duration(crate::time::Rational::new(10, 1).unwrap()),
        background: crate::model::LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    doc.items
        .push(crate::model::ProjectItem::Composition(comp.into()));
    let context = Arc::new(ExpressionContext {
        document: Arc::new(doc),
        comp: Some(comp_id),
        layer: None,
        comp_time: 0.0,
        current_depth: 0,
        inputs: None,
    });
    let stream = crate::fx::drivers::effect_stream_in(
        &graph,
        id,
        0.0,
        context,
        Some(&Tone(1000.0, None)),
        crate::fx::points::Projection::FLAT,
        Some(std::slice::from_ref(&e)),
        crate::fx::drivers::NO_CLONE,
    )
    .unwrap();
    assert_eq!(stream.position.len(), 16);
    let highest = stream
        .position
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min);
    assert!(
        highest < 540.0 - 200.0,
        "the tone's bar reaches up, got {highest}"
    );
}

#[test]
fn a_smaller_preview_draws_it_smaller_in_the_same_place() {
    let mut e = instance();
    for (row, v) in [
        ("from_x", 40.0),
        ("from_y", 60.0),
        ("to_x", 200.0),
        ("to_y", 90.0),
    ] {
        set(&mut e, row, v);
    }
    let mask = MaskPolyline {
        points: vec![[40.0, 60.0], [200.0, 90.0]],
        arc: vec![0.0, 160.0f32.hypot(30.0)],
        ..MaskPolyline::default()
    };
    for path in [MaskPolyline::default(), mask] {
        let at = |scale: f32| {
            let ops = crate::fx::resolved::resolve_stack(
                std::slice::from_ref(&e),
                0.0,
                340.0 * scale,
                scale,
                &MarkerContext::NONE,
                context(),
            );
            let p = ops.get(0).unwrap().params;
            let (w, h) = ((256.0 * scale) as u32, (128.0 * scale) as u32);
            let px_scale = p.float(AudioSpectrum::DERIVED_PX_SCALE, 1.0);
            laid_out(&AudioSpectrum::read(p), px_scale, &[0.5; 64], &path, w, h)
        };
        let (full, half) = (at(1.0), at(0.5));
        assert!((half.half - full.half * 0.5).abs() < 1e-3);
        assert_eq!(full.pieces.len(), half.pieces.len());
        for (a, b) in full
            .pieces
            .iter()
            .step_by(3)
            .zip(half.pieces.iter().step_by(3))
        {
            for (a, b) in a.iter().zip(b) {
                assert!((a * 0.5 - b).abs() < 1e-2, "{a} at full and {b} at half");
            }
        }
    }
}

struct Hit;

impl AudioTap for Hit {
    fn samples(&self, _: uuid::Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn strip(
        &self,
        _: Option<uuid::Uuid>,
        _: Option<uuid::Uuid>,
        _: f64,
        half: f64,
        out: &mut Vec<f32>,
    ) -> Option<f64> {
        let rate = 48_000.0;
        let n = (half * rate) as i64;
        out.extend((-n..n).map(|i| {
            let t = 1.0 + i as f64 / rate;
            if (0.0..0.2).contains(&t) {
                (std::f64::consts::TAU * 1000.0 * t).sin() as f32
            } else {
                0.0
            }
        }));
        Some(rate)
    }
}

#[test]
fn a_bar_falls_after_a_hit_and_its_peak_waits_above_it() {
    let mut e = instance();
    set(&mut e, "bands", 32.0);
    let second = Arc::new(ExpressionContext {
        comp_time: 1.0,
        ..(*context()).clone()
    });
    let read = |e: &EffectInstance| {
        let found = reading(e, 1.0, 30.0, &second, Some(&Hit));
        let top = |part: &[f32]| part.iter().copied().fold(0.0f32, f32::max);
        (top(&found[..32]), top(&found[32..]), found.len())
    };
    assert_eq!(read(&e), (0.0, 0.0, 32), "gone 0.8 s after the hit");
    set(&mut e, "fall", 2.0);
    let (bar, _, _) = read(&e);
    assert!((0.5..0.75).contains(&bar), "{bar}");
    for p in e.params.iter_mut().filter(|p| p.id == "peaks") {
        p.value = EffectValue::Bool(true);
    }
    set(&mut e, "peak_hold", 1.0);
    let (bar, peak, count) = read(&e);
    assert!(peak > 0.9 && bar < peak, "{bar} under {peak}");
    assert_eq!(count, 64);
}

#[test]
fn floor_and_ceiling_open_up_a_quiet_sound() {
    let mut e = instance();
    set(&mut e, "bands", 32.0);
    let loudest = |e: &EffectInstance| {
        let found = reading(e, 0.0, 30.0, &context(), Some(&Tone(1000.0, None)));
        found.iter().copied().fold(0.0f32, f32::max)
    };
    let plain = loudest(&e);
    set(&mut e, "ceiling", -20.0);
    assert_eq!(loudest(&e), 1.0);
    set(&mut e, "ceiling", 0.0);
    set(&mut e, "floor", -6.0);
    assert!(loudest(&e) <= plain);
}
