#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{
    BlendMode, Composition, Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
    Switches, TransformGroup,
};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use std::sync::Arc;
use uuid::Uuid;

const COMP: u32 = 64;

fn solid(def: Uuid, name: &str, colour: [f32; 4], w: u32, h: u32) -> ProjectItem {
    ProjectItem::Solid(SolidDef {
        id: def,
        name: name.into(),
        colour: LinearColour(colour),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    })
}

fn layer(name: &str, kind: LayerKind) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: name.into(),
        kind,
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(10, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        tracking: Default::default(),
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn comp_of(name: &str, layers: Vec<Layer>) -> Composition {
    Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: name.into(),
        width: COMP,
        height: COMP,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn rgb(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let d = ((y * w + x) * 4) as usize;
    [rgba[d], rgba[d + 1], rgba[d + 2]]
}

struct Stub;
impl lumit_eval::SourceStamper for Stub {
    fn stamp(&self, item: Uuid, lt: f64, _native: bool) -> Option<(String, u64)> {
        Some((format!("stub:{item}"), (lt * 60.0).round().max(0.0) as u64))
    }
}

fn key_of(doc: &Arc<Document>, comp: Uuid, t: f64) -> lumit_eval::FrameKey {
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.id == comp => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    lumit_eval::comp_frame_key(doc, &comp, t, lumit_eval::Quality::default(), &Stub)
        .expect("a solid comp is always keyable")
}

fn two_clips(dress: impl Fn(&mut Clip)) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let (red, grey) = (Uuid::now_v7(), Uuid::now_v7());
    doc.items
        .push(solid(red, "red", [1.0, 0.0, 0.0, 1.0], COMP, COMP));
    doc.items
        .push(solid(grey, "grey", [0.5, 0.5, 0.5, 1.0], COMP, COMP));
    let inner = comp_of("Inner", vec![layer("red", LayerKind::Solid { def: red })]);
    let inner_id = inner.id;
    doc.items.push(ProjectItem::Composition(inner.into()));
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let clip = |at: i64| {
        Clip::new(
            ClipSource::Comp(inner_id),
            Rational::ZERO,
            second(1),
            second(at),
            second(1),
        )
    };
    let mut first = clip(0);
    dress(&mut first);
    let row = layer(
        "row",
        LayerKind::Sequence {
            clips: vec![first, clip(1)].into(),
        },
    );
    let comp = comp_of(
        "Comp",
        vec![row, layer("plate", LayerKind::Solid { def: grey })],
    );
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), id)
}

