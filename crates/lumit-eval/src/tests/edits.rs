use super::*;

#[test]
fn a_driven_parameter_reaches_the_frame_key() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};

    let set = |inst: &mut lumit_core::model::EffectInstance, id: &str, v: f64| {
        for p in &mut inst.params {
            if p.id == id {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
                return;
            }
        }
        panic!("no parameter {id}");
    };

    let mut blur = lumit_core::fx::builtins::instantiate("blur").unwrap();
    set(&mut blur, "radius", 10.0);
    let blur_id = blur.id;
    let mut wiggle = lumit_core::fx::builtins::instantiate("wiggle").unwrap();
    set(&mut wiggle, "amount", 8.0);
    set(&mut wiggle, "frequency", 3.0);
    let wiggle_id = wiggle.id;

    let wired = LayerGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        out_unwired: false,
        groups: Vec::new(),
        nodes: vec![wiggle.clone()],
        edges: vec![Edge {
            from: OutputRef::Driver {
                node: wiggle_id,
                port: "value".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(blur_id),
                port: "radius".into(),
            },
        }],
        layout: Vec::new(),
        exposed: Vec::new(),
    };

    let layer_with = |graph: LayerGraph| {
        let mut l = text_layer("hello", 0.0, 5.0, 0.0);
        l.effects = vec![blur.clone()];
        l.graph = graph;
        l
    };

    let doc = Document::new();
    let plain = comp_with(vec![layer_with(LayerGraph::default())]);
    let driven = comp_with(vec![layer_with(wired.clone())]);

    assert_ne!(
        key(&doc, &plain, 1.0),
        key(&doc, &driven, 1.0),
        "a wire changes the picture, so it must change the name"
    );

    assert_ne!(
        key(&doc, &driven, 1.0),
        key(&doc, &driven, 1.5),
        "a driven parameter moves with time even when nothing is keyframed"
    );
    assert_eq!(key(&doc, &plain, 1.0), key(&doc, &plain, 1.5));

    let mut louder = wired.clone();
    set(&mut louder.nodes[0], "amount", 20.0);
    assert_ne!(
        key(&doc, &driven, 1.0),
        key(&doc, &comp_with(vec![layer_with(louder)]), 1.0),
    );

    let mut elsewhere = wired.clone();
    elsewhere.edges[0].to = InputRef::Param {
        node: NodeRef::Effect(blur_id),
        port: "mix".into(),
    };
    assert_ne!(
        key(&doc, &driven, 1.0),
        key(&doc, &comp_with(vec![layer_with(elsewhere)]), 1.0),
    );

    let mut moved = wired.clone();
    moved
        .layout
        .push((NodeRef::Driver(wiggle_id), [400.0, 12.0]));
    let mut renamed = layer_with(moved);
    renamed.name = "an entirely different name".into();
    assert_eq!(
        key(&doc, &driven, 1.0),
        key(&doc, &comp_with(vec![renamed]), 1.0),
        "where a node sits on the canvas is not a picture"
    );

    let mut bypassed = wired.clone();
    bypassed.nodes[0].enabled = false;
    let off = comp_with(vec![layer_with(bypassed)]);
    assert_ne!(key(&doc, &driven, 1.0), key(&doc, &off, 1.0));
}

#[test]
fn an_effect_expression_reaches_the_frame_key() {
    use lumit_core::expression::script::Language;
    let doc = Document::new();
    for language in [Language::Rhai, Language::JavaScript] {
        let mut blur = lumit_core::fx::builtins::instantiate("blur").unwrap();
        for p in &mut blur.params {
            if let (true, lumit_core::model::EffectValue::Float(radius)) =
                (p.id == "radius", &mut p.value)
            {
                radius.set_animation(lumit_core::anim::Animation::Expression("time * 10".into()));
                radius.set_expression_language(language);
            }
        }
        let mut layer = text_layer("hello", 0.0, 5.0, 0.0);
        layer.effects = vec![blur];
        let comp = comp_with(vec![layer]);
        assert_ne!(key(&doc, &comp, 1.0), key(&doc, &comp, 1.5), "{language:?}");
    }
}

