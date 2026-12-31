use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::expression::script::Language;
use lumit_core::group::order::GroupOrder;
use lumit_core::model::{Composition, Document, TransformProp};
use lumit_core::ops::apply;
use lumit_core::time::FrameRate;

fn rat(n: i64, d: i64) -> Rational {
    Rational::new(n, d).unwrap()
}

fn run(doc: &mut Document, ops: &[Op]) {
    for op in ops {
        apply(doc, op).unwrap();
    }
}

fn add_comp(doc: &mut Document, settings: CompSettings) -> Uuid {
    let (id, ops) = new_comp_ops(doc, settings, None);
    run(doc, &ops);
    id
}

fn comp(doc: &Document, id: Uuid) -> &Composition {
    doc.comp(id).unwrap()
}

fn value(p: &Property) -> f64 {
    p.value_at(0.0)
}

fn key(n: i64) -> Keyframe {
    Keyframe {
        time: rat(n, 1),
        value: n as f64,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    }
}

#[test]
fn a_fresh_camera_frames_the_comp() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let camera = fresh_camera(comp(&doc, c), "Camera".into(), None);
    let zoom = lumit_core::camera::default_zoom(1920.0);
    assert_eq!(camera.label, 5);
    let t = &camera.transform;
    assert_eq!(
        [
            value(&t.position_x),
            value(&t.position_y),
            value(&t.position_z)
        ],
        [960.0, 540.0, -zoom]
    );
    assert_eq!(value(camera.prop(TransformProp::Zoom).unwrap()), zoom);
}

#[test]
fn a_centred_transform_pivots_about_the_content_middle() {
    let t = centred_transform(400.0, 200.0, 1920, 1080);
    assert_eq!(
        [&t.anchor_x, &t.anchor_y, &t.position_x, &t.position_y].map(value),
        [200.0, 100.0, 960.0, 540.0]
    );
}

#[test]
fn a_newcomer_joins_a_solo_only_when_it_would_show() {
    let layer = |kind: LayerKind, audio_only: bool, solo: bool| {
        let mut l = base_layer("L".into(), kind, rat(1, 1), TransformGroup::default());
        l.audio_only = audio_only;
        l.switches.solo = solo;
        l
    };
    let item = Uuid::now_v7();
    let picture = [layer(LayerKind::Footage { item }, false, true)];
    let sound = [layer(LayerKind::Footage { item }, true, true)];
    let cases = [
        (LayerKind::Solid { def: item }, false, &picture, true),
        (LayerKind::Null, false, &picture, false),
        (LayerKind::Solid { def: item }, false, &sound, false),
        (LayerKind::Footage { item }, true, &sound, true),
        (LayerKind::Footage { item }, true, &picture, false),
    ];
    for (kind, audio_only, existing, soloed) in cases {
        let mut new = layer(kind, audio_only, false);
        solo_on_arrival(&mut new, existing.iter());
        assert_eq!(new.switches.solo, soloed, "{:?}", new.kind);
    }
}

#[test]
fn new_solids_and_nulls_are_comp_sized_and_filed() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());

    let null = null_layer(comp(&doc, c));
    assert_eq!((null.label, null.out_point.0), (8, rat(30, 1)));
    let t = &null.transform;
    assert_eq!(
        [&t.anchor_x, &t.position_x, &t.position_y].map(value),
        [0.0, 960.0, 540.0]
    );

    let (first, ops) = white_solid_layer(&doc, comp(&doc, c));
    assert_eq!(
        ops.len(),
        4,
        "the Solids folder is made with the first solid"
    );
    run(&mut doc, &ops);
    let (second, ops) = white_solid_layer(&doc, comp(&doc, c));
    assert_eq!(ops.len(), 2, "and found again for the second");
    run(&mut doc, &ops);

    assert_eq!(
        (first.name.as_str(), second.name.as_str()),
        ("White solid 1", "White solid 2")
    );
    assert_eq!(first.label, 2);
    assert_eq!(value(&first.transform.anchor_x), 960.0);
    let defs: Vec<Uuid> = [&first, &second]
        .map(|l| match l.kind {
            LayerKind::Solid { def } => def,
            _ => panic!("not a solid"),
        })
        .to_vec();
    for def in &defs {
        let solid = doc.items.iter().find_map(|i| match i {
            ProjectItem::Solid(s) if s.id == *def => Some(s),
            _ => None,
        });
        let solid = solid.unwrap();
        assert_eq!(
            (solid.width, solid.height, solid.colour.0),
            (1920, 1080, [1.0; 4])
        );
    }
    let folder = doc.folder(doc.auto_folders.solids.unwrap()).unwrap();
    assert_eq!((folder.name.as_str(), &folder.children), ("Solids", &defs));

    doc.auto_folders.solids = Some(Uuid::now_v7());
    let (id, ops) = ensure_auto_folder_ops(&doc, AutoFolderKind::Solids);
    run(&mut doc, &ops);
    assert_eq!(doc.auto_folders.solids, Some(id));
    assert!(doc.folder(id).unwrap().children.is_empty());
    let op = file_into_folder_op(&doc, id, defs[0]);
    run(&mut doc, &[op]);
    assert_eq!(doc.folder(id).unwrap().children, vec![defs[0]]);
}

#[test]
fn new_comps_are_named_clamped_and_filed() {
    let mut doc = Document::new();
    let first = add_comp(
        &mut doc,
        CompSettings {
            width: 4,
            height: 99_999,
            motion_blur_samples: 0,
            ..CompSettings::default()
        },
    );
    let named = add_comp(
        &mut doc,
        CompSettings {
            name: "Titles".into(),
            ..CompSettings::default()
        },
    );
    let third = add_comp(&mut doc, CompSettings::default());
    let (graph, ops) = new_comp_ops(
        &doc,
        CompSettings::default(),
        Some(lumit_core::comp_graph::CompGraph::new_with_output()),
    );
    run(&mut doc, &ops);

    let c = comp(&doc, first);
    assert_eq!((c.name.as_str(), c.width, c.height), ("Comp 1", 16, 16384));
    assert_eq!(c.motion_blur.samples, 1);
    assert_eq!(comp(&doc, named).name, "Titles");
    assert_eq!(comp(&doc, third).name, "Comp 3");
    assert_eq!(comp(&doc, graph).name, "Node graph 1");
    assert_eq!(next_comp_name(&doc, false), "Comp 4");

    let folder = doc.folder(doc.auto_folders.compositions.unwrap()).unwrap();
    assert_eq!(folder.children, vec![first, named, third, graph]);

    let defaults = CompSettings::default();
    assert_eq!((defaults.width, defaults.height), (1920, 1080));
    assert_eq!(defaults.frame_rate, FrameRate::new(60, 1).unwrap());
    assert_eq!(defaults.duration.0, rat(30, 1));
}

#[test]
fn a_comp_is_at_least_one_frame_long() {
    let rate = FrameRate::new(25, 1).unwrap();
    assert_eq!(comp_duration(rate, Rational::ZERO).unwrap().0, rat(1, 25));
    assert_eq!(comp_duration(rate, rat(2, 1)).unwrap().0, rat(2, 1));
}

