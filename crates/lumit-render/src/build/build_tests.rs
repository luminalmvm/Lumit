use crate::build::build_comp_draws;
use crate::build::render_below_at_tests::comp_with;
use crate::decode::CompLayerPixels;
use crate::draw::DrawSource;
use lumit_core::edits::base_layer;
use lumit_core::model::{
    Composition, Document, Layer, LayerKind, LinearColour, Switches, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use std::collections::HashMap;
use uuid::Uuid;

mod follow;
mod light_expressions;
mod proximity;
mod puppet_reference;
mod text_points;

#[test]
fn collapsed_precomp_splices_inner_draws_with_parent_placement() {
    use lumit_core::model::{ProjectItem, TextDocument};
    let text_layer = || {
        base_layer(
            "inner".into(),
            LayerKind::Text {
                document: TextDocument {
                    text: "hi".into(),
                    expression: None,
                    keys: None,
                    number: None,
                    size: 24.0,
                    fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
                    path: None,
                    path_offset: lumit_core::anim::Property::zero(),
                    animators: Vec::new(),
                    style: Default::default(),
                    paragraph: Default::default(),
                    captions: None,
                    extra: serde_json::Map::new(),
                },
            },
            Rational::new(10, 1).unwrap(),
            TransformGroup::default(),
        )
    };
    let mut nested = comp_with(60, vec![text_layer()]);
    (nested.width, nested.height) = (640, 360);
    nested.background = LinearColour::BLACK;
    let nested_id = nested.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(nested.into()));

    let mut pre_layer = text_layer();
    pre_layer.kind = LayerKind::Precomp { comp: nested_id };
    pre_layer.switches.collapse = true;
    pre_layer.transform.position_x = lumit_core::anim::Property::fixed(100.0);
    pre_layer.transform.scale_x = lumit_core::anim::Property::fixed(200.0);
    let mut parent = comp_with(60, vec![pre_layer.clone()]);
    (parent.width, parent.height) = (1920, 1080);
    let map: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let mut visited = vec![parent.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &parent,
        0.0,
        &map,
        &mut visited,
    );
    assert_eq!(draws.len(), 1);
    // Its words are drawn as large as the collapsed layer shows them.
    let DrawSource::Pixels { tex_w, .. } = &draws[0].source else {
        panic!("a collapsed Precomp's text is spliced in as pixels");
    };
    assert!((*tex_w as f32 - 2.0 * draws[0].natural_size.0).abs() <= 2.0);
    let tr = &pre_layer.transform;
    let expect = lumit_gpu::composite::place_matrix(
        (
            tr.position_x.value_at(0.0) as f32,
            tr.position_y.value_at(0.0) as f32,
        ),
        (
            tr.anchor_x.value_at(0.0) as f32,
            tr.anchor_y.value_at(0.0) as f32,
        ),
        (
            tr.scale_x.value_at(0.0) as f32,
            tr.scale_y.value_at(0.0) as f32,
        ),
        0.0,
        0.0,
        0.0,
        0.0,
    );
    assert_eq!(draws[0].pre, Some(expect));

    // Switch off → the Nested intermediate as before, no pre. The
    // intermediate clears to nothing, never to the nested comp's own
    // background colour: the nested comp here is opaque black, and a
    // Precomp that painted that black over the parent's stack would be the
    // "precomps go black where they should be see-through" bug.
    let mut off = parent.clone();
    off.layers[0].switches.collapse = false;
    let mut visited = vec![off.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &off,
        0.0,
        &map,
        &mut visited,
    );
    assert_eq!(draws.len(), 1);
    let DrawSource::Nested { background, .. } = &draws[0].source else {
        panic!("an uncollapsed Precomp renders to an intermediate");
    };
    assert_eq!(*background, [0.0, 0.0, 0.0, 0.0]);
    assert!(draws[0].pre.is_none());

    // Paint does the same, and the strokes ride the Nested draw so the
    // realiser can stamp them into the picture it makes. Before
    // this they were built, carried nowhere, and dropped: the brush left a
    // Timeline row and no pixels.
    let mut painted = parent.clone();
    painted.layers[0]
        .paint
        .push(lumit_core::paint::PaintStroke::new(
            "Brush 1",
            vec![(5.0, 5.0)],
        ));
    let mut visited = vec![painted.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &painted,
        0.0,
        &map,
        &mut visited,
    );
    assert_eq!(draws.len(), 1);
    let DrawSource::Nested { paint, .. } = &draws[0].source else {
        panic!("paint forces the intermediate a stroke needs to land in");
    };
    assert_eq!(paint.len(), 1, "the stroke travels with the draw");
}