#[test]
fn identical_content_hashes_identically_across_instances() {
    let doc = Document::new();
    let a = comp_with(vec![text_layer("hello", 0.0, 5.0, 0.0)]);
    let mut b = comp_with(vec![text_layer("hello", 0.0, 5.0, 0.0)]);
    b.name = "entirely different name".into();
    assert_eq!(key(&doc, &a, 1.0), key(&doc, &b, 1.0));
    assert_eq!(key(&doc, &a, 1.0), key(&doc, &a, 1.0));

    let (gdoc, one, ..) = node_graph_doc();
    let mut two = one.clone();
    two.id = Uuid::now_v7();
    two.name = "a copy under another name".into();
    assert_eq!(key(&gdoc, &one, 1.0), key(&gdoc, &two, 1.0));
}

/// Solo changes which layers render, so it must change the key —
/// the RAM/disk frame cache would otherwise replay the pre-solo picture.
/// Gated like visibility, never hashed: soloing every contributing layer
/// draws the same picture, so those keys (and caches) are shared.
#[test]
fn solo_gates_layers_out_of_the_key() {
    let doc = Document::new();
    let mut comp = comp_with(vec![
        text_layer("top", 0.0, 5.0, 0.0),
        text_layer("under", 0.0, 5.0, 0.0),
    ]);
    let both = key(&doc, &comp, 1.0);
    comp.layers[0].switches.solo = true;
    assert_ne!(
        both,
        key(&doc, &comp, 1.0),
        "solo mutes the other layer, so the two-layer key must retire"
    );
    comp.layers[1].switches.solo = true;
    assert_eq!(both, key(&doc, &comp, 1.0));
}

/// **The hidden-parent hole (ALGO_VERSION 2).** A hidden layer draws
/// nothing, so it contributes nothing to the key — but a layer parented to
/// it still follows it. Moving a hidden parent therefore moved the picture
/// while leaving every name alone, and the children served frames from
/// before the move. It is the common case rather than a corner: a Null is
/// the layer a user hides most readily, having nothing to look at.
///
/// Fails without the parent-chain fold in `feed_layer`.
#[test]
fn moving_a_hidden_parent_retires_its_children() {
    let doc = Document::new();
    let mut null = text_layer("null", 0.0, 5.0, 0.0);
    null.kind = LayerKind::Null;
    null.switches.visible = false;
    let mut child = text_layer("child", 0.0, 5.0, 0.0);
    child.parent = Some(null.id);

    let mut comp = comp_with(vec![child, null]);
    let before = key(&doc, &comp, 1.0);
    comp.layers[1].transform.position_x = Property::fixed(400.0);
    assert_ne!(
        before,
        key(&doc, &comp, 1.0),
        "a hidden parent still places its children, so moving it must retire \
         their frames"
    );
    // A 2D parent's leftover tilt places nothing until it goes 3D again.
    comp.layers[1].transform.rotation_x = Property::fixed(60.0);
    let flat = key(&doc, &comp, 1.0);
    comp.layers[1].switches.three_d = true;
    assert_ne!(flat, key(&doc, &comp, 1.0), "the parent's tilt is back");

    let mut grandparent = text_layer("gp", 0.0, 5.0, 0.0);
    grandparent.kind = LayerKind::Null;
    grandparent.switches.visible = false;
    let mut parent = text_layer("p", 0.0, 5.0, 0.0);
    parent.kind = LayerKind::Null;
    parent.switches.visible = false;
    parent.parent = Some(grandparent.id);
    let mut child = text_layer("child", 0.0, 5.0, 0.0);
    child.parent = Some(parent.id);

    let mut chain = comp_with(vec![child, parent, grandparent]);
    let before = key(&doc, &chain, 1.0);
    chain.layers[2].transform.rotation = Property::fixed(30.0);
    assert_ne!(before, key(&doc, &chain, 1.0), "the whole chain is content");
}