#[test]
fn new_settings_crop_about_the_centre() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let null = null_layer(comp(&doc, c));
    let null_id = null.id;
    doc.comp_mut(c).unwrap().layers.push(null);
    doc.comp_mut(c).unwrap().motion_blur.enabled = true;
    let settings = |width, height| CompSettings {
        name: "Comp 1".into(),
        width,
        height,
        ..CompSettings::default()
    };

    assert_eq!(
        comp_settings_ops(comp(&doc, c), settings(1920, 1080)).len(),
        1
    );

    let ops = comp_settings_ops(comp(&doc, c), settings(4, 99_999));
    assert!(matches!(
        ops[1],
        Op::CropCompToRegion { x, y, width: 16, height: 16384, .. }
            if x == 952.0 && y == -7652.0
    ));

    let ops = comp_settings_ops(
        comp(&doc, c),
        CompSettings {
            name: "Smaller".into(),
            shutter_angle: 90.0,
            motion_blur_samples: 0,
            ..settings(1280, 720)
        },
    );
    assert!(matches!(
        ops[0],
        Op::SetCompSettings {
            width: 1920,
            height: 1080,
            ..
        }
    ));
    assert_eq!(ops.len(), 3);
    run(&mut doc, &ops);

    let c = comp(&doc, c);
    assert_eq!((c.name.as_str(), c.width, c.height), ("Smaller", 1280, 720));
    let t = &c.layers.iter().find(|l| l.id == null_id).unwrap().transform;
    assert_eq!([&t.position_x, &t.position_y].map(value), [640.0, 360.0]);
    let blur = c.motion_blur;
    assert_eq!(
        (blur.enabled, blur.shutter_angle, blur.samples),
        (true, 90.0, 1)
    );
}

#[test]
fn keys_move_onto_the_layer_clock_in_order() {
    let moved = key_on_layer_clock(key(3), rat(1, 1)).unwrap();
    assert_eq!((moved.time, moved.value), (rat(2, 1), 3.0));
    let far = Keyframe {
        time: rat(-i64::MAX, 1),
        ..key(0)
    };
    assert!(key_on_layer_clock(far, rat(2, 1)).is_none());

    assert!(keyframed(Vec::new()).is_none());
    assert!(keyframed(vec![key(1), key(1)]).is_none());
    assert!(keyframed(vec![key(2), key(1)]).is_none());
    assert!(matches!(
        keyframed(vec![key(0), key(1)]),
        Some(Animation::Keyframed(keys)) if keys.len() == 2
    ));
}

#[test]
fn transform_ops_carry_the_expression_note() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let null = null_layer(comp(&doc, c));
    let id = null.id;
    doc.comp_mut(c).unwrap().layers.push(null);
    let current = |doc: &Document| {
        comp(doc, c)
            .layers
            .iter()
            .find(|l| l.id == id)
            .unwrap()
            .clone()
    };
    let px = TransformProp::PositionX;

    let ops = transform_ops(c, &current(&doc), px, Animation::Static(5.0), None);
    assert_eq!(ops.len(), 1);
    run(&mut doc, &ops);

    let expr = |s: &str| Animation::Expression(s.into());
    let ops = transform_ops(
        c,
        &current(&doc),
        px,
        expr("value + 1"),
        Some(Language::JavaScript),
    );
    assert!(matches!(
        &ops[1],
        Op::SetTransformExpressionSlot { slot: Some(_), .. }
    ));
    run(&mut doc, &ops);
    let held = current(&doc).prop(px).unwrap().clone();
    assert_eq!(held.expression_language(), Language::JavaScript);
    assert_eq!(held.animation, expr("value + 1"));

    assert_eq!(
        transform_ops(c, &current(&doc), px, expr("value + 2"), None).len(),
        1
    );
    let ops = transform_ops(c, &current(&doc), px, Animation::Static(3.0), None);
    assert!(matches!(
        &ops[1],
        Op::SetTransformExpressionSlot { slot: None, .. }
    ));

    assert_eq!(
        transform_ops(c, &current(&doc), TransformProp::Zoom, expr("1"), None).len(),
        1
    );
}

fn layer(name: &str, kind: LayerKind) -> Layer {
    base_layer(name.into(), kind, rat(1, 1), TransformGroup::default())
}

fn named(name: &str) -> Layer {
    layer(name, LayerKind::Null)
}

#[test]
fn link_copies_keep_parents_and_mattes_across_the_cut() {
    let rig = named("rig");
    let mut arm = named("arm");
    arm.parent = Some(rig.id);
    let mut driver = crate::fx::builtins::instantiate(crate::comp_graph::NODE_GRAPH).unwrap();
    driver.params.push(crate::model::EffectParam {
        id: "target".into(),
        value: crate::model::EffectValue::Layer(Some(rig.id)),
        seed_keys: None,
        extra: Default::default(),
    });
    arm.effects.push(driver);
    let mut hand = named("hand");
    hand.parent = Some(arm.id);
    let mut shadow = named("shadow");
    shadow.matte = Some(lumit_core::model::MatteRef {
        layer: hand.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    });
    let layers = [rig.clone(), arm.clone(), hand.clone(), shadow];

    assert!(link_copies(&layers, &[]).is_empty());
    let copies = link_copies(&layers, &[hand.id]);

    assert_eq!(copies.inside.len(), 2);
    let arm_copy = copies.inside.iter().find(|l| l.name == "arm").unwrap();
    assert_eq!(copies.inside_ids[&arm.id], arm_copy.id);
    assert_eq!(arm_copy.parent, Some(copies.inside_ids[&rig.id]));
    assert_eq!(arm_copy.effects[0].layer_ref("target"), arm_copy.parent);
    assert!(copies
        .inside
        .iter()
        .all(|l| !l.switches.visible && !l.switches.audible));

    assert_eq!(copies.outside.len(), 1);
    assert_eq!(copies.outside[0].parent, Some(arm.id));
    assert_eq!(copies.outside_ids[&hand.id], copies.outside[0].id);
}

#[test]
fn a_copy_left_as_a_matte_keeps_its_own_matte() {
    let matted = |name: &str, by: &Layer| Layer {
        matte: Some(lumit_core::model::MatteRef {
            layer: by.id,
            channel: lumit_core::model::MatteChannel::Luma,
            inverted: true,
            source: Default::default(),
        }),
        ..named(name)
    };
    let grey = named("grey");
    let white = matted("white", &grey);
    let red = matted("red", &white);
    let layers = [red.clone(), white.clone(), grey.clone()];

    let one = link_copies(&layers, &[white.id]);
    assert_eq!(one.outside.len(), 1);
    assert_eq!(one.outside[0].matte, white.matte);

    let both = link_copies(&layers, &[white.id, grey.id]);
    let grey_copy = both.outside_ids[&grey.id];
    let white_copy = (both.outside.iter()).find(|l| l.name == "white").unwrap();
    let matte = white_copy.matte.unwrap();
    assert_eq!((matte.layer, matte.inverted), (grey_copy, true));

    let alone = link_copies(&layers, &[red.id]);
    let white_copy = (alone.inside.iter()).find(|l| l.name == "white").unwrap();
    assert_eq!(white_copy.matte.unwrap().layer, alone.inside_ids[&grey.id]);
}