#[test]
fn an_adjustment_clip_processes_the_tracks_below_only_during_its_span() {
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphInput, GraphNode, InputKind};

    let Ok(mut renderer) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let (red, green) = (Uuid::now_v7(), Uuid::now_v7());
    doc.items
        .push(solid(red, "Red", [1.0, 0.0, 0.0, 1.0], COMP, COMP));
    doc.items
        .push(solid(green, "Green", [0.0, 1.0, 0.0, 1.0], COMP, COMP));
    let sec = Rational::new(1, 1).unwrap();
    let mut adjustment = Clip::new(ClipSource::Adjustment, Rational::ZERO, sec, sec, sec);
    adjustment
        .effects
        .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
    let mut coverage = comp_of("Coverage", vec![]);
    let mut coverage_layer = lumit_core::edits::adjustment_layer(&coverage);
    coverage_layer
        .masks
        .push(lumit_core::mask::Mask::rectangle(0.0, 0.0, 36.0, 64.0));
    coverage.layers.push(coverage_layer);
    adjustment.adjustment_coverage = Some(coverage.id);
    let coverage_id = coverage.id;
    doc.items.push(ProjectItem::Composition(coverage.into()));
    let mut graph = CompGraph::new_with_output();
    let out = graph.nodes[0].id();
    let input = Uuid::now_v7();
    let invert = lumit_core::fx::builtins::instantiate("invert").unwrap();
    let invert_id = invert.id;
    graph.nodes.extend([
        GraphNode::Input {
            id: input,
            input: GraphInput {
                id: "picture".into(),
                label: "Picture below".into(),
                kind: InputKind::Picture,
                default: [0.0; 4],
                min: 0.0,
                max: 1.0,
                unit: lumit_core::fx::params::Unit::Raw,
                preview: None,
            },
        },
        GraphNode::Fx(invert),
    ]);
    for (from, to) in [(input, invert_id), (invert_id, out)] {
        graph.edges.push(GraphEdge {
            from,
            from_port: "output".into(),
            to,
            to_port: "input".into(),
        });
    }
    let mut node_comp = comp_of("Node adjustment", vec![]);
    let mut node_effect = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    lumit_core::fx::effects::node_graph::bind(&mut node_effect, node_comp.id, &graph);
    node_comp.graph = Some(graph);
    doc.items.push(ProjectItem::Composition(node_comp.into()));
    let mut node_adjustment = Clip::new(
        ClipSource::Adjustment,
        Rational::ZERO,
        sec,
        Rational::new(3, 1).unwrap(),
        sec,
    );
    node_adjustment.effects.push(node_effect);
    let picture = layer("Picture", LayerKind::Solid { def: red });
    let title = layer("Title", LayerKind::Solid { def: green });
    let row = layer(
        "Adjustment",
        LayerKind::Sequence {
            clips: vec![adjustment, node_adjustment].into(),
        },
    );
    let lower = comp_of("Below", vec![title.clone(), row.clone(), picture.clone()]);
    let higher = comp_of("Above", vec![row, title, picture]);
    let lower_id = lower.id;
    let higher_id = higher.id;
    doc.items.push(ProjectItem::Composition(lower.into()));
    doc.items.push(ProjectItem::Composition(higher.into()));
    let doc = Arc::new(doc);
    let mut sample = |doc: &Arc<Document>, id, frame, x| {
        let (px, width, _) = renderer.render_rgba(doc, id, frame, 1.0).unwrap();
        rgb(&px, width, x, COMP / 2)
    };
    let original = sample(&doc, higher_id, 30, 12);
    assert!(original[0] < 30 && original[1] > 200 && original[2] < 30);
    assert_eq!(sample(&doc, lower_id, 90, 12), original);
    let adjusted = sample(&doc, higher_id, 90, 12);
    assert!(
        adjusted[0] > 200 && adjusted[1] < 30 && adjusted[2] > 200,
        "{adjusted:?}"
    );
    assert_eq!(sample(&doc, higher_id, 90, 54), original);
    assert_eq!(sample(&doc, higher_id, 150, 12), original);
    assert_eq!(sample(&doc, higher_id, 210, 54), adjusted);

    let mut moved = doc.as_ref().clone();
    let coverage = moved
        .items
        .iter_mut()
        .find_map(|item| match item {
            ProjectItem::Composition(comp) if comp.id == coverage_id => Some(comp),
            _ => None,
        })
        .unwrap();
    let coverage = std::sync::Arc::make_mut(coverage);
    coverage.layers[0].transform.position_x = lumit_core::anim::Property::fixed(56.0);
    let moved = Arc::new(moved);
    assert_eq!(sample(&moved, higher_id, 90, 12), original);
    assert_eq!(sample(&moved, higher_id, 90, 54), adjusted);
}

