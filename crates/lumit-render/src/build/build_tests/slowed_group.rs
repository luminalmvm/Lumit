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
                d.flow_below
                    .iter()
                    .map(|(offset, _, pose, _)| (*offset, *pose))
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
