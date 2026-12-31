use super::*;
use crate::api::grade_solve::{node_input_picture, StackCut};
use crate::api::template::{BridgeRowKind, BridgeRowRef};
use lumit_core::anim::Animation;
use lumit_core::ops::Op;

#[test]
fn a_moving_point_shape_or_mask_row_is_held_in_the_panel() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = add_comp(&project, "Title");
    let item = shape_item("Rectangle", 0.0, 0.0, 50.0);
    let layer = comp
        .add_shape_layer("Art".into(), vec![item.clone()])
        .expect("shape");
    let moving = || {
        let mut p = lumit_core::anim::Property::fixed(0.0);
        p.set_animation(Animation::Expression("time * 10".into()));
        p
    };
    let mask = lumit_core::mask::Mask {
        feather: moving(),
        ..lumit_core::mask::Mask::ellipse(0.0, 0.0, 10.0, 10.0)
    };
    let mut fx = lumit_core::fx::builtins::instantiate("sprite_flare").expect("built in");
    for p in &mut fx.params {
        if p.id == "centre_y" {
            p.value = lumit_core::model::EffectValue::Float(moving());
        }
    }
    let (mask_id, fx_id) = (mask.id, fx.id);
    let (comp_id, layer_id) = (layer.comp_id, layer.layer_id);
    layer
        .commit(Op::Batch {
            ops: vec![
                Op::SetLayerMasks {
                    comp: comp_id,
                    layer: layer_id,
                    masks: vec![mask],
                },
                Op::SetLayerEffects {
                    comp: comp_id,
                    layer: layer_id,
                    effects: vec![fx],
                },
            ],
        })
        .expect("set up");
    let contents = with_first_item(layer.get_shape_contents().expect("contents"), |item| {
        item.opacity = BridgeScalar::Expression(
            "time".into(),
            crate::api::effect::BridgeExpressionLanguage::Rhai,
            None,
        );
    });
    layer.set_shape_contents(contents, None).expect("set");

    let row = |kind, owner, across: Option<&str>, down: Option<&str>| BridgeRowRef {
        kind,
        layer: layer_id,
        props: Vec::new(),
        owner: Some(owner),
        param: across.map(str::to_owned),
        param_y: down.map(str::to_owned),
        label: "Row".into(),
    };
    let made = comp
        .add_controls(vec![
            row(BridgeRowKind::MaskFeather, mask_id, None, None),
            row(
                BridgeRowKind::ParamPoint,
                fx_id,
                Some("centre_x"),
                Some("centre_y"),
            ),
            row(BridgeRowKind::ShapeOpacity, item.id, None, None),
            row(BridgeRowKind::MaskOpacity, mask_id, None, None),
            row(BridgeRowKind::ShapeStrokeWidth, item.id, None, None),
        ])
        .expect("added");
    assert_eq!(made.len(), 5);
    let held: Vec<bool> = comp
        .get_template()
        .expect("read")
        .expect("a template")
        .controls
        .iter()
        .map(|c| c.animated)
        .collect();
    assert_eq!(held, [true, true, true, false, false]);
}