#[test]
fn clip_placement_reaches_the_canvas_before_the_picture_is_cropped() {
    use lumit_core::anim::Property;
    use lumit_core::model::EffectValue;
    use lumit_core::sequence::effect_stack::PLACEMENT;
    let Ok(mut renderer) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let second = |n| Rational::new(n, 1).unwrap();
    let def = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items
        .push(solid(def, "Card", [1.0, 0.0, 0.0, 1.0], 32, 32));
    let card = |at: i64| {
        let mut c = Clip::new(
            ClipSource::Solid(def),
            Rational::ZERO,
            second(2),
            second(at),
            second(2),
        );
        let mut place =
            lumit_core::fx::builtins::instantiate_for_raster("transform", 32.0, 32.0).unwrap();
        place.id = c.id;
        place.extra.insert(PLACEMENT.into(), true.into());
        for (name, n) in [
            ("position_x", 32.0),
            ("position_y", 32.0),
            ("scale_x", 200.0),
            ("scale_y", 200.0),
        ] {
            place
                .params
                .iter_mut()
                .find(|p| p.id == name)
                .unwrap()
                .value = EffectValue::Float(Property::fixed(n));
        }
        c.effects.push(place);
        c
    };
    let row = layer(
        "Picture",
        LayerKind::Sequence {
            clips: vec![card(0), card(1)].into(),
        },
    );
    let host = comp_of("Programme", vec![row]);
    let id = host.id;
    doc.items.push(ProjectItem::Composition(host.into()));
    let original = Arc::new(doc);
    let red = |px: [u8; 3]| px[0] > 200 && px[1] < 30;
    for n in [30, 90, 150] {
        let (px, w, h) = renderer.render_rgba(&original, id, n, 1.0).unwrap();
        for (x, y) in [(4, 4), (w - 5, h - 5), (w - 5, 4), (4, h - 5)] {
            assert!(
                red(rgb(&px, w, x, y)),
                "lost part of the card at frame {n}, ({x}, {y})"
            );
        }
    }
    let mut plain = original.clone();
    let row = &mut Arc::make_mut(&mut plain).comp_mut(id).unwrap().layers[0];
    if let LayerKind::Sequence { clips } = &mut row.kind {
        clips[0].effects[0].extra.remove(PLACEMENT);
    }
    assert_ne!(key_of(&original, id, 0.5), key_of(&plain, id, 0.5));
    let (px, w, h) = renderer.render_rgba(&plain, id, 30, 1.0).unwrap();
    assert!(!red(rgb(&px, w, w - 5, h - 5)));
    let mut moved = original.clone();
    let row = &mut Arc::make_mut(&mut moved).comp_mut(id).unwrap().layers[0];
    row.transform.position_x = Property::fixed(-56.0);
    if let LayerKind::Sequence { clips } = &mut row.kind {
        for c in clips.iter_mut() {
            let x = c.effects[0]
                .params
                .iter_mut()
                .find(|p| p.id == "position_x")
                .unwrap();
            x.value = EffectValue::Float(Property::fixed(88.0));
        }
    }
    let (px, w, h) = renderer.render_rgba(&moved, id, 30, 1.0).unwrap();
    assert!(red(rgb(&px, w, w - 5, h - 5)));
}

#[test]
fn a_clips_effects_and_blend_reach_that_clip_alone() {
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut centre = |doc: &Arc<Document>, comp: Uuid, frame: u64| {
        let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };

    let (plain, plain_comp) = two_clips(|_| {});
    let red = centre(&plain, plain_comp, 30);
    assert!(red[0] > 200 && red[1] < 30, "the clip is red: {red:?}");

    let (inverted, comp) = two_clips(|c| {
        c.effects
            .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
    });
    let cyan = centre(&inverted, comp, 30);
    assert!(
        cyan[0] < 30 && cyan[1] > 200,
        "the first clip is inverted: {cyan:?}"
    );
    assert_eq!(centre(&inverted, comp, 90), red, "and the second is not");
    assert_ne!(
        key_of(&inverted, comp, 0.5),
        key_of(&plain, plain_comp, 0.5),
        "a clip's effect names the frame it is on"
    );
    assert_eq!(
        key_of(&inverted, comp, 1.5),
        key_of(&plain, plain_comp, 1.5),
        "and leaves the frames of the next clip alone"
    );

    let mut indexed = inverted.clone();
    let row = &mut Arc::make_mut(&mut indexed).comp_mut(comp).unwrap().layers[0];
    let LayerKind::Sequence { clips } = &mut row.kind else {
        panic!("missing row")
    };
    let source = clips[1].source;
    for second in 2..32 {
        clips.push(Clip::new(
            source,
            Rational::ZERO,
            Rational::new(1, 1).unwrap(),
            Rational::new(second, 1).unwrap(),
            Rational::new(1, 1).unwrap(),
        ));
    }
    assert_eq!(centre(&indexed, comp, 30), cyan);
    let mut quieter = indexed.clone();
    Arc::make_mut(&mut quieter)
        .comp_mut(comp)
        .unwrap()
        .master_volume_db = -12.0;
    assert_eq!(centre(&quieter, comp, 30), cyan);
    let mut moved = quieter.clone();
    let row = &mut Arc::make_mut(&mut moved).comp_mut(comp).unwrap().layers[0];
    let LayerKind::Sequence { clips } = &mut row.kind else {
        panic!("missing row")
    };
    clips[0].place_start = Rational::new(1, 1).unwrap();
    clips[1].place_start = Rational::ZERO;
    assert_eq!(centre(&moved, comp, 30), red);
    assert_eq!(centre(&moved, comp, 90), cyan);
    assert_eq!(centre(&indexed, comp, 30), cyan);

    let (bypassed, bypassed_comp) = two_clips(|c| {
        c.effects
            .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
        c.fx = false;
    });
    assert_eq!(centre(&bypassed, bypassed_comp, 30), red);

    let (multiplied, blend_comp) = two_clips(|c| c.blend = Some(BlendMode::Multiply));
    let dark = centre(&multiplied, blend_comp, 30);
    assert!(dark[0] < red[0] - 20, "red times grey is darker: {dark:?}");
    assert_eq!(centre(&multiplied, blend_comp, 90), red);
    check_matte(&mut r, &inverted, comp);
}