#[test]
fn text_packed_without_its_attributes_keeps_the_path_it_runs_along() {
    use lumit_core::mask::{Mask, MaskMode};
    let mut doc = Document::new();
    let id = add_comp(&mut doc, CompSettings::default());
    let (line, crop) = (
        Mask::rectangle(0.0, 0.0, 50.0, 50.0),
        Mask::rectangle(0.0, 0.0, 9.0, 9.0),
    );
    let words = lumit_core::model::TextDocument {
        text: "m".into(),
        expression: None,
        keys: None,
        number: None,
        size: 12.0,
        fill: LinearColour([1.0; 4]),
        path: Some(line.id),
        path_offset: Property::zero(),
        animators: Vec::new(),
        style: Default::default(),
        paragraph: Default::default(),
        captions: None,
        extra: serde_json::Map::new(),
    };
    let mut title = layer("title", LayerKind::Text { document: words });
    title.masks = vec![line.clone(), crop];
    let asked = Precompose {
        layers: &[title.id],
        name: String::new(),
        leave_attributes: true,
        adjust_duration: false,
        group: None,
        keep_group: true,
        source_length: &no_length,
        source_size: &|_| None,
    };
    doc.comp_mut(id).unwrap().layers = vec![title.clone()];
    let (ops, pre) = precompose_ops(&doc, comp(&doc, id), asked).unwrap();
    run(&mut doc, &ops);
    let placed = comp(&doc, id).layers.iter().find(|l| l.id == pre).unwrap();
    let LayerKind::Precomp { comp: inner } = placed.kind else {
        panic!("a Precomp layer");
    };
    let inside = &comp(&doc, inner).layers[0].masks;
    assert_eq!(inside.len(), 1);
    assert_eq!((inside[0].id, inside[0].mode), (line.id, MaskMode::None));
}

#[test]
fn a_packed_title_lets_go_of_the_sound_it_ducked_behind() {
    let mut doc = Document::new();
    let id = add_comp(&mut doc, CompSettings::default());
    let voice = spanned("voice", 0, 4);
    let words = lumit_core::model::TextDocument {
        text: "m".into(),
        expression: None,
        keys: None,
        number: None,
        size: 12.0,
        fill: LinearColour([1.0; 4]),
        path: None,
        path_offset: Property::zero(),
        animators: Vec::new(),
        style: Default::default(),
        paragraph: Default::default(),
        captions: None,
        extra: serde_json::Map::new(),
    };
    let mut title = layer("title", LayerKind::Text { document: words });
    title.duck = Some(lumit_core::mixer::Duck::behind(voice.id));
    let asked = Precompose {
        layers: &[title.id],
        name: String::new(),
        leave_attributes: false,
        adjust_duration: false,
        group: None,
        keep_group: true,
        source_length: &no_length,
        source_size: &|_| None,
    };
    doc.comp_mut(id).unwrap().layers = vec![title.clone(), voice];
    let (ops, pre) = precompose_ops(&doc, comp(&doc, id), asked).unwrap();
    run(&mut doc, &ops);
    let placed = comp(&doc, id).layers.iter().find(|l| l.id == pre).unwrap();
    let LayerKind::Precomp { comp: inner } = placed.kind else {
        panic!("a Precomp layer");
    };
    assert!(comp(&doc, inner).layers[0].duck.is_none());
}

#[test]
fn a_text_layers_target_follows_it_across_the_cut() {
    use lumit_core::text::{selector::SelectorKind, TextAnimator};
    let mut doc = Document::new();
    let id = add_comp(&mut doc, CompSettings::default());
    let hand = named("hand");
    let mut animator = TextAnimator::new("Near");
    animator.selector.kind = SelectorKind::Proximity;
    animator.selector.target = Some(hand.id);
    let words = lumit_core::model::TextDocument {
        text: "m".into(),
        expression: None,
        keys: None,
        number: None,
        size: 12.0,
        fill: LinearColour([1.0; 4]),
        path: None,
        path_offset: Property::zero(),
        animators: vec![animator],
        style: Default::default(),
        paragraph: Default::default(),
        captions: None,
        extra: serde_json::Map::new(),
    };
    let title = layer("title", LayerKind::Text { document: words });
    let layers = [title.clone(), hand.clone()];

    let target = |l: &Layer| match &l.kind {
        LayerKind::Text { document } => document.animators[0].selector.target,
        _ => None,
    };
    for moving in [&title, &hand] {
        let mut doc = doc.clone();
        doc.comp_mut(id).unwrap().layers = layers.to_vec();
        let pack = Precompose {
            layers: &[moving.id],
            name: "Packed".into(),
            leave_attributes: false,
            adjust_duration: false,
            group: None,
            keep_group: false,
            source_length: &|_| None,
            source_size: &|_| None,
        };
        let (ops, _) = precompose_ops(&doc, comp(&doc, id), pack).unwrap();
        lumit_core::ops::apply(&mut doc, &Op::Batch { ops }).unwrap();
        let home = doc
            .items
            .iter()
            .filter_map(|i| match i {
                ProjectItem::Composition(c) => Some(c),
                _ => None,
            })
            .find(|c| {
                c.layers
                    .iter()
                    .any(|l| l.name == "title" && l.switches.visible)
            })
            .unwrap();
        let text = home.layers.iter().find(|l| l.name == "title").unwrap();
        let near = target(text).unwrap();
        assert!(home.layers.iter().any(|l| l.id == near), "{}", moving.name);
    }
}

