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
    let comp = scene();
    let mut blur = builtins::instantiate("blur").unwrap();
    set_number(&mut blur, "radius", base).unwrap();
    let ask = Ask {
        reaction,
        hearing: Hearing::Comp,
        amount: Some(8.0),
        at: 0.0,
    };
    let graph = react(&comp, &LayerGraph::default(), &blur, &["radius"], ask).unwrap();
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