fn check_matte(
    r: &mut lumit_render::headless::HeadlessRenderer,
    inverted: &Arc<Document>,
    comp: Uuid,
) {
    let mut centre = |doc: &Arc<Document>, frame| {
        let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };
    let mut matted = inverted.clone();
    let layers = &mut Arc::make_mut(&mut matted).comp_mut(comp).unwrap().layers;
    layers[0].switches.visible = false;
    layers[1].matte = Some(lumit_core::model::MatteRef {
        layer: layers[0].id,
        channel: lumit_core::model::MatteChannel::Luma,
        inverted: false,
        source: Default::default(),
    });
    let mut bypass = matted.clone();
    let layers = &mut Arc::make_mut(&mut bypass).comp_mut(comp).unwrap().layers;
    let LayerKind::Sequence { clips } = &mut layers[0].kind else {
        unreachable!()
    };
    clips[0].fx = false;
    let original = centre(&bypass, 30);
    assert_ne!(
        centre(&matted, 30),
        original,
        "a luma matte uses the active clip's invert"
    );
    assert_ne!(key_of(&matted, comp, 0.5), key_of(&bypass, comp, 0.5));
    assert_eq!(centre(&matted, 90), original);
    let mut left = matted.clone();
    let layers = &mut Arc::make_mut(&mut left).comp_mut(comp).unwrap().layers;
    let LayerKind::Sequence { clips } = &mut layers[0].kind else {
        unreachable!()
    };
    let two = Rational::new(2, 1).unwrap();
    (clips[0].place_duration, clips[0].source_out) = (two, two);
    let sides = |img: &[u8], w| {
        [
            rgb(img, w, COMP / 8, COMP / 2),
            rgb(img, w, COMP * 7 / 8, COMP / 2),
        ]
    };
    let pixels = |r: &mut lumit_render::headless::HeadlessRenderer, d: &Arc<Document>| {
        let (img, w, _) = r.render_rgba(d, comp, 90, 1.0).unwrap();
        sides(&img, w)
    };
    let bright = centre(&matted, 30);
    let mut overlap = left.clone();
    let LayerKind::Sequence { clips } =
        &mut Arc::make_mut(&mut overlap).comp_mut(comp).unwrap().layers[0].kind
    else {
        unreachable!()
    };
    clips[1].transition =
        lumit_core::sequence::transition::fresh("linear_wipe", None, COMP as f64, COMP as f64);
    let mut other = overlap.clone();
    let LayerKind::Sequence { clips } =
        &mut Arc::make_mut(&mut other).comp_mut(comp).unwrap().layers[0].kind
    else {
        unreachable!()
    };
    let invert = clips[0].effects.pop().unwrap();
    clips[1].effects.push(invert);
    assert_ne!(key_of(&overlap, comp, 1.5), key_of(&other, comp, 1.5));
    let layers = &mut Arc::make_mut(&mut matted).comp_mut(comp).unwrap().layers;
    layers[1].matte.as_mut().unwrap().source = lumit_core::model::LayerInputSource::None;
    assert_eq!(centre(&matted, 30), original);

    let soft = pixels(r, &left);
    assert_eq!(soft[0], soft[1]);
    assert!(soft[0][0] > original[0] && soft[0][0] < bright[0]);
    assert_eq!(pixels(r, &overlap), [original, bright]);
    assert_eq!(pixels(r, &other), [bright, original]);
}