#[test]
fn nested_comps_are_found_everywhere_and_can_be_repointed() -> Result<(), Box<dyn std::error::Error>>
{
    use lumit_core::comp_graph::{CompGraph, GraphNode, NODE_GRAPH};
    use lumit_core::fx::effects::node_graph;

    let mut doc = Document::new();
    let outer = add_comp(&mut doc, CompSettings::default());
    let [a, b, c, d, e, f] = [(); 6].map(|_| add_comp(&mut doc, CompSettings::default()));
    let graph = CompGraph::new_with_output();
    let bound = |to| {
        let mut inst = lumit_core::fx::builtins::instantiate(NODE_GRAPH).unwrap();
        node_graph::bind(&mut inst, to, &graph);
        inst
    };

    let mut nest = comp(&doc, outer).clone();
    let precomp = |comp| layer("p", LayerKind::Precomp { comp });
    let mut clip = lumit_core::sequence::Clip::new(
        lumit_core::sequence::ClipSource::Comp(b),
        Rational::ZERO,
        rat(1, 1),
        Rational::ZERO,
        rat(1, 1),
    );
    clip.effects.push(bound(f));
    let mut fx_layer = named("fx");
    fx_layer.effects.push(bound(c));
    nest.layers = vec![
        precomp(a),
        precomp(a),
        precomp(Uuid::now_v7()),
        layer(
            "s",
            LayerKind::Sequence {
                clips: vec![clip].into(),
            },
        ),
        fx_layer,
    ];
    nest.layers[0].graph_inputs = Some(bound(a));
    nest.groups.push(lumit_core::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "G".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: Vec::new(),
        effects: vec![bound(d)],
    });
    let mut g = CompGraph::new_with_output();
    g.nodes.push(GraphNode::Read {
        id: Uuid::now_v7(),
        item: e,
        custom_name: None,
    });
    g.nodes.push(GraphNode::Fx(bound(a)));
    nest.graph = Some(g);

    assert_eq!(nested_comps(&doc, &nest), vec![a, b, f, c, d, e]);

    doc.comp_mut(outer).ok_or("missing composition")?.layers = nest.layers.clone();
    assert!(doc.item_is_used(f));
    let before = doc.clone();
    let ops = crate::ops::delete_item_ops(&doc, f).ok_or("missing item")?;
    let undo = apply(&mut doc, &Op::Batch { ops })?;
    assert!(!doc.item_is_used(f));
    let LayerKind::Sequence { clips } = &comp(&doc, outer).layers[3].kind else {
        return Err("unrelated clip was lost".into());
    };
    assert_eq!(clips.len(), 1);
    assert!(clips[0].effects.is_empty());
    apply(&mut doc, &undo)?;
    assert_eq!(doc, before);
    let swap = Uuid::now_v7();
    visit_comp_refs(&mut nest, &mut |id| {
        if *id == c || *id == a || *id == f {
            *id = swap;
        }
    });
    assert!(matches!(nest.layers[0].kind, LayerKind::Precomp { comp } if comp == swap));
    let inputs = nest.layers[0].graph_inputs.as_ref().unwrap();
    assert_eq!(node_graph::comp_of(inputs), Some(swap));
    assert_eq!(node_graph::comp_of(&nest.layers[4].effects[0]), Some(swap));
    assert_eq!(nested_comps(&doc, &nest), vec![b, d, e]);
    assert_eq!(node_graph::comp_of(&nest.groups[0].effects[0]), Some(d));
    assert!(matches!(
        nest.graph.as_ref().unwrap().nodes.last(),
        Some(GraphNode::Fx(inst)) if node_graph::comp_of(inst) == Some(swap)
    ));
    Ok(())
}

#[test]
fn fresh_ids_follow_links_inside_and_keep_those_outside() {
    use crate::graph::{Edge, InputRef, NodeRef, OutputRef};
    use crate::model::{EffectParam, EffectValue};
    use crate::routes::AudioSidechain;
    use crate::wire_tie::WireTie;

    let mut doc = Document::new();
    let elsewhere = add_comp(&mut doc, CompSettings::default());
    let c = add_comp(&mut doc, CompSettings::default());
    let mut nest = comp(&doc, c).clone();
    let parent = named("parent");
    let mut child = layer("child", LayerKind::Precomp { comp: elsewhere });
    child.parent = Some(parent.id);
    let mut marker = crate::markers::Marker::user(Uuid::now_v7(), Rational::ZERO);
    marker.label = parent.id.to_string();
    nest.markers.push(marker.clone());
    let mut fx = crate::fx::builtins::instantiate(crate::comp_graph::NODE_GRAPH).unwrap();
    let knob = Uuid::now_v7();
    let old = fx.id;
    let literal = format!("driver:{old}/amount");
    for (id, value) in [
        (knob.to_string(), EffectValue::Text(literal.clone())),
        ("target".to_owned(), EffectValue::Layer(Some(parent.id))),
    ] {
        fx.params.push(EffectParam {
            id,
            value,
            seed_keys: None,
            extra: Default::default(),
        });
    }
    child.effects.push(fx);
    child.audio_routes.sidechains.push(AudioSidechain {
        source: parent.id,
        effect: old,
    });
    child.graph.edges.push(Edge {
        from: OutputRef::SourceMatte,
        to: InputRef::Param {
            node: NodeRef::Effect(old),
            port: knob.to_string(),
        },
    });
    child.graph.ties.push(WireTie {
        at: [1.0, 2.0],
        wires: vec![format!("effect:{old}/{knob}")],
        point: false,
    });
    nest.layers = vec![parent.clone(), child.clone()];

    let mut comps = [nest];
    let ids = fresh_ids(&mut comps);
    let [nest] = comps;
    assert_eq!(nest.id, c);
    assert_ne!(nest.markers[0].id, marker.id);
    assert_eq!(nest.markers[0].label, marker.label);
    let (p, ch) = (&nest.layers[0], &nest.layers[1]);
    assert_ne!(p.id, parent.id);
    assert_ne!(ch.id, child.id);
    assert_eq!(ch.parent, Some(p.id));
    assert!(matches!(ch.kind, LayerKind::Precomp { comp } if comp == elsewhere));
    let copied = &ch.effects[0];
    assert_ne!(old, copied.id);
    assert_eq!(ids[&old], copied.id);
    assert!(!ids.contains_key(&knob));
    assert_eq!(copied.text(&knob.to_string()), Some(literal.as_str()));
    assert_eq!(copied.layer_ref("target"), Some(p.id));
    assert_eq!(ch.audio_routes.sidechains[0].source, p.id);
    assert_eq!(ch.audio_routes.sidechains[0].effect, copied.id);
    assert_eq!(
        ch.graph.edges[0].to,
        InputRef::Param {
            node: NodeRef::Effect(copied.id),
            port: knob.to_string(),
        }
    );
    assert_eq!(
        ch.graph.ties[0].wires,
        [format!("effect:{}/{knob}", copied.id)]
    );
}

