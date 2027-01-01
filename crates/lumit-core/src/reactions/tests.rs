#![allow(clippy::unwrap_used)]
use std::sync::Arc;

use super::*;
use crate::expression::ExpressionContext;
use crate::fx::drivers::frequency_band::track::{BandTrack, BandWant};
use crate::fx::drivers::resolve_drivers;
use crate::fx::params::ParamId;
use crate::fx::registry::AudioTap;
use crate::model::{Document, ProjectItem};
use crate::time::{Duration, FrameRate, Rational};

pub(super) struct Hits;

impl AudioTap for Hits {
    fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn band_track(&self, _: &BandWant<'_>) -> Option<BandTrack> {
        let on = |t: f64| (1.0..6.0).contains(&t) && t.fract() < 0.5;
        let db = (0..800).map(|i| {
            if on(f64::from(i) * 0.01) {
                -10.0
            } else {
                -120.0
            }
        });
        Some(BandTrack {
            first: 0.0,
            step: 0.01,
            db: db.collect(),
            runs: Default::default(),
        })
    }
}

pub(super) fn scene() -> Composition {
    Composition {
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
        id: Uuid::now_v7(),
        name: "Scene".into(),
        width: 64,
        height: 64,
        frame_rate: FrameRate::new(24, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: crate::model::LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn read(reaction: Reaction, base: f64, times: &[f64]) -> Vec<f64> {
    falling(reaction, base, false, times)
}

pub(super) fn at_once(graph: &mut LayerGraph) {
    for band in &mut graph.nodes {
        let _ = set_number(band, "decay", 0.0);
    }
}

fn falling(reaction: Reaction, base: f64, soft: bool, times: &[f64]) -> Vec<f64> {
    let comp = scene();
    let mut blur = builtins::instantiate("blur").unwrap();
    set_number(&mut blur, "radius", base).unwrap();
    let ask = Ask {
        reaction,
        hearing: Hearing::Comp,
        amount: Some(8.0),
        at: 0.0,
    };
    let mut graph = react(&comp, &LayerGraph::default(), &blur, &["radius"], ask).unwrap();
    if !soft {
        at_once(&mut graph);
    }
    graph.validate(std::slice::from_ref(&blur)).unwrap();
    let id = comp.id;
    let mut document = Document::new();
    document.items.push(ProjectItem::Composition(comp.into()));
    let context = Arc::new(ExpressionContext {
        document: Arc::new(document),
        comp: Some(id),
        layer: None,
        comp_time: 0.0,
        current_depth: 0,
        inputs: None,
    });
    times
        .iter()
        .map(|t| {
            let found = resolve_drivers(&graph, *t, context.clone(), Some(&Hits));
            let row = found.param(NodeRef::Effect(blur.id), ParamId::new("radius"));
            f64::from(row.unwrap().as_f32())
        })
        .collect()
}

#[test]
fn every_reaction_starts_from_the_value_the_row_had() {
    for (name, reaction) in Reaction::ALL {
        assert_eq!(read(reaction, 20.0, &[0.5]), [20.0], "{name}");
    }
}

#[test]
fn each_reaction_moves_as_its_name_says() {
    let near = |reaction, times: &[f64], want: &[f64]| {
        let got = read(reaction, 20.0, times);
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 0.2, "{reaction:?} {got:?} for {want:?}");
        }
    };
    near(Reaction::Pulse, &[1.2, 1.7], &[28.0, 20.0]);
    near(Reaction::Gate, &[1.2, 1.7], &[28.0, 20.0]);
    near(Reaction::PulseRunning, &[1.7, 2.7], &[24.0, 28.0]);
    near(
        Reaction::Oscillate,
        &[1.125, 1.375, 1.7],
        &[28.0, 12.0, 20.0],
    );
    near(
        Reaction::Step,
        &[1.2, 2.2, 3.2, 4.2, 5.2],
        &[22.0, 24.0, 26.0, 20.0, 22.0],
    );
    near(
        Reaction::StepBack,
        &[1.2, 2.2, 3.2, 4.2, 5.2],
        &[22.0, 24.0, 26.0, 24.0, 22.0],
    );
    near(Reaction::Rise, &[1.5, 2.25], &[24.0, 22.0]);
    near(Reaction::Bounce, &[1.0, 1.99], &[28.0, 20.0]);
    near(
        Reaction::Shape,
        &[0.9, 1.05, 1.5, 2.05],
        &[20.0, 28.0, 20.0, 28.0],
    );
    let held = read(Reaction::OscillateRunning, 20.0, &[1.6, 1.9]);
    assert!((held[0] - held[1]).abs() < 1e-3);
    let strobe = read(Reaction::Strobe, 20.0, &[1.02, 1.1, 1.19, 1.27]);
    assert!(
        strobe.contains(&20.0) && strobe.iter().any(|v| *v > 27.0),
        "{strobe:?}"
    );
}

#[test]
fn a_new_pulse_falls_away_and_a_gate_still_shuts_at_once() {
    let pulse = falling(Reaction::Pulse, 20.0, true, &[1.2, 1.6, 1.7, 1.95]);
    assert!((pulse[0] - 28.0).abs() < 0.2, "{pulse:?}");
    assert!(pulse.is_sorted_by(|a, b| a > b), "{pulse:?}");
    assert!(pulse[3] > 20.0 && pulse[3] < 23.0, "{pulse:?}");
    let gate = falling(Reaction::Gate, 20.0, true, &[1.2, 1.7]);
    assert!((gate[1] - 20.0).abs() < 0.2, "{gate:?}");
}

#[test]
fn a_moved_anchor_takes_the_turning_point_with_it_on_a_layer_and_a_clip() {
    use crate::sequence::{geometry::PicturePlacement, Clip, ClipSource};
    let mut comp = scene();
    let ask = Ask {
        reaction: Reaction::Pulse,
        hearing: Hearing::Comp,
        amount: None,
        at: 0.0,
    };
    let mut layer = crate::edits::null_layer(&comp);
    layer.kind = LayerKind::Solid {
        def: Uuid::now_v7(),
    };
    let (effects, _) = react_transform(&comp, &layer, &["rotation"], ask).unwrap();
    let still = [&layer.transform.anchor_x, &layer.transform.anchor_y].map(|p| p.value_at(0.0));
    let transform = effects.last().unwrap().clone();

    let mut row = layer.clone();
    row.id = Uuid::now_v7();
    let r = |n: i64| Rational::new(n, 1).unwrap();
    let mut clip = Clip::new(ClipSource::Solid(Uuid::now_v7()), r(0), r(4), r(3), r(4));
    let mut placed = PicturePlacement::new((64.0, 64.0), (64.0, 64.0), Default::default());
    let key = |time: i64, value| crate::anim::Keyframe {
        time: r(time),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    };
    let keys = vec![key(0, still[0]), key(2, still[0] + 20.0)];
    placed.transform.anchor_x.animation = crate::anim::Animation::Keyframed(keys);
    placed.transform.anchor_y = Property::fixed(still[1]);
    clip.placement = Some(Box::new(placed));
    let mut on_clip = transform.clone();
    on_clip.id = Uuid::now_v7();
    clip.effects = vec![on_clip.clone()];
    row.kind = LayerKind::Sequence {
        clips: vec![clip].into(),
    };

    layer.effects = effects;
    layer.transform.anchor_x = Property::fixed(still[0] + 30.0);
    let (first, second) = (layer.id, row.id);
    comp.layers = vec![layer, row];
    let id = comp.id;
    let mut document = Document::new();
    document.items.push(ProjectItem::Composition(comp.into()));
    let document = Arc::new(document);
    let shift = |layer, e: &EffectInstance, t| {
        let context = Arc::new(ExpressionContext {
            document: Arc::clone(&document),
            comp: Some(id),
            layer: Some(layer),
            comp_time: t,
            current_depth: 0,
            inputs: None,
        });
        turn(e, &context, t)
    };
    assert_eq!(shift(first, &transform, 1.0), [30.0, 0.0]);
    assert_eq!(shift(second, &on_clip, 4.0), [10.0, 0.0]);
}