/// A layer on a hidden solved camera moves with the solve, which the
/// document doesn't hold, so the solve has to be in its name or every
/// frame of it is served from the first.
#[test]
fn a_layer_on_a_hidden_solved_camera_is_named_by_the_solve() {
    use lumit_core::track::{CameraSolveStore, SolvedRange};
    use lumit_core::{camera_options::CameraOptions, model::CameraPose};
    struct Drifting;
    impl CameraSolveStore for Drifting {
        fn solved_range(&self, _media: Uuid, _at: f64) -> Option<SolvedRange> {
            Some(SolvedRange {
                fps: 30.0,
                first_frame: 0,
                last_frame: 299,
            })
        }
        fn solved_pose(&self, _media: Uuid, frame: i64) -> Option<CameraPose> {
            Some(CameraPose {
                zoom: 1000.0,
                position: (frame as f64, 0.0, -1000.0),
                rotation_deg: (0.0, 0.0, 0.0),
                dof: None,
            })
        }
    }
    struct Solved;
    impl SourceStamper for Solved {
        fn stamp(&self, item: Uuid, lt: f64, _native: bool) -> Option<(String, u64)> {
            StubStamper.stamp(item, lt, false)
        }
        fn solves(&self) -> Option<&dyn CameraSolveStore> {
            Some(&Drifting)
        }
    }

    let doc = Arc::new(Document::new());
    let mut plate = text_layer("plate", 0.0, 10.0, 0.0);
    plate.kind = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    plate.switches.visible = false;
    let mut camera = text_layer("camera", 0.0, 10.0, 0.0);
    camera.kind = LayerKind::Camera {
        zoom: Property::fixed(1000.0),
        solve_link: Some(plate.id),
        correction_base: None,
        options: Box::new(CameraOptions::fresh(1000.0, (0.0, 0.0, 0.0))),
    };
    camera.switches.visible = false;
    let mut child = text_layer("child", 0.0, 10.0, 0.0);
    child.switches.three_d = true;
    child.parent = Some(camera.id);
    let comp = comp_with(vec![child, camera, plate]);
    let at = |t: f64, stamper: &dyn SourceStamper| {
        comp_frame_key(&doc, &comp, t, Quality::default(), stamper).unwrap()
    };
    assert_eq!(at(1.0, &StubStamper), at(2.0, &StubStamper));
    assert_ne!(at(1.0, &Solved), at(2.0, &Solved));
}

#[test]
fn content_edits_change_the_key() {
    let mut doc = Document::new();
    let def_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def_id,
        name: "s".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    }));
    let mut solid = text_layer("x", 0.0, 5.0, 0.0);
    solid.kind = LayerKind::Solid { def: def_id };
    let comp = comp_with(vec![solid]);
    let base = key(&doc, &comp, 1.0);

    let mut doc2 = doc.clone();
    if let Some(ProjectItem::Solid(s)) = doc2.item_mut(def_id) {
        s.colour = LinearColour([0.5, 0.5, 0.5, 1.0]);
    }
    assert_ne!(base, key(&doc2, &comp, 1.0));

    let mut c2 = comp.clone();
    c2.layers[0].blend = lumit_core::model::BlendMode::Screen;
    assert_ne!(base, key(&doc, &c2, 1.0));

    let mut c3 = comp.clone();
    c3.layers[0].switches.three_d = true;
    assert_ne!(base, key(&doc, &c3, 1.0));

    // A camera layer above (the pose hashes even while every layer is
    // still 2D — flat vs cam is a content distinction).
    let mut c4 = comp.clone();
    c4.layers.insert(
        0,
        Layer {
            kind: LayerKind::Camera {
                zoom: Property::fixed(1000.0),
                solve_link: None,
                correction_base: None,
                options: Default::default(),
            },
            ..text_layer("", 0.0, 5.0, 0.0)
        },
    );
    assert_ne!(base, key(&doc, &c4, 1.0));

    let mut c5 = comp.clone();
    c5.layers[0]
        .masks
        .push(lumit_core::mask::Mask::rectangle(0.0, 0.0, 10.0, 10.0));
    assert_ne!(base, key(&doc, &c5, 1.0));

    let half = comp_frame_key(
        &Arc::new(doc.clone()),
        &comp,
        1.0,
        Quality { divisor: 2 },
        &StubStamper,
    );
    assert_ne!(Some(base), half);
}