#[test]
fn a_copied_layer_has_clips_of_its_own_and_keeps_its_wires() {
    use lumit_core::graph::{Edge, InputRef, NodeRef, OutputRef};
    use lumit_core::sequence::{Clip, ClipSource};
    let mut clip = Clip::new(
        ClipSource::Footage(Uuid::now_v7()),
        rat(0, 1),
        rat(2, 1),
        rat(0, 1),
        rat(2, 1),
    );
    clip.link = Some(Uuid::now_v7());
    let mut row = layer(
        "row",
        LayerKind::Sequence {
            clips: vec![clip].into(),
        },
    );
    row.effects = vec![lumit_core::fx::builtins::instantiate("blur").unwrap()];
    row.effects[0].params.push(lumit_core::model::EffectParam {
        id: "itself".into(),
        value: lumit_core::model::EffectValue::Layer(Some(row.id)),
        seed_keys: None,
        extra: serde_json::Map::new(),
    });
    let driver = lumit_core::fx::builtins::instantiate("wiggle").unwrap();
    row.graph.edges = vec![Edge {
        from: OutputRef::Driver {
            node: driver.id,
            port: "out".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Effect(row.effects[0].id),
            port: "radius".into(),
        },
    }];
    row.graph.nodes = vec![driver];

    let copy = layer_copy(&row).unwrap();
    let (LayerKind::Sequence { clips: was }, LayerKind::Sequence { clips: now }) =
        (&row.kind, &copy.kind)
    else {
        panic!("Sequence layers");
    };
    assert_ne!(copy.id, row.id);
    assert_ne!(now[0].id, was[0].id);
    assert_ne!(now[0].link, was[0].link);
    assert_ne!(copy.effects[0].id, row.effects[0].id);
    assert_eq!(
        copy.effects[0].params.last().unwrap().value,
        lumit_core::model::EffectValue::Layer(Some(copy.id))
    );
    let Edge {
        from: OutputRef::Driver { node, .. },
        to: InputRef::Param { node: to, .. },
    } = &copy.graph.edges[0]
    else {
        panic!("a driver's wire");
    };
    assert_eq!(*node, copy.graph.nodes[0].id);
    assert_eq!(*to, NodeRef::Effect(copy.effects[0].id));
    let wiggle = |of: &Layer| lumit_core::fx::drivers::wiggle::seed_of(of.graph.nodes[0].id);
    let shader = |of: &Layer| {
        let id = of.effects[0].id.as_u128();
        (id ^ (id >> 64)) as u32
    };
    assert_ne!(*node, row.graph.nodes[0].id);
    assert_eq!((wiggle(&copy), shader(&copy)), (wiggle(&row), shader(&row)));

    let mut other = row.clone();
    other.id = Uuid::now_v7();
    let copies = layer_copies(&[row.clone(), other]).unwrap();
    let (first, second) = (&copies[0], &copies[1]);
    assert_ne!(wiggle(first), wiggle(&row));
    let link = |layer: &Layer| match &layer.kind {
        LayerKind::Sequence { clips } => clips[0].link,
        _ => panic!("a Sequence layer"),
    };
    assert_eq!(link(first), link(second));
    assert_ne!(link(first), link(&row));

    let kept = layer_copy_keeping(&row, Some(row.effects[0].id)).unwrap();
    assert_eq!(kept.effects[0].id, row.effects[0].id);
    assert_eq!(kept.graph.edges[0].to, row.graph.edges[0].to);
}

fn spanned(name: &str, from: i64, to: i64) -> Layer {
    let mut l = named(name);
    l.in_point = CompTime(rat(from, 1));
    l.out_point = CompTime(rat(to, 1));
    l
}

fn no_length(_: &Layer) -> Option<lumit_core::time::Duration> {
    None
}

#[test]
fn precompose_packs_the_layers_trims_to_their_span_and_keeps_a_parent() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let a = spanned("a", 2, 6);
    let mut b = spanned("b", 3, 8);
    let rig = named("rig");
    b.parent = Some(rig.id);
    let outer = doc.comp_mut(c).unwrap();
    outer.layers = vec![a.clone(), b.clone(), rig.clone()];
    outer.motion_blur.shutter_angle = 90.0;
    outer.blending = lumit_core::model::blending::CompBlending::Display;
    let look = (outer.motion_blur, outer.blending);

    let (ops, id) = precompose_ops(
        &doc,
        comp(&doc, c),
        Precompose {
            layers: &[b.id, a.id],
            name: String::new(),
            leave_attributes: false,
            adjust_duration: true,
            group: None,
            keep_group: true,
            source_length: &no_length,
            source_size: &|_| None,
        },
    )
    .unwrap();
    run(&mut doc, &ops);

    let outer = comp(&doc, c);
    assert_eq!(outer.layers.len(), 2);
    let pre = &outer.layers[0];
    assert_eq!(pre.id, id);
    assert_eq!((pre.in_point.0, pre.out_point.0), (rat(2, 1), rat(8, 1)));
    assert_eq!(pre.start_offset.0, rat(2, 1));
    let LayerKind::Precomp { comp: inner } = pre.kind else {
        panic!("a Precomp layer");
    };

    let inner = comp(&doc, inner);
    assert_eq!(inner.name, "Pre-comp 1");
    assert_eq!((inner.motion_blur, inner.blending), look);
    assert_eq!(inner.duration.0, rat(6, 1));
    let inside_a = inner.layers.iter().find(|l| l.name == "a").unwrap();
    let inside_b = inner.layers.iter().find(|l| l.name == "b").unwrap();
    assert_eq!(
        (inside_a.in_point.0, inside_a.out_point.0),
        (rat(0, 1), rat(4, 1))
    );
    assert_eq!(
        (inside_b.in_point.0, inside_b.out_point.0),
        (rat(1, 1), rat(6, 1))
    );
    let copy = inside_b.parent.unwrap();
    assert_ne!(copy, rig.id);
    assert!(inner.layers.iter().any(|l| l.id == copy && l.name == "rig"));
}

#[test]
fn precompose_keeps_the_layers_effects_point_at() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let mut blurred = named("blurred");
    let mut left = named("left");
    let depth = named("depth");
    let aimed = |to: &Layer| {
        let mut inst = lumit_core::fx::builtins::instantiate("twirl").unwrap();
        inst.params.push(lumit_core::model::EffectParam::new(
            "depth",
            EffectValue::Layer(Some(to.id)),
        ));
        inst
    };
    blurred.effects = vec![aimed(&depth)];
    left.effects = vec![aimed(&blurred)];
    left.duck = Some(lumit_core::mixer::Duck::behind(blurred.id));
    let mut bus = named("bus");
    bus.audio_only = true;
    blurred.audio_routes.output = Some(bus.id);
    let mut light = lumit_core::model::LightDef::default();
    light.environment.source = Some(blurred.id);
    let mut sky = named("sky");
    sky.kind = LayerKind::Light {
        light: Box::new(light),
    };
    let sky_id = sky.id;
    doc.comp_mut(c).unwrap().layers = vec![
        blurred.clone(),
        left.clone(),
        depth.clone(),
        sky,
        bus.clone(),
    ];

    let (ops, id) = precompose_ops(
        &doc,
        comp(&doc, c),
        Precompose {
            layers: &[blurred.id],
            name: String::new(),
            leave_attributes: false,
            adjust_duration: false,
            group: None,
            keep_group: true,
            source_length: &no_length,
            source_size: &|_| None,
        },
    )
    .unwrap();
    run(&mut doc, &ops);

    let holds = |c: &Composition, name: &str, target: &str| {
        let layer = (c.layers.iter()).find(|l| l.name == name && !l.effects.is_empty());
        let to = layer.unwrap().effects[0].layer_ref("depth");
        let found = c.layers.iter().find(|l| Some(l.id) == to);
        assert_eq!(found.map(|l| l.name.as_str()), Some(target));
    };
    let outer = comp(&doc, c);
    holds(outer, "left", "blurred");
    let pre = outer.layers.iter().find(|l| l.id == id).unwrap();
    let LayerKind::Precomp { comp: inner } = pre.kind else {
        panic!("a Precomp layer");
    };
    holds(comp(&doc, inner), "blurred", "depth");
    let on_the_left = |id: Uuid| outer.layers.iter().find(|l| l.id == id).unwrap();
    let LayerKind::Light { light } = &on_the_left(sky_id).kind else {
        panic!("a Light layer");
    };
    assert_eq!(
        on_the_left(light.environment.source.unwrap()).name,
        "blurred"
    );
    assert_eq!(on_the_left(left.id).duck.unwrap().behind, id);
    assert_eq!(pre.audio_routes.output, Some(bus.id));
}