#[test]
fn a_clips_effects_run_on_its_own_picture_through_a_dissolve() {
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let clip = |at: i64, length: i64| {
        Clip::new(
            ClipSource::Comp(Uuid::now_v7()),
            Rational::ZERO,
            second(length),
            second(at),
            second(length),
        )
    };
    let mut first = clip(0, 2);
    first
        .effects
        .push(lumit_core::fx::builtins::instantiate("echo").unwrap());
    let row = layer(
        "row",
        LayerKind::Sequence {
            clips: vec![first, clip(1, 2)].into(),
        },
    );
    let mix = |lt: f64| {
        lumit_core::sequence::effect_stack::worn_at(&Document::new(), &row, lt)
            .and_then(|worn| worn.effects.first()?.float_at("mix", lt))
    };
    assert_eq!(mix(0.5), Some(100.0), "whole before the dissolve");
    assert_eq!(
        mix(1.5),
        None,
        "a time effect runs on its own clip in the dissolve"
    );
    assert_eq!(mix(2.5), None, "and is gone with the clip");

    let invert = lumit_core::fx::builtins::instantiate("invert").unwrap();
    let id = invert.id;
    let (doc, comp) = two_clips(|c| {
        c.effects.push(invert.clone());
        (c.source_out, c.place_duration) = (second(2), second(2));
    });
    let comp = doc.comp(comp).unwrap();
    let draws = lumit_render::build::build_comp_draws(
        &doc,
        comp,
        1.5,
        &Default::default(),
        &mut Vec::new(),
    );
    let row = draws.iter().find(|d| d.layer == comp.layers[0].id).unwrap();
    let lumit_render::draw::DrawSource::Nested { draws: parts, .. } = &row.source else {
        panic!("a dissolve is drawn as a mix");
    };
    assert!(row.fx_ids.is_empty(), "the mix wears no clip's stack");
    assert_eq!(parts[0].fx_ids, [id], "the Invert runs on its own clip");
    assert!(parts[1].fx_ids.is_empty(), "and not on the next");
}

#[test]
fn a_grade_groups_grade_reaches_its_member_and_names_the_frame() {
    use lumit_core::fx::effects::grade_group::{reference, Part};
    use lumit_core::grade::groups::GradeGroup;
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let group = Uuid::now_v7();
    let (member, comp) = two_clips(|c| c.effects.push(reference(group, Part::Pre).unwrap()));
    let with = |pre: Vec<lumit_core::model::EffectInstance>| {
        let mut doc = (*member).clone();
        doc.grade_groups.push(GradeGroup {
            id: group,
            name: "Night".into(),
            pre,
            post: Vec::new(),
            shared: false,
        });
        Arc::new(doc)
    };
    let inverted = with(vec![
        lumit_core::fx::builtins::instantiate("invert").unwrap()
    ]);
    let empty = with(Vec::new());
    let mut centre = |doc: &Arc<Document>, frame: u64| {
        let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };

    let cyan = centre(&inverted, 30);
    assert!(
        cyan[0] < 30 && cyan[1] > 200,
        "the group's Invert reaches the member: {cyan:?}"
    );
    let red = centre(&inverted, 90);
    assert!(
        red[0] > 200 && red[1] < 30,
        "and not the clip after: {red:?}"
    );
    assert_eq!(centre(&empty, 30), red, "an empty group changes nothing");
    assert_eq!(centre(&member, 30), red, "nor does one that has gone");
    assert_ne!(
        key_of(&inverted, comp, 0.5),
        key_of(&empty, comp, 0.5),
        "the group's effects name the member's frame"
    );
}

#[test]
fn a_time_effect_on_a_clip_is_drawn_once() {
    let (doc, comp) = two_clips(|c| {
        c.effects
            .push(lumit_core::fx::builtins::instantiate("echo").unwrap());
    });
    let comp = doc.comp(comp).unwrap();
    let draws = lumit_render::build::build_comp_draws(
        &doc,
        comp,
        0.5,
        &Default::default(),
        &mut Vec::new(),
    );
    assert!(draws.iter().any(|d| d.layer == comp.layers[0].id));
}