#[test]
fn the_picture_into_a_grade_leaves_out_what_comes_after_it() {
    let _solves = track_store_test();
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = add_comp(&project, "Scene");
    comp.add_solid_layer(None).expect("a matte");
    let shot = comp.add_solid_layer(None).expect("a shot");
    let matte = comp
        .get_layers()
        .expect("layers")
        .into_iter()
        .find(|l| l.layer_id != shot.layer_id)
        .expect("the matte");
    let fx = |name: &str| lumit_core::fx::builtins::instantiate(name).expect("built in");
    let (comp_id, layer) = (shot.comp_id, shot.layer_id);
    let node = fx("correction");
    let node_id = node.id;
    shot.commit(Op::SetLayerEffects {
        comp: comp_id,
        layer,
        effects: vec![node],
    })
    .expect("graded");
    let picture = || {
        let doc = comp.document().expect("document");
        node_input_picture(&doc, comp_id, layer, None, 0, StackCut::Before(node_id), 64)
            .ok()
            .map(|p| p.rgba)
    };
    let Some(before) = picture() else {
        eprintln!("no graphics adapter; skipping");
        return;
    };
    assert!(before.iter().any(|v| *v != 0.0));

    let group = lumit_core::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Grade".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: vec![layer],
        effects: vec![fx("invert")],
    };
    shot.commit(Op::Batch {
        ops: vec![
            Op::GroupLayers {
                comp: comp_id,
                index: 0,
                group: Box::new(group),
            },
            Op::SetLayerMatte {
                comp: comp_id,
                layer,
                matte: Some(lumit_core::model::MatteRef {
                    layer: matte.layer_id,
                    channel: lumit_core::model::MatteChannel::Alpha,
                    inverted: true,
                    source: Default::default(),
                }),
            },
        ],
    })
    .expect("grouped");
    assert_eq!(picture().expect("drawn"), before);
}

#[test]
fn a_picture_the_card_ran_out_on_is_drawn_whole_before_it_is_used() {
    lumit_render::drawing_thread::within(draws_again_when_starved).expect("drawn");
}

fn draws_again_when_starved() {
    let _solves = track_store_test();
    if crate::render::with_ready(|_| ()).is_none() {
        lumit_gpu::no_adapter();
        return;
    }
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let shot = |blue: f32| {
        let comp = add_comp(&project, "Scene");
        let layer = comp.add_solid_layer(None).expect("a shot");
        let lumit_core::model::LayerKind::Solid { def } = layer.item().expect("layer").kind else {
            panic!("a solid");
        };
        let fx = lumit_core::fx::builtins::instantiate("correction").expect("built in");
        let effect = fx.id;
        let look = Op::SetSolidDef {
            def,
            name: "Shot".into(),
            colour: lumit_core::model::LinearColour([0.0, 1.0, blue, 1.0]),
            width: 1920,
            height: 1080,
        };
        let grade = Op::SetLayerEffects {
            comp: layer.comp_id,
            layer: layer.layer_id,
            effects: vec![fx],
        };
        layer
            .commit(Op::Batch {
                ops: vec![look, grade],
            })
            .expect("graded");
        lumit_gpu::test_support::starve_frames(1);
        (comp.document().expect("document"), layer, effect)
    };

    let (doc, layer, _) = shot(0.11);
    let (still, ..) = crate::render::thumbnail(&doc, layer.comp_id, 0, 0.1).expect("a still");
    assert_eq!(still[1], 255, "a still");

    let (doc, layer, effect) = shot(0.12);
    let (comp, cut) = (layer.comp_id, StackCut::Before(effect));
    let graded = node_input_picture(&doc, comp, layer.layer_id, None, 0, cut, 64);
    assert!(graded.expect("a picture").rgba[1] > 0.99, "a grade");

    let (_, layer, effect) = shot(0.13);
    let (noise, ..) = crate::api::denoise::effect_input(&layer, effect, 0).expect("a picture");
    assert!(noise[1] > 0.99, "learned noise");
    lumit_gpu::test_support::starve_frames(0);
}

#[test]
fn a_stopped_save_to_the_library_leaves_no_file() {
    use crate::api::template::media_library::LibrarySave;
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = add_comp(&project, "Title");
    let layer = comp.add_solid_layer(None).expect("solid");
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("Title.lumt");
    let save = LibrarySave::new();
    save.cancel();
    let run = |save: &LibrarySave| {
        let path = path.to_string_lossy().into_owned();
        let layers = vec![layer.id()];
        save.save(
            &comp,
            path,
            "Title".into(),
            Vec::new(),
            layers,
            false,
            false,
            None,
        )
        .expect("answered")
    };
    assert!(run(&save).is_none());
    assert_eq!(std::fs::read_dir(dir.path()).expect("folder").count(), 0);
    assert!(run(&LibrarySave::new()).is_some());
    assert!(path.exists());
}