#[test]
fn precompose_keeps_what_a_clips_effects_read() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let reading = |name: &str, id: Uuid| {
        let mut inst = lumit_core::fx::builtins::instantiate("set_matte").unwrap();
        let matte = inst.params.iter_mut().find(|p| p.id == "matte");
        matte.unwrap().value = EffectValue::Layer(Some(id));
        let mut clip = lumit_core::sequence::Clip::new(
            lumit_core::sequence::ClipSource::Footage(Uuid::now_v7()),
            Rational::ZERO,
            rat(4, 1),
            Rational::ZERO,
            rat(4, 1),
        );
        clip.effects = vec![inst];
        let mut layer = spanned(name, 2, 6);
        layer.start_offset = CompTime(rat(1, 1));
        layer.kind = LayerKind::Sequence {
            clips: vec![clip].into(),
        };
        layer
    };
    let read_by = |layer: &Layer| match &layer.kind {
        LayerKind::Sequence { clips } => clips[0].effects[0].layer_ref("matte").unwrap(),
        _ => panic!("a Sequence layer"),
    };
    let depth = spanned("depth", 0, 9);
    let video = reading("video", depth.id);
    let LayerKind::Sequence { clips } = &video.kind else {
        panic!("a Sequence layer");
    };
    let over = reading("over", clips[0].id);
    doc.comp_mut(c).unwrap().layers = vec![over.clone(), video.clone(), depth.clone()];

    for leave_attributes in [false, true] {
        let mut doc = doc.clone();
        let (ops, id) = precompose_ops(
            &doc,
            comp(&doc, c),
            Precompose {
                layers: &[video.id],
                name: "Packed".into(),
                leave_attributes,
                adjust_duration: false,
                group: None,
                keep_group: true,
                source_length: &no_length,
                source_size: &|_| None,
            },
        )
        .unwrap();
        run(&mut doc, &ops);
        let outer = comp(&doc, c);
        let pre = outer.layers.iter().find(|l| l.id == id).unwrap();
        let LayerKind::Precomp { comp: inner } = pre.kind else {
            panic!("a Precomp layer");
        };
        let inner = comp(&doc, inner);
        let packed = inner.layers.iter().find(|l| l.name == "video").unwrap();
        let copy = (inner.layers.iter()).find(|l| l.id == read_by(packed));
        let begins = i64::from(leave_attributes);
        let copy = copy.expect("a copy of what the clip reads");
        assert_eq!(
            (copy.name.as_str(), copy.in_point.0),
            ("depth", rat(-begins, 1))
        );
        let over = outer.layers.iter().find(|l| l.id == over.id).unwrap();
        let read = outer.layers.iter().find(|l| match &l.kind {
            LayerKind::Sequence { clips } => clips[0].id == read_by(over),
            _ => l.id == read_by(over),
        });
        assert_eq!(read.map(|l| l.id == id), Some(leave_attributes));
    }
}

#[test]
fn precompose_leaving_attributes_keeps_the_layers_that_follow_it() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let rig = spanned("rig", 0, 4);
    let mut child = spanned("child", 0, 4);
    child.parent = Some(rig.id);
    child.duck = Some(lumit_core::mixer::Duck::behind(rig.id));
    doc.comp_mut(c).unwrap().layers = vec![rig.clone(), child.clone()];
    let asked = Precompose {
        layers: &[rig.id],
        name: "Packed".into(),
        leave_attributes: true,
        adjust_duration: false,
        group: None,
        keep_group: true,
        source_length: &no_length,
        source_size: &|_| None,
    };
    let (ops, _) = precompose_ops(&doc, comp(&doc, c), asked).unwrap();
    run(&mut doc, &ops);
    let after = comp(&doc, c).layers.iter().find(|l| l.id == child.id);
    assert_eq!(after, Some(&child));
}

#[test]
fn precompose_leaving_attributes_keeps_them_on_the_precomp_layer() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let mut a = spanned("a", 2, 6);
    a.start_offset = CompTime(rat(1, 1));
    a.transform.rotation = Property::fixed(30.0);
    a.transform.position_x.animation = Animation::Keyframed(vec![key(1), key(3)]);
    a.volume_db.animation = a.transform.position_x.animation.clone();
    a.markers
        .push(crate::markers::Marker::user(Uuid::now_v7(), rat(1, 1)));
    let b = spanned("b", 0, 4);
    a.adjustment = true;
    a.duck = Some(lumit_core::mixer::Duck::behind(b.id));
    a.pan = Property::fixed(20.0);
    a.pitch_follows_speed = true;
    a.puppet = Some(lumit_core::puppet::PuppetBlock::new(Rational::ZERO));
    let mut child = spanned("child", 0, 4);
    child.parent = Some(b.id);
    child.switches.locked = true;
    doc.comp_mut(c).unwrap().layers = vec![a.clone(), b.clone(), child.clone()];

    let asked = |layers: &[Uuid], leave: bool| {
        precompose_ops(
            &doc,
            comp(&doc, c),
            Precompose {
                layers,
                name: "Packed".into(),
                leave_attributes: leave,
                adjust_duration: false,
                group: None,
                keep_group: true,
                source_length: &no_length,
                source_size: &|_| None,
            },
        )
        .map(|(ops, id)| (ops.len(), id))
    };
    assert!(matches!(
        asked(&[a.id, b.id], true),
        Err(lumit_core::ops::OpError::UnknownLayer)
    ));
    assert!(matches!(
        asked(&[Uuid::now_v7()], false),
        Err(lumit_core::ops::OpError::UnknownLayer)
    ));

    let (ops, id) = precompose_ops(
        &doc,
        comp(&doc, c),
        Precompose {
            layers: &[a.id],
            name: "Packed".into(),
            leave_attributes: true,
            adjust_duration: false,
            group: None,
            keep_group: true,
            source_length: &no_length,
            source_size: &|_| None,
        },
    )
    .unwrap();
    run(&mut doc, &ops);

    assert_eq!(id, a.id);
    let pre = comp(&doc, c).layers.iter().find(|l| l.id == id).unwrap();
    assert_eq!(value(&pre.transform.rotation), 30.0);
    let at = 3.0 - pre.start_offset.0.to_f64();
    assert_eq!(pre.transform.position_x.value_at(at), 2.0);
    assert_eq!(pre.volume_db.value_at(at), 2.0);
    assert_eq!(
        pre.start_offset.0.checked_add(pre.markers[0].time.0),
        Ok(rat(2, 1))
    );
    let kept = |l: &Layer| {
        (
            l.volume_db.clone(),
            l.pan.clone(),
            l.pitch_follows_speed,
            l.puppet.clone(),
        )
    };
    assert_eq!(kept(pre), kept(&a));
    assert_eq!((pre.in_point, pre.out_point), (a.in_point, a.out_point));
    let LayerKind::Precomp { comp: inner } = pre.kind else {
        panic!("a Precomp layer");
    };
    let inner = comp(&doc, inner);
    assert_eq!(inner.name, "Packed");
    assert_eq!(kept(&inner.layers[0]), kept(&spanned("fresh", 0, 4)));
    assert_eq!(inner.duration, comp(&doc, c).duration);
    assert_eq!(inner.layers.len(), 1);
    assert_ne!(inner.layers[0].id, a.id);
    assert_eq!(value(&inner.layers[0].transform.rotation), 0.0);
    assert_eq!((pre.adjustment, pre.duck), (true, a.duck));
    assert!(!inner.layers[0].adjustment && inner.layers[0].duck.is_none());
}

