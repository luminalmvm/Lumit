#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Property};
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::fx::builtins::instantiate_for_raster;
use lumit_core::fx::catalogue::BUILTIN_DEFS;
use lumit_core::fx::resolved::hard_range;
use lumit_core::fx::schema::{EffectSchema, FxCategory, ParamKind};
use lumit_core::model::{
    Document, EffectInstance, EffectValue, LayerKind, LinearColour, ProjectItem, SolidDef,
};
use lumit_core::ops::{apply, Op};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const PARTS: usize = 4;
const COMP: (u32, u32) = (48, 27);
const PLAIN: [&str; 3] = ["mix", "opacity", "amount"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Set {
    Fresh,
    Lowest,
    Highest,
    Past,
    PastByExpression,
}

fn draws(schema: &EffectSchema) -> bool {
    !matches!(
        schema.category,
        FxCategory::Audio
            | FxCategory::Drivers
            | FxCategory::SiceliotDrivers
            | FxCategory::Controls
    )
}

fn number(kind: &ParamKind, set: Set) -> Option<f64> {
    let slider = match kind {
        ParamKind::Float { slider, .. } => *slider,
        ParamKind::Slider { range, .. } => *range,
        ParamKind::Int { slider, .. } => (slider.0 as f64, slider.1 as f64),
        ParamKind::Angle { .. } => (-3600.0, 3600.0),
        _ => return None,
    };
    let (low, high) = hard_range(kind);
    Some(match set {
        Set::Lowest => low.unwrap_or(slider.0),
        Set::Highest => slider.1.min(high.unwrap_or(slider.1)),
        _ => 1e300,
    })
}

fn turned(e: &mut EffectInstance, schema: &EffectSchema, set: Set) {
    for row in schema.params.iter().filter(|p| !PLAIN.contains(&p.id)) {
        let Some(p) = e.params.iter_mut().find(|p| p.id == row.id) else {
            continue;
        };
        let light = match set {
            Set::Lowest => 0.0,
            Set::Highest => 1000.0,
            _ => 1e300,
        };
        p.value = match (&p.value, number(&row.kind, set)) {
            (EffectValue::Colour(_), _) => {
                EffectValue::Colour([light, light, light, 1.0].map(Property::fixed))
            }
            (_, Some(v)) if set == Set::PastByExpression => EffectValue::Float(Property {
                animation: Animation::Expression(format!("{v:e} * (time + 1)")),
                extra: Default::default(),
            }),
            (_, Some(v)) => EffectValue::Float(Property::fixed(v)),
            _ => continue,
        };
    }
}

fn scene(name: &str, set: Set, (w, h): (u32, u32)) -> (Arc<Document>, Uuid) {
    let schema = BUILTIN_DEFS.get(name).unwrap().schema();
    let mut doc = Document::new();
    let settings = CompSettings {
        width: COMP.0,
        height: COMP.1,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour([0.7, 0.3, 0.1, 1.0]),
        width: w,
        height: h,
        extra: Default::default(),
    }));
    let mut layer = base_layer(
        "Layer".into(),
        LayerKind::Solid { def },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(f64::from(w), f64::from(h), COMP.0, COMP.1),
    );
    let mut effect = instantiate_for_raster(name, f64::from(w), f64::from(h)).unwrap();
    if set != Set::Fresh {
        turned(&mut effect, schema, set);
    }
    layer.effects.push(effect);
    let layer = Box::new(layer);
    apply(
        &mut doc,
        &Op::AddLayer {
            comp,
            index: 0,
            layer,
        },
    )
    .unwrap();
    (Arc::new(doc), comp)
}

fn every_effect_draws(part: usize, set: Set, size: (u32, u32)) -> Vec<String> {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return Vec::new();
    };
    let mut wrong = Vec::new();
    for def in BUILTIN_DEFS.iter().skip(part).step_by(PARTS) {
        let schema = def.schema();
        if !draws(schema) {
            continue;
        }
        let name = schema.match_name;
        let (doc, comp) = scene(name, set, size);
        r.watch_faults();
        let drawn = r.render_preview_linear(&doc, comp, 2, Default::default());
        if let Some(fault) = r.faults() {
            wrong.push(format!("{name}: {fault:?}"));
        }
        match drawn {
            Ok((px, ..)) => {
                let bad = px.iter().filter(|v| !v.is_finite()).count();
                if bad > 0 {
                    wrong.push(format!("{name}: {bad} values are not numbers"));
                }
            }
            Err(e) if e.contains("video memory") => {}
            Err(e) => wrong.push(format!("{name}: {e}")),
        }
    }
    wrong
        .iter()
        .map(|w| format!("{set:?} at {size:?}: {w}"))
        .collect()
}

macro_rules! each_part {
    ($($name:ident: $part:expr;)*) => {$(
        #[test]
        fn $name() {
            let mut wrong = Vec::new();
            for set in [Set::Lowest, Set::Highest, Set::Past, Set::PastByExpression] {
                wrong.extend(every_effect_draws($part, set, COMP));
            }
            for size in [(1, 1), (1, 400), (400, 1), (7, 13)] {
                wrong.extend(every_effect_draws($part, Set::Fresh, size));
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        }
    )*};
}

each_part! {
    every_effect_at_its_limits_one: 0;
    every_effect_at_its_limits_two: 1;
    every_effect_at_its_limits_three: 2;
    every_effect_at_its_limits_four: 3;
}

#[test]
fn a_tall_picture_drawn_in_bands_is_the_same() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for name in ["hologram", "holographic_foil"] {
        let (doc, comp) = scene(name, Set::Fresh, COMP);
        let mut draw = |cut| {
            r.clear_frame_textures();
            lumit_gpu::test_support::cut_draws_at(cut);
            let drawn = r.render_preview_linear(&doc, comp, 2, Default::default());
            lumit_gpu::test_support::cut_draws_at(None);
            drawn.unwrap().0
        };
        let whole = draw(None);
        assert_eq!(
            whole,
            draw(Some(1.0)),
            "{name} changes when it is drawn in bands"
        );
    }
}

#[test]
fn exposure_stays_a_number_under_a_matte() {
    for stops in [64.0, 127.0, 128.0, 1000.0f32] {
        let e = lumit_core::fx::effects::exposure::Exposure { stops, mix: 100.0 };
        let (factor, _) = e.packed();
        assert!(factor.is_finite() && e.held_stops().exp2().is_finite());
        assert_eq!(factor, stops.min(127.0).exp2());
    }
}