#[test]
fn a_time_effect_on_a_clip_reads_no_other_clip() {
    let (doc, comp) = two_clips(|_| {});
    let worn = |name: &str| {
        let mut row = doc.comp(comp).unwrap().layers[0].clone();
        let LayerKind::Sequence { clips } = &mut row.kind else {
            panic!("the first layer is the row");
        };
        let mut effect = lumit_core::fx::builtins::instantiate(name).unwrap();
        for p in effect.params.iter_mut().filter(|p| p.id == "rate") {
            p.value = lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(0.6));
        }
        clips[1].effects.push(effect);
        lumit_core::sequence::effect_stack::worn_at(&doc, &row, 1.2).unwrap()
    };
    let echo = worn("echo");
    let LayerKind::Sequence { clips } = &echo.kind else {
        panic!("a worn row is still a row");
    };
    assert!(clips.len() == 1 && clips[0].place_start == Rational::ONE);
    let held = lumit_core::fx::temporal::effect_time_on(&worn("posterize_time"), 1.2);
    assert_eq!(held, 1.0, "the hold starts no earlier than the clip");
}

#[test]
fn a_clips_effects_are_seen_by_whatever_reads_its_layer() {
    use lumit_core::model::{EffectValue, LayerInputSource, MatteChannel, MatteRef};
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let read = |invert: bool, by_effect: bool| {
        let (doc, comp) = two_clips(|c| {
            if invert {
                c.effects
                    .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
            }
        });
        let mut doc = (*doc).clone();
        for item in &mut doc.items {
            let ProjectItem::Composition(c) = item else {
                continue;
            };
            if c.id != comp {
                continue;
            }
            let mut c2 = (**c).clone();
            let row = c2.layers[0].id;
            c2.layers[0].switches.visible = false;
            if by_effect {
                let mut e = lumit_core::fx::builtins::instantiate("set_matte").unwrap();
                for p in &mut e.params {
                    match (p.id.as_str(), &mut p.value) {
                        ("matte", v) => *v = EffectValue::Layer(Some(row)),
                        ("channel", EffectValue::Choice(v)) => *v = 0,
                        _ => {}
                    }
                }
                c2.layers[1].effects.push(e);
            } else {
                c2.layers[1].matte = Some(MatteRef {
                    layer: row,
                    channel: MatteChannel::Luma,
                    inverted: false,
                    source: LayerInputSource::EffectsAndMasks,
                });
            }
            *c = c2.into();
        }
        (Arc::new(doc), comp)
    };
    for by_effect in [false, true] {
        let (plain, plain_comp) = read(false, by_effect);
        let (inverted, comp) = read(true, by_effect);
        let bypassed = {
            let mut doc = (*inverted).clone();
            for item in &mut doc.items {
                if let ProjectItem::Composition(c) = item {
                    let mut c2 = (**c).clone();
                    for l in &mut c2.layers {
                        if let LayerKind::Sequence { clips } = &mut l.kind {
                            clips.iter_mut().for_each(|c| c.fx = false);
                        }
                    }
                    *c = c2.into();
                }
            }
            Arc::new(doc)
        };
        let mut centre = |doc: &Arc<Document>, comp: Uuid, frame: u64| {
            let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
            rgb(&px, w, COMP / 2, COMP / 2)
        };
        let (red, cyan) = (centre(&plain, plain_comp, 30), centre(&inverted, comp, 30));
        assert!(
            cyan[0] > red[0] + 30,
            "by an effect {by_effect}: red gates {red:?}, cyan {cyan:?}"
        );
        assert_eq!(centre(&inverted, comp, 90), red);
        let names = |t: f64| (key_of(&inverted, comp, t), key_of(&bypassed, comp, t));
        let (on, off) = names(0.5);
        assert_ne!(on, off, "the clip's effect names the frame it gates");
        let (on, off) = names(1.5);
        assert_eq!(on, off, "and leaves the next clip's alone");
    }
}