#[test]
fn attributes_left_behind_keep_their_clock_their_styles_and_the_whole_picture() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let def = Uuid::now_v7();
    doc.items
        .push(ProjectItem::Solid(lumit_core::model::SolidDef {
            id: def,
            name: "wide".into(),
            colour: lumit_core::model::LinearColour::BLACK,
            width: 5000,
            height: 40,
            extra: serde_json::Map::new(),
        }));
    let mut a = spanned("a", 1, 6);
    a.kind = LayerKind::Solid { def };
    a.start_offset = CompTime(rat(2, 1));
    a.styles = vec![lumit_core::fx::builtins::instantiate("style_stroke").unwrap()];
    a.graph.nodes = vec![lumit_core::fx::builtins::instantiate("wiggle").unwrap()];
    doc.comp_mut(c).unwrap().layers = vec![a.clone()];
    let (ops, _) = precompose_ops(
        &doc,
        comp(&doc, c),
        Precompose {
            layers: &[a.id],
            name: "Packed".into(),
            leave_attributes: true,
            adjust_duration: false,
            group: None,
            keep_group: true,
            source_length: &no_length,
            source_size: &|_| None,
        },
    )
    .unwrap();
    run(&mut doc, &ops);

    let pre = &comp(&doc, c).layers[0];
    assert_eq!(pre.start_offset, a.start_offset);
    assert_eq!((pre.in_point, pre.out_point), (a.in_point, a.out_point));
    assert_eq!((&pre.styles, &pre.graph), (&a.styles, &a.graph));
    let LayerKind::Precomp { comp: inner } = pre.kind else {
        panic!("a Precomp layer");
    };
    let inner = comp(&doc, inner);
    assert_eq!((inner.width, inner.height), (5000, 40));
    assert!(inner.layers[0].styles.is_empty());
    assert_eq!(pre.source_time_at(-1.0), 0.0);
    assert_eq!(inner.layers[0].start_offset, CompTime(rat(1, 1)));
}

#[test]
fn a_shape_left_its_attributes_fits_in_the_new_composition_at_its_biggest() {
    use lumit_core::mask::{BezierPath, PathKeyframe, Vertex};
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let strip = |w: f64| BezierPath {
        vertices: [(0.0, 0.0), (w, 0.0), (w, 40.0), (0.0, 40.0)]
            .map(|pos| Vertex {
                pos,
                tan_in: (0.0, 0.0),
                tan_out: (0.0, 0.0),
            })
            .to_vec(),
        closed: true,
    };
    let grown = |n, w| PathKeyframe {
        time: rat(n, 1),
        path: strip(w),
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut item = lumit_core::shape::ShapeItem::filled(
        "Strip",
        strip(100.0),
        lumit_core::model::LinearColour::BLACK,
    );
    item.path_keys = vec![grown(0, 100.0), grown(2, 5000.0)];
    let mut a = spanned("a", 0, 4);
    a.kind = LayerKind::Shape {
        contents: vec![lumit_core::shape::modifier::ShapeEntry::Item(item)],
    };
    doc.comp_mut(c).unwrap().layers = vec![a.clone()];
    let own = (comp(&doc, c).width, comp(&doc, c).height);
    let (ops, _) = precompose_ops(
        &doc,
        comp(&doc, c),
        Precompose {
            layers: &[a.id],
            name: "Packed".into(),
            leave_attributes: true,
            adjust_duration: false,
            group: None,
            keep_group: true,
            source_length: &no_length,
            source_size: &|_| None,
        },
    )
    .unwrap();
    run(&mut doc, &ops);
    let LayerKind::Precomp { comp: inner } = comp(&doc, c).layers[0].kind else {
        panic!("a Precomp layer");
    };
    let inner = comp(&doc, inner);
    assert_eq!((inner.width, inner.height), (5000, own.1));
}

fn grouped_pair(doc: &mut Document) -> (Uuid, Uuid) {
    let c = add_comp(doc, CompSettings::default());
    doc.comp_mut(c).unwrap().layers = vec![named("a"), named("b"), named("c")];
    let members = doc.comp(c).unwrap().layers[..2]
        .iter()
        .map(|l| l.id)
        .collect();
    let group = lumit_core::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Pair".into(),
        label: 5,
        position: Some(lumit_core::group::GroupPosition {
            parent: None,
            index: 0,
        }),
        pass_through: true,
        retime: None,
        members,
        effects: Vec::new(),
    };
    let id = group.id;
    run(
        doc,
        &[Op::GroupLayers {
            comp: c,
            index: 0,
            group: Box::new(group),
        }],
    );
    (c, id)
}

#[test]
fn a_level_reset_in_a_slowed_group_keys_the_time_it_shows() {
    let mut doc = Document::new();
    let (c, group) = grouped_pair(&mut doc);
    let half = Keyframe {
        time: rat(4, 1),
        ..key(2)
    };
    let slowed = doc.comp_mut(c).unwrap();
    slowed.frame_rate = FrameRate::new(24, 1).unwrap();
    slowed.groups[0].retime = Some(Property {
        animation: Animation::Keyframed(vec![key(0), half]),
        ..Property::zero()
    });
    slowed.layers[0].volume_db.animation = Animation::Keyframed(vec![key(0), key(5)]);
    assert_eq!(slowed.groups[0].id, group);
    let op = layers::reset_level(comp(&doc, c), &comp(&doc, c).layers[0], false, 48)
        .unwrap()
        .unwrap();
    run(&mut doc, &[op]);
    let Animation::Keyframed(keys) = &comp(&doc, c).layers[0].volume_db.animation else {
        panic!("a keyed volume");
    };
    let keys: Vec<_> = keys.iter().map(|k| (k.time, k.value)).collect();
    assert_eq!(keys, [(rat(0, 1), 0.0), (rat(1, 1), 0.0), (rat(5, 1), 5.0)]);
}

