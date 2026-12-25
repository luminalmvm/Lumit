use super::*;
use crate::build::shading;
use lumit_core::model::{ProjectItem, SolidDef};
use std::sync::Arc;

#[test]
fn expressions_on_lights_materials_and_smoke_follow_the_time() {
    use lumit_core::anim::{Animation, Property};
    use lumit_core::model::{LightDef, LightKind};
    let by = |line: &str| Property {
        animation: Animation::Expression(line.into()),
        ..Property::zero()
    };
    let ten = Rational::new(10, 1).unwrap();
    let base =
        |kind| lumit_core::edits::base_layer("l".into(), kind, ten, TransformGroup::default());

    let mut def = LightDef {
        kind: LightKind::Spot,
        intensity: by("time * 20.0"),
        cone_angle: by("time * 30.0"),
        ..LightDef::default()
    };
    def.colour[1] = by("time / 8.0");
    def.haze.density = by("time * 5.0");
    let light = base(LayerKind::Light {
        light: Box::new(def),
    });
    let solid = Uuid::now_v7();
    let mut lit = base(LayerKind::Solid { def: solid });
    lit.switches.three_d = true;
    lit.transform.material.diffuse = by("time * 10.0");
    let mut gas = base(LayerKind::Solid { def: solid });
    gas.switches.three_d = true;
    gas.transform.opacity = by("time * 25.0");
    gas.effects = vec![lumit_core::fx::builtins::instantiate("smoke").unwrap()];
    let comp = crate::build::render_below_at_tests::comp_with(30, vec![light, lit, gas]);
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "solid".into(),
        colour: LinearColour([1.0; 4]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    }));
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    let doc = Arc::new(doc);
    let comp = doc.comp(id).unwrap();
    let thickness = |t: f64| crate::sim::smoke::volumes(&doc, comp, t)[0].look.thickness;
    let whole = thickness(4.0);
    for t in [2.0, 4.0] {
        let context = lumit_core::model::comp_context(&doc, comp, t);
        let read = lumit_core::model::context_reader(&context, t);
        let light = comp.lights_at(t, &read, None, lumit_core::oklab::RGB)[0];
        assert_eq!(light.gain, (t * 0.2) as f32);
        assert_eq!(light.tint[1], (t / 8.0) as f32);
        assert_eq!(light.cone_deg, t * 15.0);
        assert_eq!(light.haze.density, (t * 5.0) as f32);
        let material = shading::shading_material(comp, &comp.layers[1], t, &context);
        assert_eq!(material.diffuse, (t * 0.2) as f32);
        assert!((thickness(t) - whole * t as f32 / 4.0).abs() < 1e-6);
    }
}
