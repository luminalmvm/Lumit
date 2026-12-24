use lumit_core::anim::Property;
use lumit_core::fx::builtins::instantiate;
use lumit_core::model::{Document, EffectValue, Layer, LayerKind, ProjectItem};
use lumit_core::time::{CompTime, Rational};

use super::{plan_comp_frame, Quality};
use crate::build::render_below_at_tests::{clip, comp_with, posterize_adjustment, text_layer};

fn shutter() -> Layer {
    let mut adjust = posterize_adjustment(1.0);
    adjust.effects = vec![instantiate("accumulation_mb").unwrap()];
    for p in &mut adjust.effects[0].params {
        let v = match p.id.as_str() {
            "samples" => 4.0,
            "shutter_angle" => 360.0,
            "shutter_phase" => -180.0,
            _ => continue,
        };
        p.value = EffectValue::Float(Property::fixed(v));
    }
    adjust
}

#[test]
fn footage_under_time_adjustments_is_planned_at_the_moments_they_show() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let picks = |layers: Vec<Layer>, t: f64| {
        let comp = comp_with(10, layers);
        let jobs = plan_comp_frame(&doc, &comp, t, Quality::default(), &probes);
        jobs.first().map(|job| {
            let at = |frame: usize, blend: Option<(usize, f32)>| {
                let part = blend.map_or(0.0, |(_, w)| w);
                ((frame as f32 + part) * 8.0).round() / 8.0
            };
            let shutter = job.shutter.iter().map(|s| at(s.source_frame, s.blend));
            (job.source_frame, shutter.collect::<Vec<f32>>())
        })
    };
    let grid = posterize_adjustment;
    let spread = |at: f32| [-0.375, -0.125, 0.125, 0.375].map(|o| at + o).to_vec();
    assert_eq!(
        picks(vec![shutter(), grid(2.0), footage.clone()], 1.5),
        Some((15, vec![10.0, 10.0, 15.0, 15.0])),
        "each sample steps to the grid"
    );
    assert_eq!(
        picks(vec![grid(1.0), shutter(), footage.clone()], 1.5),
        Some((10, spread(10.0)))
    );
    let mut off = grid(1.0);
    off.switches.visible = false;
    assert_eq!(
        picks(vec![off, shutter(), footage.clone()], 1.5),
        Some((15, spread(15.0)))
    );

    let ending = |tenths: i64| {
        let mut l = footage.clone();
        l.out_point = CompTime(Rational::new(tenths, 10).unwrap());
        l
    };
    assert_eq!(
        picks(vec![shutter(), ending(15)], 1.5).map(|(_, shutter)| shutter),
        Some(spread(15.0)),
        "the shot before a cut is in the samples of the frame after it"
    );
    assert_eq!(picks(vec![shutter(), ending(15)], 1.6), None);
    assert_eq!(
        picks(vec![grid(1.0), ending(12)], 1.5),
        Some((10, Vec::new())),
        "the held frame still shows the shot that has just ended"
    );

    let mut warped = footage.clone();
    warped.effects = vec![instantiate("timewarp").unwrap()];
    let shown = |layers: Vec<Layer>, t: f64| {
        let (frame, mut shutter) = picks(layers, t).unwrap();
        shutter.push(frame as f32);
        shutter
    };
    let alone = shown(vec![warped.clone()], 1.0);
    let under = shown(vec![grid(1.0), warped], 1.5);
    assert!(alone.len() > 1);
    assert!(
        alone.iter().all(|at| under.contains(at)),
        "a held Timewarp reads {alone:?}, and was fetched {under:?}"
    );
}

#[test]
fn a_precomp_held_over_a_shutter_is_planned_as_the_frame_it_holds() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let scene = comp_with(10, vec![footage]);
    let mut placed = text_layer(0.0);
    placed.kind = LayerKind::Precomp { comp: scene.id };
    doc.items.push(ProjectItem::Composition(scene.into()));
    let outer = comp_with(10, vec![posterize_adjustment(1.0), shutter(), placed]);
    let read = |t: f64| {
        let jobs = plan_comp_frame(&doc, &outer, t, Quality::default(), &probes);
        let of = |s: &crate::decode::ShutterSample| (s.offset, s.source_frame);
        let shutter = jobs[0].shutter.iter().map(of).collect::<Vec<_>>();
        (jobs[0].source_frame, shutter)
    };
    let ((shown, on), (held, off)) = (read(1.0), read(1.1));
    assert_eq!((shown, held), (10, 10));
    assert_eq!((on.len(), off.len()), (4, 4));
    for (offset, frame) in on {
        assert!(
            off.iter()
                .any(|(o, f)| *f == frame && (offset - 1.0 - o).abs() < 1e-6),
            "filed from the playhead"
        );
    }
}
