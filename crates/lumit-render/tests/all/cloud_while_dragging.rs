#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
use lumit_core::fx::builtins;
use lumit_core::model::{
    Document, EffectInstance, EffectValue, LayerKind, LinearColour, ProjectItem, SolidDef,
    TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

const WIDE: u32 = 320;
const HIGH: u32 = 180;

fn sky(cloud: EffectInstance) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: WIDE,
        height: HIGH,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let solid = |name: &str, colour| SolidDef {
        id: Uuid::now_v7(),
        name: name.into(),
        colour: LinearColour(colour),
        width: WIDE,
        height: HIGH,
        extra: serde_json::Map::new(),
    };
    let blue = solid("Sky", [0.1, 0.25, 0.6, 1.0]);
    let white = solid("Cloud", [1.0; 4]);
    let (blue_id, white_id) = (blue.id, white.id);
    doc.items.push(ProjectItem::Solid(blue));
    doc.items.push(ProjectItem::Solid(white));
    let duration = doc.comp(comp).unwrap().duration.0;
    let (x, y) = (f64::from(WIDE) / 2.0, f64::from(HIGH) / 2.0);
    let middle = TransformGroup {
        anchor_x: Property::fixed(x),
        anchor_y: Property::fixed(y),
        position_x: Property::fixed(x),
        position_y: Property::fixed(y),
        ..TransformGroup::default()
    };
    let back = LayerKind::Solid { def: blue_id };
    let back = base_layer("Sky".into(), back, duration, middle.clone());
    let deck = LayerKind::Solid { def: white_id };
    let mut deck = base_layer("Cloud".into(), deck, duration, middle.clone());
    deck.switches.three_d = true;
    deck.effects = vec![cloud];
    let eye = LayerKind::Camera {
        zoom: Property::fixed(250.0),
        options: Box::new(lumit_core::camera_options::CameraOptions::fresh(
            250.0,
            (x, y, 0.0),
        )),
        solve_link: None,
        correction_base: None,
    };
    let tilted = TransformGroup {
        anchor_x: Property::fixed(0.0),
        anchor_y: Property::fixed(0.0),
        position_z: Property::fixed(-3000.0),
        rotation_x: Property::fixed(19.0),
        ..middle
    };
    let eye = base_layer("Camera".into(), eye, duration, tilted);
    for layer in [back, deck, eye] {
        let op = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        apply(&mut doc, &op).unwrap();
    }
    (Arc::new(doc), comp)
}

fn blocks(rgba: &[u8], (w, h): (u32, u32), (across, down): (u32, u32)) -> Vec<f64> {
    let mut sums = vec![(0.0, 0.0); (across * down) as usize];
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let at = &mut sums[(y * down / h * across + x * across / w) as usize];
        at.0 += px[..3].iter().map(|v| f64::from(*v)).sum::<f64>() / 3.0;
        at.1 += 1.0;
    }
    sums.iter().map(|(v, n)| v / n).collect()
}

fn set(e: &mut EffectInstance, id: &str, v: f64) {
    let p = e.params.iter_mut().find(|p| p.id == id).unwrap();
    p.value = EffectValue::Float(Property::fixed(v));
}

#[test]
fn a_dragged_cloud_starts_from_the_look_it_had() {
    let Ok(mut shared) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut cloud = builtins::instantiate_for_raster("cloud", 1920.0, 1080.0).unwrap();
    let quality = cloud.params.iter_mut().find(|p| p.id == "quality").unwrap();
    quality.value = EffectValue::Choice(0);
    let (doc, comp) = sky(cloud.clone());
    let (settled, w, h) = shared.render_rgba(&doc, comp, 0, 1.0).unwrap();
    set(&mut cloud, "coverage", 47.2);
    let (doc, comp) = sky(cloud);
    let _rough = lumit_render::plan::drag_preview(1.0);
    let (dragged, ..) = shared.render_rgba(&doc, comp, 0, 1.0).unwrap();
    let grid = (16, 9);
    let (a, b) = (
        blocks(&settled, (w, h), grid),
        blocks(&dragged, (w, h), grid),
    );
    let jumps = a.iter().zip(&b).map(|(a, b)| b - a);
    let mean = jumps.clone().sum::<f64>() / a.len() as f64;
    let most = jumps.fold(0.0, |m: f64, j| m.max(j.abs()));
    assert!(a.iter().any(|v| *v > 150.0), "no lit cloud: {a:?}");
    assert!(mean.abs() < 1.5 && most < 12.0, "mean {mean}, most {most}");
}

#[test]
fn a_cloud_played_frame_by_frame_bakes_its_light_in_turns() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut cloud = builtins::instantiate_for_raster("cloud", 1920.0, 1080.0).unwrap();
    let quality = cloud.params.iter_mut().find(|p| p.id == "quality").unwrap();
    quality.value = EffectValue::Choice(0);
    set(&mut cloud, "coverage", 61.7);
    let (doc, comp) = sky(cloud);
    r.set_exact_playback_render(true);
    let began = Instant::now();
    let mut turns = 0;
    let mut played = None;
    while played.is_none() && began.elapsed().as_secs() < 10 {
        match r.render_rgba(&doc, comp, 0, 1.0) {
            Ok(drawn) => played = Some(drawn),
            Err(why) => {
                assert_eq!(why, lumit_render::cancel::CANCELLED);
                turns += 1;
            }
        }
    }
    r.set_exact_playback_render(false);
    r.set_deferred_flare_bakes(false);
    assert!(turns > 0, "the whole light was baked in one go");
    if let Some(played) = played {
        let mut fresh = HeadlessRenderer::new().unwrap();
        let still = fresh.render_rgba(&doc, comp, 0, 1.0).unwrap();
        assert!(played == still, "the played frame isn't the still one");
    }
}