#[test]
fn a_live_adjustment_layer_emits_a_staging_draw() {
    let solid_def = Uuid::now_v7();
    let base = base_layer(
        "under".into(),
        LayerKind::Solid { def: solid_def },
        Rational::new(10, 1).unwrap(),
        TransformGroup::default(),
    );
    let mut adj = base.clone();
    adj.id = Uuid::now_v7();
    adj.name = "adjust".into();
    adj.kind = LayerKind::Adjustment;
    adj.effects
        .push(lumit_core::fx::builtins::instantiate("saturation").unwrap());
    adj.masks
        .push(lumit_core::mask::Mask::rectangle(0.0, 0.0, 960.0, 1080.0));
    let mut doc = Document::new();
    doc.items.push(lumit_core::model::ProjectItem::Solid(
        lumit_core::model::SolidDef {
            id: solid_def,
            name: "red".into(),
            colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
            width: 1920,
            height: 1080,
            extra: serde_json::Map::new(),
        },
    ));
    let mut comp = comp_with(60, vec![adj, base]);
    (comp.width, comp.height) = (1920, 1080);
    let map: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let mut visited = vec![comp.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &comp,
        0.0,
        &map,
        &mut visited,
    );
    assert_eq!(draws.len(), 2);
    assert!(matches!(draws[0].source, DrawSource::Pixels { .. }));
    assert!(matches!(draws[1].source, DrawSource::Adjust));
    assert_eq!(draws[1].natural_size, (1920.0, 1080.0));
    assert_eq!(draws[1].fx.len(), 1);
    let (_, cov_w, cov_h) = draws[1].mask_cov.as_ref().unwrap();
    assert_eq!((*cov_w, *cov_h), (1920, 1080));

    comp.layers[0].switches.fx = false;
    let mut visited = vec![comp.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &comp,
        0.0,
        &map,
        &mut visited,
    );
    assert_eq!(draws.len(), 1, "a dead adjustment stack must not stage");
    assert!(matches!(draws[0].source, DrawSource::Pixels { .. }));
}