#[test]
fn a_time_loop_on_a_clip_shows_the_moment_it_loops_to() {
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let shown = |looped: bool| {
        let (doc, comp) = two_clips(|c| {
            if looped {
                let mut e = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
                for p in e.params.iter_mut().filter(|p| p.id == "duration") {
                    p.value = lumit_core::model::EffectValue::Float(
                        lumit_core::anim::Property::fixed(0.25),
                    );
                }
                c.effects.push(e);
            }
        });
        let mut doc = (*doc).clone();
        for item in &mut doc.items {
            let ProjectItem::Composition(c) = item else {
                continue;
            };
            if c.name == "Inner" {
                let mut inner = (**c).clone();
                inner.layers[0].out_point = CompTime(Rational::new(2, 5).unwrap());
                *c = inner.into();
            }
        }
        (Arc::new(doc), comp)
    };
    let mut centre = |(doc, comp): &(Arc<Document>, Uuid)| {
        let (px, w, _) = r.render_rgba(doc, *comp, 54, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };
    let (plain, looped) = (shown(false), shown(true));
    let over = centre(&plain);
    assert!(over[1] > 100, "the picture has gone by then: {over:?}");
    let back = centre(&looped);
    assert!(
        back[0] > 200 && back[1] < 30,
        "the loop shows it again: {back:?}"
    );
}

#[test]
fn a_clips_effect_keeps_its_matte_through_a_transition() {
    use lumit_core::fx::schema::MATTE_PARAM;
    use lumit_core::model::EffectValue;
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let id = Uuid::now_v7();
    let mut invert = lumit_core::fx::builtins::instantiate("invert").unwrap();
    for p in &mut invert.params {
        if p.id == MATTE_PARAM {
            p.value = EffectValue::Layer(Some(id));
        }
    }
    let (doc, comp) = two_clips(|c| {
        c.effects.push(invert.clone());
        (c.source_out, c.place_duration) = (second(2), second(2));
    });
    let wiped = |level: f32| {
        let mut doc = Document::clone(&doc);
        let def = Uuid::from_u128(1);
        doc.items
            .push(solid(def, "level", [level, level, level, 1.0], COMP, COMP));
        let mut gate = layer("gate", LayerKind::Solid { def });
        gate.id = id;
        gate.switches.visible = false;
        let comp = doc.comp_mut(comp).unwrap();
        comp.layers.push(gate);
        let LayerKind::Sequence { clips } = &mut comp.layers[0].kind else {
            panic!("a row");
        };
        let size = f64::from(COMP);
        clips[1].transition =
            lumit_core::sequence::transition::fresh("linear_wipe", None, size, size);
        assert!(clips[1].drawn_transition().is_some());
        Arc::new(doc)
    };
    let (shut, open) = (wiped(0.0), wiped(1.0));
    let mut inverted = |doc: &Arc<Document>| {
        let (px, ..) = r.render_rgba(doc, comp, 75, 1.0).unwrap();
        px.chunks_exact(4)
            .filter(|p| p[0] < 30 && p[1] > 200)
            .count()
    };
    assert!(inverted(&open) > 100, "the outgoing clip is inverted");
    assert_eq!(inverted(&shut), 0, "and a black matte holds it back");
    assert_ne!(key_of(&shut, comp, 1.25), key_of(&open, comp, 1.25));

    let bypassed = |doc: &Arc<Document>| {
        let mut doc = Document::clone(doc);
        doc.comp_mut(comp).unwrap().layers[0].switches.fx = false;
        Arc::new(doc)
    };
    let (shut, open) = (bypassed(&shut), bypassed(&open));
    assert_eq!(inverted(&open), 0, "a bypassed row runs no clip effect");
    assert_eq!(key_of(&shut, comp, 1.25), key_of(&open, comp, 1.25));

    let faded = |doc: &Arc<Document>| {
        let mut doc = Document::clone(doc);
        let comp = doc.comp_mut(comp).unwrap();
        let LayerKind::Sequence { clips } = &mut comp.layers[0].kind else {
            panic!("a row");
        };
        clips[0].effects.clear();
        let size = f64::from(COMP);
        let mut fade =
            lumit_core::sequence::transition::fresh("luma_fade", None, size, size).unwrap();
        for p in fade.params.iter_mut().filter(|p| p.id == MATTE_PARAM) {
            p.value = EffectValue::Layer(Some(id));
        }
        clips[1].transition = Some(fade);
        Arc::new(doc)
    };
    for on in [true, false] {
        let set = |doc: &Arc<Document>| {
            let mut doc = Document::clone(&faded(doc));
            doc.comp_mut(comp).unwrap().layers[0].switches.fx = on;
            key_of(&Arc::new(doc), comp, 1.25)
        };
        assert_ne!(set(&shut), set(&open), "row effects {on}");
    }
}
