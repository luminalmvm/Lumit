use super::*;
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::model::{ColourDepth, EffectInstance, EffectValue};

fn effect(name: &str, set: &[(&str, EffectValue)]) -> EffectInstance {
    let mut e = lumit_core::fx::builtins::instantiate(name).expect("effect");
    for (id, value) in set {
        let p = e.params.iter_mut().find(|p| p.id == *id).expect(id);
        p.value = value.clone();
    }
    e
}

#[test]
fn an_effect_that_works_past_white_or_in_small_shares_holds_at_eight_bits() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (128u32, 32u32);
    let number = |v: f64| EffectValue::Float(Property::fixed(v));
    let mut lit = matrix_layer("Matte", LayerKind::Adjustment, w, h);
    let mut cases = Vec::new();
    for (name, colour, set) in [
        ("film", [0.5, 0.3, 0.1, 1.0], vec![]),
        (
            "accumulation_mb",
            [0.02, 0.01, 0.015, 1.0],
            vec![
                ("samples", number(32.0)),
                ("matte", EffectValue::Layer(Some(lit.id))),
            ],
        ),
        (
            "echo",
            [0.02, 0.01, 0.015, 1.0],
            vec![("mode", EffectValue::Choice(14)), ("echoes", number(16.0))],
        ),
        (
            "timewarp",
            [1.0; 4],
            vec![
                ("speed", number(100.0)),
                ("motion_blur", EffectValue::Bool(true)),
                ("shutter_angle", number(360.0)),
            ],
        ),
        ("style_gradient_overlay", [0.5, 0.3, 0.1, 1.0], vec![]),
        (
            "style_bevel_emboss",
            [0.3, 0.2, 0.1, 1.0],
            vec![("technique", EffectValue::Choice(1))],
        ),
    ] {
        cases.push((vec![effect(name, &set)], colour));
        if name == "echo" {
            cases.push((vec![effect("blur", &[]), effect(name, &set)], colour));
        }
    }
    for (effects, colour) in cases {
        let name = effects.last().unwrap().effect.match_name.clone();
        let (w, h) = match name.as_str() {
            "timewarp" => (480, 270),
            _ => (w, h),
        };
        let (mut doc, comp, solid) = matrix_base(w, h, LinearColour(colour));
        let inner = push_comp(&mut doc, "Inner", w, h);
        let mut mover = matrix_layer("Mover", LayerKind::Solid { def: solid }, w, h);
        if name == "timewarp" {
            let key = |time, value| Keyframe {
                time: Rational::new(time, 1).unwrap(),
                value,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            };
            mover.transform.position_x.animation =
                Animation::Keyframed(vec![key(0, 0.0), key(1, 600.0)]);
            mover.transform.scale_x = Property::fixed(12.5);
            mover.transform.scale_y = Property::fixed(25.0);
        }
        let style = name.starts_with("style_");
        if style {
            mover.transform.scale_x = Property::fixed(50.0);
            mover.transform.scale_y = Property::fixed(50.0);
        }
        doc.comp_mut(inner).unwrap().layers = vec![mover];
        let mut layer = matrix_layer("Art", LayerKind::Precomp { comp: inner }, w, h);
        if style {
            layer.styles = effects;
        } else {
            layer.effects = effects;
        }
        let white = Uuid::now_v7();
        let mut def = doc.items.iter().find_map(|i| match i {
            ProjectItem::Solid(s) => Some(s.clone()),
            _ => None,
        });
        let def = def.as_mut().unwrap();
        (def.id, def.colour) = (white, LinearColour([1.0; 4]));
        doc.items.push(ProjectItem::Solid(def.clone()));
        lit.kind = LayerKind::Solid { def: white };
        lit.transform.opacity = Property::fixed(0.0);
        doc.comp_mut(comp).unwrap().layers = vec![lit.clone(), layer];
        let mut at = |depth: ColourDepth| -> Vec<u8> {
            doc.colour_depth = depth;
            r.render_rgba(&std::sync::Arc::new(doc.clone()), comp, 10, 1.0)
                .expect("render")
                .0
        };
        let (eight, sixteen) = (at(ColourDepth::Eight), at(ColourDepth::Sixteen));
        let part_lit = sixteen.iter().filter(|v| (9..250).contains(*v)).count();
        assert!(part_lit > 100, "{name} draws {part_lit}");
        let both = eight.iter().zip(&sixteen);
        let far = both.filter(|(a, b)| a.abs_diff(**b) > 8).count();
        assert!(far * 20 <= part_lit, "{name}: {far} of {part_lit}");
    }
}