#[test]
fn precomposing_layers_in_a_group_keeps_their_place_in_it() {
    for picks in [vec!["a"], vec!["b"], vec!["a", "b"]] {
        let mut doc = Document::new();
        let (c, group) = grouped_pair(&mut doc);
        let before = GroupOrder::read(comp(&doc, c)).unwrap();
        let ids: Vec<Uuid> = comp(&doc, c)
            .layers
            .iter()
            .filter(|l| picks.contains(&l.name.as_str()))
            .map(|l| l.id)
            .collect();
        let (ops, id) = precompose_ops(
            &doc,
            comp(&doc, c),
            Precompose {
                layers: &ids,
                name: String::new(),
                leave_attributes: false,
                adjust_duration: false,
                group: None,
                keep_group: true,
                source_length: &no_length,
                source_size: &|_| None,
            },
        )
        .unwrap();
        run(&mut doc, &ops);
        let mut expect = before.siblings(Some(group)).unwrap().to_vec();
        let at = expect.iter().position(|l| *l == ids[0]).unwrap();
        expect[at] = id;
        expect.retain(|l| !ids.contains(l));
        let after = GroupOrder::read(comp(&doc, c)).unwrap();
        assert_eq!(after.siblings(Some(group)).unwrap(), expect);
    }
}

#[test]
fn precomposing_more_than_a_group_takes_the_group_in_too() {
    let mut doc = Document::new();
    let (c, _) = grouped_pair(&mut doc);
    let names = |comp: &Composition| -> Vec<String> {
        let spans = GroupOrder::spans(comp).unwrap();
        let grouped = |at: usize| spans.iter().any(|s| (s.start..s.end).contains(&at));
        let named = |(at, l): (usize, &Layer)| format!("{}{}", l.name, u8::from(grouped(at)));
        comp.layers.iter().enumerate().map(named).collect()
    };
    for (picks, inner_names, outer_names) in [
        (vec!["a", "b", "c"], vec!["a1", "b1", "c0"], vec!["P0"]),
        (vec!["b", "c"], vec!["b0", "c0"], vec!["a1", "P0"]),
    ] {
        let mut doc = doc.clone();
        let layers = &comp(&doc, c).layers;
        let picked = layers.iter().filter(|l| picks.contains(&l.name.as_str()));
        let ids: Vec<Uuid> = picked.map(|l| l.id).collect();
        let (ops, id) = precompose_ops(
            &doc,
            comp(&doc, c),
            Precompose {
                layers: &ids,
                name: "P".into(),
                leave_attributes: false,
                adjust_duration: false,
                group: None,
                keep_group: true,
                source_length: &no_length,
                source_size: &|_| None,
            },
        )
        .unwrap();
        run(&mut doc, &ops);
        let outer = comp(&doc, c);
        assert_eq!(names(outer), outer_names);
        let pre = outer.layers.iter().find(|l| l.id == id).unwrap();
        let LayerKind::Precomp { comp: inner } = pre.kind else {
            panic!("a Precomp layer");
        };
        assert_eq!(names(comp(&doc, inner)), inner_names);
    }
}

#[test]
fn precomposing_a_group_takes_the_group_in_or_only_its_layers() {
    for keep_group in [true, false] {
        let mut doc = Document::new();
        let (c, group) = grouped_pair(&mut doc);
        let (ops, id) = precompose_ops(
            &doc,
            comp(&doc, c),
            Precompose {
                layers: &[],
                name: String::new(),
                leave_attributes: false,
                adjust_duration: false,
                group: Some(group),
                keep_group,
                source_length: &no_length,
                source_size: &|_| None,
            },
        )
        .unwrap();
        run(&mut doc, &ops);

        let outer = comp(&doc, c);
        assert!(outer.groups.is_empty(), "the group left this comp");
        let pre = outer.layers.iter().find(|l| l.id == id).unwrap();
        let LayerKind::Precomp { comp: inner } = pre.kind else {
            panic!("a Precomp layer");
        };
        let inner = comp(&doc, inner);
        let names: Vec<_> = inner.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        if keep_group {
            assert_eq!(inner.groups.len(), 1, "the group went in with them");
            assert_eq!(inner.groups[0].id, group);
            assert_ne!(pre.label, 5);
        } else {
            assert!(inner.groups.is_empty(), "only the layers went in");
            assert_eq!(pre.label, 5, "the Precomp layer wears the group's colour");
        }
    }

    let mut doc = Document::new();
    let (c, group) = grouped_pair(&mut doc);
    let blur = lumit_core::fx::builtins::instantiate_for_raster("blur", 1920.0, 1080.0).unwrap();
    doc.comp_mut(c).unwrap().groups[0].effects.push(blur);
    assert_eq!(
        can_precompose_group_contents(comp(&doc, c), group),
        Ok(false),
        "a Pass through stack acts on each layer, so it can't go onto the Precomp layer"
    );
}

#[test]
fn a_locked_layer_outside_follows_the_copy_of_a_packed_parent() {
    let mut doc = Document::new();
    let c = add_comp(&mut doc, CompSettings::default());
    let hand = spanned("hand", 0, 4);
    let mut glove = spanned("glove", 0, 4);
    glove.parent = Some(hand.id);
    glove.switches.locked = true;
    doc.comp_mut(c).unwrap().layers = vec![hand.clone(), glove.clone()];
    let (ops, _) = precompose_ops(
        &doc,
        comp(&doc, c),
        Precompose {
            layers: &[hand.id],
            name: "Packed".into(),
            leave_attributes: false,
            adjust_duration: false,
            group: None,
            keep_group: true,
            source_length: &no_length,
            source_size: &|_| None,
        },
    )
    .unwrap();
    run(&mut doc, &ops);
    let layers = &comp(&doc, c).layers;
    let glove = layers.iter().find(|l| l.id == glove.id).unwrap();
    assert!(glove.switches.locked);
    assert!(glove
        .parent
        .is_some_and(|p| p != hand.id && layers.iter().any(|l| l.id == p)));
}

#[test]
fn scaling_the_contents_scales_a_three_d_view_with_them() {
    let mut doc = Document::new();
    let id = add_comp(&mut doc, CompSettings::default());
    let mut camera = spanned("camera", 0, 4);
    camera.kind = LayerKind::Camera {
        zoom: Property::fixed(1000.0),
        options: Default::default(),
        solve_link: None,
        correction_base: None,
    };
    camera.transform.position_z = Property::fixed(-1000.0);
    let mut deep = spanned("deep", 0, 4);
    deep.switches.three_d = true;
    deep.transform.position_z = Property::fixed(300.0);
    let ids = [camera.id, deep.id];
    doc.comp_mut(id).unwrap().layers = vec![camera, deep];
    let half = CompSettings {
        width: 960,
        height: 540,
        ..CompSettings::default()
    };
    let ops = comp_settings_with_resize(comp(&doc, id), half, true);
    run(&mut doc, &ops);
    let at = |layer: Uuid, prop| {
        let layer = comp(&doc, id)
            .layers
            .iter()
            .find(|l| l.id == layer)
            .unwrap();
        value(layer.prop(prop).unwrap())
    };
    assert_eq!(at(ids[0], TransformProp::Zoom), 500.0);
    assert_eq!(at(ids[0], TransformProp::PositionZ), -500.0);
    assert_eq!(at(ids[1], TransformProp::PositionZ), 150.0);
    assert_eq!(at(ids[1], TransformProp::ScaleX), 50.0);
    assert_eq!(at(ids[1], TransformProp::ScaleZ), 50.0);
}
