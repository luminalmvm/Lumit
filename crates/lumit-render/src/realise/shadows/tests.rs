use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
use lumit_core::model::{
    Document, Layer, LayerKind, LightDef, LightKind, LinearColour, ProjectItem, ShadowMode,
    SolidDef, TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_core::time::{CompTime, Rational};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

const BIG: usize = 20;
const SMALL: usize = 60;

fn moving(from: f64, to: f64) -> Property {
    let key = |seconds, value| Keyframe {
        time: Rational::new(seconds, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(0, from), key(8, to)]),
        ..Property::fixed(from)
    }
}

fn scene() -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: 1920,
        height: 1080,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let [big, small] = [(1920, 1080), (100, 100)].map(|(width, height)| {
        let id = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id,
            name: "Card".into(),
            colour: LinearColour([0.3, 0.3, 0.3, 1.0]),
            width,
            height,
            extra: serde_json::Map::new(),
        }));
        LayerKind::Solid { def: id }
    });
    let layer = |kind: LayerKind, at: [f64; 3]| {
        let place = TransformGroup {
            position_x: Property::fixed(at[0]),
            position_y: Property::fixed(at[1]),
            position_z: Property::fixed(at[2]),
            ..TransformGroup::default()
        };
        let mut l = base_layer("L".into(), kind, Rational::new(10, 1).unwrap(), place);
        l.switches.three_d = true;
        l
    };
    let mut layers: Vec<Layer> = vec![layer(big.clone(), [0.0; 3])];
    layers[0].transform.material.accepts_shadows = ShadowMode::On;
    for i in 0..BIG + SMALL {
        let kind = if i < BIG { &big } else { &small };
        let mut card = layer(
            kind.clone(),
            [i as f64 * 15.0, i as f64 * 9.0, -60.0 - i as f64],
        );
        card.transform.material.casts_shadows = ShadowMode::On;
        card.transform.material.light_transmission = Property::fixed(40.0);
        match i % 10 {
            0 => {}
            1 => card.transform.opacity = moving(100.0, 0.0),
            2 => card.in_point = CompTime(Rational::new(2, 1).unwrap()),
            _ => card.out_point = CompTime(Rational::new(6, 1).unwrap()),
        }
        layers.push(card);
    }
    let mut growing = layer(big, [400.0, 300.0, -30.0]);
    growing.transform.material.accepts_shadows = ShadowMode::On;
    (growing.transform.scale_x, growing.transform.scale_y) =
        (moving(0.0, 100.0), moving(0.0, 100.0));
    layers.push(growing);
    let light = LightDef {
        kind: LightKind::Point,
        casts_shadows: true,
        ..LightDef::default()
    };
    let light = LayerKind::Light {
        light: Box::new(light),
    };
    let mut light = layer(light, [0.0, 0.0, -900.0]);
    light.transform.position_x = moving(-4000.0, 4000.0);
    light.transform.position_z = moving(-900.0, -400.0);
    layers.push(light);
    for l in layers {
        let op = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(l),
        };
        apply(&mut doc, &op).unwrap();
    }
    (Arc::new(doc), comp)
}

#[test]
fn no_shadow_picture_changes_size_as_a_scene_plays() {
    let Some(shared) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let (doc, id) = scene();
    let comp = doc.comp(id).unwrap();
    let mut counts = Vec::new();
    let played = [0.0, 0.5, 1.9, 2.0, 4.0, 5.9, 6.0, 7.5, 9.0];
    let from_the_middle = [5.9, 2.0, 0.5, 9.0, 4.0, 1.9, 7.5, 6.0, 0.0];
    for (scale, times) in [(1.0, played), (0.5, played), (0.25, from_the_middle)] {
        let on = Realiser {
            render_scale: scale,
            ..super::super::tests::realiser(&shared, &lut_cache, &fx_cache)
        };
        let blank = |w: f32, h: f32| on.transparent((w * scale) as u32, (h * scale) as u32);
        let (big, small) = (blank(1920.0, 1080.0), blank(100.0, 100.0));
        for t in times {
            let layers =
                crate::build::build_comp_draws(&doc, comp, t, &HashMap::new(), &mut vec![id]);
            let textures: Vec<_> = (layers.iter())
                .map(|l| {
                    if l.natural_size.0 > 500.0 {
                        &big
                    } else {
                        &small
                    }
                })
                .cloned()
                .collect();
            let grown = vec![(1.0, 1.0); layers.len()];
            let eye = [t as f32 * 200.0, 540.0, -2000.0];
            let (sets, _) = on.shadow_casters(&layers, &textures, &grown, 1920, 1080, eye);
            let casting = casters_in(&layers);
            assert!(
                !sets.is_empty() && sets.iter().all(|s| s.side() == 512),
                "{casting} at {t}"
            );
            assert_eq!(many_side(&layers, std::iter::empty(), true), Some(512));
            assert!(many_need(&layers) > 0);
            counts.push(casting);
        }
    }
    let (least, most) = (counts.iter().min().unwrap(), counts.iter().max().unwrap());
    assert!(*least <= FEW_CASTERS && *most > 72, "{counts:?}");
}

#[test]
fn an_export_without_effects_draws_at_the_size_that_names_its_frames() {
    let (mut doc, id) = scene();
    let points = lumit_core::fx::builtins::instantiate(lumit_core::planes::DEPTH_POINTS).unwrap();
    for layer in &mut Arc::make_mut(&mut doc).comp_mut(id).unwrap().layers {
        if layer.transform.material.casts_shadows != ShadowMode::Off {
            layer.effects = vec![points.clone()];
        }
    }
    let options = crate::export::RenderOptions {
        effects: false,
        ..Default::default()
    };
    let doc = crate::export::apply_render_overrides(&doc, &options).unwrap();
    let comp = doc.comp(id).unwrap();
    let sides = lumit_core::shadow_size::sides(&doc, comp, 4.0);
    assert_eq!(sides, Some([512, 512]));
    let layers = crate::build::build_comp_draws(&doc, comp, 4.0, &HashMap::new(), &mut vec![id]);
    assert_eq!(planned(&layers), sides);
    assert!(casters_in(&layers) > 72);
}

fn casters_in(layers: &[CompLayerDraw]) -> usize {
    use lumit_gpu::fx::lighting::LightingShadows::Off;
    let casts = |l: &&CompLayerDraw| l.material.casts_shadows != Off && l.opacity > 0.0;
    layers.iter().filter(casts).count()
}