/// A puppet pin carries the layer's pixels with it, at the same seam paint and
/// masks act on (docs/impl/puppet.md §3, PU2) — checked where the pixels are
/// made rather than through a GPU.
///
/// One pin, so the solve short-circuits to a pure translation (§2.3) and the
/// mark it drags is exactly eight pixels lower — an end-to-end assertion with
/// no tolerance in it.
#[test]
fn a_puppet_pin_carries_the_layers_pixels() {
    let solid_id = Uuid::now_v7();
    let mut layer = base_layer(
        "solid".into(),
        LayerKind::Solid { def: solid_id },
        Rational::new(10, 1).unwrap(),
        TransformGroup::default(),
    );
    let mut stroke = lumit_core::paint::PaintStroke::new("Brush 1", vec![(20.0, 20.0)]);
    stroke.width = 6.0;
    stroke.colour = LinearColour([1.0, 0.0, 0.0, 1.0]);
    layer.paint.push(stroke);

    let key = |t: i64, value: f64| lumit_core::anim::Keyframe {
        time: Rational::new(t, 1).unwrap(),
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    let mut block = lumit_core::puppet::PuppetBlock::new(Rational::ZERO);
    block.density = 8.0;
    let mut pin = lumit_core::puppet::PuppetPin::new(
        lumit_core::puppet::PuppetPinKind::Position,
        "Pin 1",
        20.0,
        20.0,
    );
    pin.y.animation = lumit_core::anim::Animation::Keyframed(vec![key(0, 20.0), key(1, 28.0)]);
    block.pins.push(pin);
    layer.puppet = Some(block);

    let mut comp = comp_with(60, vec![layer]);
    (comp.width, comp.height) = (40, 40);
    let mut doc = Document::new();
    doc.items.push(lumit_core::model::ProjectItem::Solid(
        lumit_core::model::SolidDef {
            id: solid_id,
            name: "White".into(),
            colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
            width: 40,
            height: 40,
            extra: serde_json::Map::new(),
        },
    ));
    doc.items.push(lumit_core::model::ProjectItem::Composition(
        comp.clone().into(),
    ));

    let map: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let one_second = |t: f64| {
        let mut visited = vec![comp.id];
        let draws = build_comp_draws(
            &std::sync::Arc::new(doc.clone()),
            &comp,
            t,
            &map,
            &mut visited,
        );
        let DrawSource::Pixels { rgba, tex_w, .. } = &draws[0].source else {
            panic!("a solid draws pixels");
        };
        let [left, top] = rgba.margin();
        let w = *tex_w + left * 2;
        let rgba = rgba.clone();
        move |x: u32, y: u32| {
            let i = (((y + top) * w + x + left) as usize) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        }
    };

    let at_rest = one_second(0.0);
    assert_eq!(at_rest(20, 20), [255, 0, 0, 255], "the mark, unmoved");

    let dragged = one_second(1.0);
    assert_eq!(
        dragged(20, 28),
        [255, 0, 0, 255],
        "the pin dragged the mark eight pixels down with it"
    );
    assert_eq!(
        dragged(20, 20),
        [255, 255, 255, 255],
        "and left white where it used to be"
    );
}

/// **The matte list is 1:1 with the ops that will consume it** (the
/// one-predicate/one-order rule with its second predicate).
///
/// Two ways the build side can drift from `run_ops` and neither shows as an
/// error — both show as a matte driving the wrong effect:
///
/// - a **bypassed** effect resolves to no op, so it must fill no slot;
/// - an **orchestration-only** effect (Posterize time) carries a Matte row like
///   everything else, but resolves to no op either — it changes what *time* the
///   layers below render at, and there is no per-pixel pass to dissolve.
///
/// So the assertion is the invariant itself: as many matte slots as the resolve
/// produces ops *that carry the pair* — which is the very rule `run_ops`
/// advances its counter by, and the opted-out Depth of field below is here to
/// hold both sides to it. A bound row lands as its own slot, an unset one as
/// `Absent`, and "this layer" as `ThisLayer`.
#[test]
fn the_matte_list_is_one_slot_per_resolved_op() {
    let solid_def = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(lumit_core::model::ProjectItem::Solid(
        lumit_core::model::SolidDef {
            id: solid_def,
            name: "red".into(),
            colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
            width: 64,
            height: 64,
            extra: serde_json::Map::new(),
        },
    ));
    let mut layer = base_layer(
        "under".into(),
        LayerKind::Solid { def: solid_def },
        Rational::new(10, 1).unwrap(),
        TransformGroup::default(),
    );
    let mut bypassed = lumit_core::fx::builtins::instantiate("saturation").unwrap();
    bypassed.enabled = false;
    let mut pointed = lumit_core::fx::builtins::instantiate("glow").unwrap();
    for p in &mut pointed.params {
        if p.id == lumit_core::fx::schema::MATTE_PARAM {
            p.value = lumit_core::model::EffectValue::Layer(Some(layer.id));
        }
    }
    layer.effects = vec![
        lumit_core::fx::builtins::instantiate("blur").unwrap(),
        bypassed,
        lumit_core::fx::builtins::instantiate("posterize_time").unwrap(),
        pointed,
        // Claims the matte under its own older id: still one slot on
        // the one carriage, filled from `depth` rather than `matte`.
        lumit_core::fx::builtins::instantiate("dof").unwrap(),
    ];

    let mut comp = comp_with(60, vec![layer]);
    (comp.width, comp.height) = (64, 64);
    let map: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let mut visited = vec![comp.id];
    let draws = build_comp_draws(&std::sync::Arc::new(doc), &comp, 0.0, &map, &mut visited);
    let held = draws.first().expect("one layer, one draw");
    let DrawSource::Nested { draws: inside, .. } = &held.source else {
        panic!("a held layer is drawn as a picture");
    };
    let drawn = inside.first().expect("the layer, inside");
    let want = drawn
        .fx
        .iter()
        .filter(|op| op.def.schema().matte.param().is_some())
        .count();
    assert_eq!(
        drawn.mattes.len(),
        want,
        "one matte slot per resolved op that declares a matte — no more, no \
         fewer ({} ops in all)",
        drawn.fx.len()
    );
    // Blur (unset), Glow (this layer), Depth of field (unset `depth`): three
    // ops, three slots, and the DoF's comes off the SAME list even though its
    // parameter is called something else — that is the one carriage, and a
    // DoF that fell out of this list would shift the glow's slot onto it.
    assert!(
        matches!(
            drawn.mattes.as_slice(),
            [
                crate::draw::LayerInputDraw::Absent,
                crate::draw::LayerInputDraw::ThisLayer,
                crate::draw::LayerInputDraw::Absent,
            ]
        ),
        "the bypassed and orchestration-only effects fill no slot, and the \
         effects that claim the matte themselves are on the same list: {:?} \
         slots for {} ops",
        drawn.mattes.len(),
        drawn.fx.len()
    );
}

// Regression: a Blend or Flow in-between read the plane of its first source
// frame alone, so Depth stepped while the picture moved smoothly.
#[test]
fn a_blended_frame_reads_the_mix_of_its_two_planes() {
    use crate::planes::{PlaneKind, PlaneOut};
    let depth = lumit_core::fx::builtins::instantiate("depth").unwrap();
    let plane = |v: u16| PlaneOut {
        width: 1,
        height: 1,
        kind: PlaneKind::Depth,
        data: v.to_le_bytes().to_vec(),
    };
    let run =
        crate::planes::run_from_planes(30.0, 2, "t", &[(0, plane(0)), (1, plane(1000))]).unwrap();
    crate::planes::publish(depth.id, run);
    let read = |blend| {
        let p = crate::planes::blend::plane_blended(depth.id, 0, blend).unwrap();
        (u16::from_le_bytes([p.3[0], p.3[1]]), p.4)
    };
    let (alone, c0) = read(None);
    let (mixed, c1) = read(Some((1, 0.25)));
    assert_eq!((alone, mixed), (0, 250));
    assert_ne!(c0, c1, "the texture memo must tell the mix from the frame");
    crate::planes::forget(&[depth.id]);
}