/// **An animated mask path must rename the frame it moves in.** The key
/// carries no time of its own, and a keyframed mask serialises identically
/// at every frame — so without the evaluated path in the hash, playback
/// would show the mask frozen at whichever frame rendered first. The static
/// mask beside it is the control: its key must not move with time, or every
/// frame every existing project banked is retired.
#[test]
fn an_animated_mask_path_keys_the_frame_it_moves_in() {
    use lumit_core::{
        anim::SideInterp,
        mask::{Mask, PathKeyframe},
    };

    let doc = Document::new();
    let mut still = text_layer("m", 0.0, 10.0, 0.0);
    still.masks.push(Mask::rectangle(0.0, 0.0, 10.0, 10.0));
    let static_comp = comp_with(vec![still.clone()]);
    assert_eq!(
        key(&doc, &static_comp, 0.0),
        key(&doc, &static_comp, 1.0),
        "a static mask is the same picture at every time"
    );
    let mut painted = still.clone();
    painted.masks[0].colour = Some([1, 2, 3]);
    assert_eq!(
        key(&doc, &static_comp, 0.0),
        key(&doc, &comp_with(vec![painted]), 0.0),
        "an outline's colour is not in the picture"
    );

    let mut moving = still.clone();
    let start = Mask::rectangle(0.0, 0.0, 10.0, 10.0).path;
    let end = Mask::rectangle(40.0, 0.0, 10.0, 10.0).path;
    moving.masks[0].path_keys = vec![
        PathKeyframe {
            time: Rational::new(0, 1).unwrap(),
            path: start,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        },
        PathKeyframe {
            time: Rational::new(2, 1).unwrap(),
            path: end,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        },
    ];
    let animated = comp_with(vec![moving.clone()]);
    assert_ne!(key(&doc, &animated, 0.0), key(&doc, &animated, 1.0));
    assert_ne!(key(&doc, &animated, 1.0), key(&doc, &animated, 1.5));
    assert_eq!(key(&doc, &animated, 3.0), key(&doc, &animated, 4.0));

    let mut shifted = moving;
    shifted.start_offset = secs(1.0);
    let moved = comp_with(vec![shifted]);
    assert_eq!(key(&doc, &animated, 0.5), key(&doc, &moved, 1.5));
}

