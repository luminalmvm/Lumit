use std::sync::Arc;

use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::group::LayerGroup;
use lumit_core::model::{EffectValue, ProjectItem, SolidDef};

#[test]
fn a_shape_smoke_and_camera_keep_a_slowed_groups_time() {
    let by = |line: &str| Property {
        animation: Animation::Expression(line.into()),
        ..Property::zero()
    };
    let ten = Rational::new(10, 1).unwrap();
    let base = |kind| {
        let mut layer =
            lumit_core::edits::base_layer("l".into(), kind, ten, TransformGroup::default());
        layer.switches.three_d = true;
        layer.transform.position_x = by("time * 10.0");
        layer
    };
    let mut cube = base(LayerKind::Mesh {
        shape: Default::default(),
    });
    let mut options = lumit_core::fx::builtins::instantiate("cube_geometry").unwrap();
    let width = options.params.iter_mut().find(|p| p.id == "width").unwrap();
    width.value = EffectValue::Float(by("100.0 + time * 50.0"));
    cube.transform.material.geometry = vec![Some(options)];
    let solid = SolidDef {
        id: Uuid::now_v7(),
        name: "solid".into(),
        colour: LinearColour([1.0; 4]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    };
    let mut gas = base(LayerKind::Solid { def: solid.id });
    gas.effects = vec![lumit_core::fx::builtins::instantiate("smoke").unwrap()];
    let mut ghosts = base(LayerKind::Solid { def: solid.id });
    ghosts.effects = vec![lumit_core::fx::builtins::instantiate("echo").unwrap()];
    let camera = base(LayerKind::Camera {
        zoom: Property::fixed(800.0),
        options: Default::default(),
        solve_link: None,
        correction_base: None,
    });
    let plain = crate::build::render_below_at_tests::comp_with(30, vec![cube, gas, ghosts, camera]);
    let mut slow = plain.clone();
    let key = |secs: i64, value: f64| Keyframe {
        time: Rational::new(secs, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    slow.groups = vec![LayerGroup {
        id: Uuid::now_v7(),
        name: "Slow".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(Property {
            animation: Animation::Keyframed(vec![key(0, 0.0), key(10, 5.0)]),
            ..Property::zero()
        }),
        members: slow.layers.iter().map(|l| l.id).collect(),
        effects: Vec::new(),
    }];
    let shown = |comp: &Composition, t: f64| {
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Solid(solid.clone()));
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        let doc = Arc::new(doc);
        let draws = build_comp_draws(&doc, comp, t, &HashMap::new(), &mut vec![comp.id]);
        let ghosts: Vec<_> = (draws.iter())
            .flat_map(|d| {
                d.flow_below.iter().map(|(offset, _, pose, _)| {
                    let x = pose.map(|pose| (pose.position.0 * 1e6).round());
                    (*offset, x)
                })
            })
            .collect();
        assert!(!ghosts.is_empty());
        let cube = draws.into_iter().find_map(|d| match d.source {
            DrawSource::Model(model) => Some((model.scene.bounds, model.placement)),
            _ => None,
        });
        let smoke = crate::sim::smoke::volumes(&doc, comp, t)[0].look.from_box;
        let (bounds, placement) = cube.unwrap();
        (bounds.max, placement, smoke, ghosts)
    };
    assert_ne!(shown(&plain, 2.0), shown(&plain, 4.0));
    assert_eq!(shown(&slow, 4.0), shown(&plain, 2.0));
}

#[test]
fn a_layer_in_a_slowed_group_sees_the_scene_the_frame_shows() {
    let by = |line: &str| Property {
        animation: Animation::Expression(line.into()),
        ..Property::zero()
    };
    let ten = Rational::new(10, 1).unwrap();
    let base =
        |kind| lumit_core::edits::base_layer("l".into(), kind, ten, TransformGroup::default());
    let solid = SolidDef {
        id: Uuid::now_v7(),
        name: "solid".into(),
        colour: LinearColour([1.0; 4]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    };
    let mut card = base(LayerKind::Solid { def: solid.id });
    card.switches.three_d = true;
    card.transform.orient = lumit_core::orient::Orient::TowardsCamera;
    card.transform.material.diffuse = by("time * 10.0");
    let mut flare = lumit_core::fx::builtins::instantiate("lens_flare").unwrap();
    let source = flare.params.iter_mut().find(|p| p.id == "source_type");
    source.unwrap().value = EffectValue::Choice(2);
    card.effects = vec![flare];
    let mut camera = base(LayerKind::Camera {
        zoom: Property::fixed(800.0),
        options: Default::default(),
        solve_link: None,
        correction_base: None,
    });
    camera.transform.position_x = by("time * 30.0");
    camera.transform.position_z = Property::fixed(-800.0);
    let mut light = base(LayerKind::Light {
        light: Box::default(),
    });
    light.transform.position_x = by("time * 20.0");
    let card_only = [card.id];
    let plain = crate::build::render_below_at_tests::comp_with(30, vec![camera, light, card]);
    let mut inside = base(LayerKind::Solid { def: solid.id });
    inside.switches.three_d = true;
    let inside = crate::build::render_below_at_tests::comp_with(30, vec![inside]);
    let every: Vec<_> = plain.layers.iter().map(|l| l.id).collect();
    let slowed = |from: &Composition, members: &[Uuid]| {
        let key = |secs: i64, value: f64| Keyframe {
            time: Rational::new(secs, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut slow = from.clone();
        slow.groups = vec![LayerGroup {
            id: Uuid::now_v7(),
            name: "Slow".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(Property {
                animation: Animation::Keyframed(vec![key(0, 0.0), key(10, 5.0)]),
                ..Property::zero()
            }),
            members: members.to_vec(),
            effects: Vec::new(),
        }];
        slow
    };
    let card = |comp: &Composition, t: f64| {
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Solid(solid.clone()));
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        doc.items
            .push(ProjectItem::Composition(inside.clone().into()));
        let doc = Arc::new(doc);
        let draws = build_comp_draws(&doc, comp, t, &HashMap::new(), &mut vec![comp.id]);
        draws.into_iter().find(|d| d.layer == card_only[0]).unwrap()
    };
    let shown = |comp: &Composition, t: f64| {
        let d = card(comp, t);
        let scene = (d.lights, d.rotation_y_deg, format!("{:?}", d.fx));
        (scene, d.material.diffuse)
    };
    let (two, four) = (shown(&plain, 2.0), shown(&plain, 4.0));
    assert!(two.0 .0 != four.0 .0 && two.0 .1 != four.0 .1 && two.0 .2 != four.0 .2);
    assert_ne!(two.1, four.1);
    assert_eq!(shown(&slowed(&plain, &every), 4.0), two);
    assert_eq!(shown(&slowed(&plain, &card_only), 4.0), (four.0, two.1));

    let mut echoed = plain.clone();
    echoed.layers[2].effects = vec![lumit_core::fx::builtins::instantiate("echo").unwrap()];
    let ghosts = |comp: &Composition, t: f64| {
        let ghosts = card(comp, t).flow_below;
        let lit = ghosts.into_iter().map(|(offset, draws, ..)| {
            let at = draws.iter().flat_map(|d| &d.lights).map(|l| l.corners[0]);
            (offset, at.collect::<Vec<_>>())
        });
        lit.collect::<Vec<_>>()
    };
    let mut nested = echoed.clone();
    nested.layers[2].kind = LayerKind::Precomp { comp: inside.id };
    nested.layers[2].switches.collapse = true;
    for plain in [&echoed, &nested] {
        let lit = ghosts(plain, 4.0);
        assert!(lit.iter().any(|(_, lit)| !lit.is_empty()));
        assert_eq!(ghosts(&slowed(plain, &card_only), 4.0), lit);
        assert_eq!(ghosts(&slowed(plain, &every), 4.0), ghosts(plain, 2.0));
    }

    echoed.layers.extend((0..17).map(|_| {
        let mut caster = base(LayerKind::Solid { def: solid.id });
        caster.switches.three_d = true;
        caster.transform.material.casts_shadows = lumit_core::model::ShadowMode::On;
        caster.in_point = lumit_core::time::CompTime(Rational::new(3, 1).unwrap());
        caster
    }));
    let sizes = |comp: &Composition| {
        let ghosts = card(comp, 4.0).flow_below;
        let sizes = (ghosts.iter()).flat_map(|(_, draws, ..)| draws);
        sizes.map(|d| d.material.shadow_sides).collect::<Vec<_>>()
    };
    let full = sizes(&echoed);
    assert!(full.iter().any(Option::is_some));
    assert_eq!(sizes(&slowed(&echoed, &card_only)), full);
}