#[test]
fn a_keyed_shape_keys_the_frame_it_moves_in() {
    use lumit_core::shape::modifier::{Deform, ModifierKind, ShapeEntry, ShapeModifier, Twist};
    use lumit_core::shape::ShapeItem;
    let doc = Document::new();
    let shape = |item: ShapeItem, kind: Option<ModifierKind>| {
        let mut layer = text_layer("s", 0.0, 10.0, 0.0);
        let mut contents = vec![ShapeEntry::Item(item)];
        contents.extend(kind.map(|kind| {
            ShapeEntry::Modifier(ShapeModifier {
                id: Uuid::now_v7(),
                name: kind.label().into(),
                kind,
                hidden: false,
                own: false,
            })
        }));
        layer.kind = LayerKind::Shape { contents };
        comp_with(vec![layer])
    };
    let item = ShapeItem::filled(
        "e",
        lumit_core::mask::Mask::ellipse(50.0, 50.0, 40.0, 30.0).path,
        LinearColour([1.0, 1.0, 1.0, 1.0]),
    );
    let still = shape(item.clone(), None);
    assert_eq!(key(&doc, &still, 0.0), key(&doc, &still, 1.0));
    let mut shared = doc.clone();
    shared
        .items
        .push(ProjectItem::Composition(still.clone().into()));
    let shared = Arc::new(shared);
    let named =
        |comp, t| comp_frame_key(&shared, comp, t, Quality::default(), &StubStamper).unwrap();
    let owned = shared.comp(still.id).unwrap();
    assert_eq!(named(owned, 0.0), key(&doc, &still, 0.0));
    assert_eq!(named(owned, 1.0), named(&still, 1.0));
    let mut edited = still.clone();
    if let LayerKind::Shape { contents } = &mut edited.layers[0].kind {
        if let ShapeEntry::Item(art) = &mut contents[0] {
            art.opacity = Property::fixed(55.0);
        }
    }
    assert_ne!(named(owned, 1.0), named(&edited, 1.0));

    let keyed = linear_retime(&[(0.0, 0.0), (2.0, 540.0)]);
    let twisted = shape(
        item.clone(),
        Some(ModifierKind::Twist(Twist {
            angle: keyed.clone(),
            rotation: Property::zero(),
            axis: Property::zero(),
            centre_x: Property::fixed(50.0),
            centre_y: Property::fixed(50.0),
            extra: serde_json::Map::new(),
        })),
    );
    assert_ne!(key(&doc, &twisted, 0.0), key(&doc, &twisted, 1.0));

    let deformed = shape(
        item,
        Some(ModifierKind::Deform(Deform {
            mode: 0,
            amount: keyed,
            scale: Property::fixed(20.0),
            evolution: Property::zero(),
            seed: Property::zero(),
            detail: Property::fixed(4.0),
            extra: serde_json::Map::new(),
        })),
    );
    assert_ne!(key(&doc, &deformed, 0.0), key(&doc, &deformed, 1.0));
}

#[test]
fn the_frame_key_changes_with_the_source_and_not_with_where_it_came_from() {
    use lumit_core::model::EffectInstance;
    let doc = Document::new();
    let plain = comp_with(vec![text_layer("fx", 0.0, 10.0, 0.0)]);

    let shader = |source: &str, origin: Option<&str>| {
        let mut inst: EffectInstance =
            lumit_core::fx::builtins::instantiate("custom_shader").expect("the effect exists");
        let mut block = serde_json::Map::new();
        block.insert("language".into(), "wgsl".into());
        block.insert("source".into(), source.into());
        if let Some(path) = origin {
            block.insert("origin".into(), path.into());
        }
        inst.extra
            .insert("shader".into(), serde_json::Value::Object(block));
        inst
    };
    let one = "fn shade(uv: vec2<f32>) -> vec4<f32> { return lumit_sample(uv); }";
    let two = "fn shade(uv: vec2<f32>) -> vec4<f32> { return lumit_sample(uv) * 2.0; }";

    let mut with_shader = plain.clone();
    with_shader.layers[0].effects.push(shader(one, None));
    let base = key(&doc, &with_shader, 1.0);

    let mut edited = plain.clone();
    edited.layers[0].effects.push(shader(two, None));
    assert_ne!(
        base,
        key(&doc, &edited, 1.0),
        "editing a shader must rename every frame it draws"
    );

    let mut travelled = plain.clone();
    travelled.layers[0]
        .effects
        .push(shader(one, Some("C:/somewhere/warp.wgsl")));
    assert_eq!(
        base,
        key(&doc, &travelled, 1.0),
        "the origin path moves no pixel"
    );

    let mut empty = plain.clone();
    empty.layers[0]
        .effects
        .push(lumit_core::fx::builtins::instantiate("custom_shader").expect("the effect exists"));
    assert_ne!(base, key(&doc, &empty, 1.0));
}
