//! **A depth plane is drawn in a real render** (docs/impl/addons.md §6.1 and
//! §11 test 8).
//!
//! # In plain terms
//!
//! The unit tests beside this one prove the analysis reads a clip, files its
//! planes and names them; none of them renders anything. This one does. It puts
//! a Depth effect on a layer, files a plane for that layer's source frame under
//! the effect's own id, and pushes the document through the same public entry
//! the Viewer and the exporter use, so it crosses every seam at once: the
//! store, the draw builder's planes carriage, the upload and the pass in
//! `run_ops`.
//!
//! The picture is arranged so the answer is unmissable. A flat white layer
//! fills the frame; the plane is nought on the left half and the top of its
//! range on the right. In Depth view the frame is black on the left and white
//! on the right, nearer being brighter; Invert turns it over; Source view
//! leaves the white layer alone; and a plane filed one frame away leaves it
//! alone too, because outside the analysed span there is nothing to draw.

// A test binary: a failed setup step should stop this test, loudly, and the
// no-panic rule of docs/14 is about the engine's own paths.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{
    Composition, Document, EffectParam, EffectValue, Layer, LayerKind, LinearColour, ProjectItem,
    SolidDef, Switches, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_render::headless::HeadlessRenderer;
use lumit_render::planes::{PlaneKind, PlaneOut};
use std::sync::Arc;
use uuid::Uuid;

const COMP: u32 = 64;
/// The model's own raster, deliberately not the comp's: the draw resamples.
const PLANE: u32 = 16;
const FAR: u32 = 12;
const NEAR: u32 = 52;

fn project(view: u32, invert: bool) -> (Arc<Document>, Uuid, Uuid) {
    let white = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: white,
        name: "white".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: COMP,
        height: COMP,
        extra: serde_json::Map::new(),
    }));

    let mut depth = lumit_core::fx::builtins::instantiate("depth").expect("depth is a built-in");
    for p in &mut depth.params {
        match p.id.as_str() {
            "view" => p.value = EffectValue::Choice(view),
            "invert" => p.value = EffectValue::Bool(invert),
            _ => {}
        }
    }
    let instance = depth.id;

    let mut base = layer("read me", LayerKind::Solid { def: white });
    base.effects = vec![depth];

    let comp = comp_of(vec![base]);
    let comp_id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), comp_id, instance)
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
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn comp_of(layers: Vec<Layer>) -> Composition {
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
        name: "Comp".into(),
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

fn half_plane() -> PlaneOut {
    plane_split_at(PLANE / 2)
}

fn plane_split_at(split: u32) -> PlaneOut {
    let mut data = Vec::with_capacity((PLANE as usize) * (PLANE as usize) * 2);
    for _ in 0..PLANE {
        for x in 0..PLANE {
            let v: u16 = if x < split { 0 } else { u16::MAX };
            data.extend_from_slice(&v.to_le_bytes());
        }
    }
    PlaneOut {
        width: PLANE,
        height: PLANE,
        kind: PlaneKind::Depth,
        data,
    }
}

fn px(rgba: &[u8], w: u32, x: u32) -> [u8; 4] {
    let y = COMP / 2;
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

fn publish(instance: Uuid, frame: i64) {
    publish_plane(instance, frame, half_plane());
}

fn publish_plane(instance: Uuid, frame: i64, plane: PlaneOut) {
    let run = lumit_render::planes::run_from_planes(
        60.0,
        1,
        "Written; depth-test 1.0; ONNX Runtime none",
        &[(frame, plane)],
    )
    .expect("a run");
    lumit_render::planes::publish(instance, run);
}

#[test]
fn a_depth_plane_is_drawn_and_the_effect_passes_through_without_one() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };

    lumit_render::planes::clear();
    let (doc, comp, instance) = project(0, false);
    let (before, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the plain render");
    assert_eq!(
        px(&before, w, FAR)[0],
        255,
        "with nothing analysed the Depth effect changes no pixel"
    );

    publish(instance, 0);
    assert_eq!(lumit_render::planes::span(instance), Some((0, 0)));

    let (drawn, w, h) = r.render_rgba(&doc, comp, 0, 1.0).expect("the depth render");
    assert_eq!((w, h), (COMP, COMP), "rendered at comp size");
    let far = px(&drawn, w, FAR);
    let near = px(&drawn, w, NEAR);
    assert_eq!(far, [0, 0, 0, 255], "the far half is black and opaque");
    assert_eq!(near, [255, 255, 255, 255], "and the near half is white");

    // **Outside the span, passthrough.** A Solid layer's source frame is
    // nought whatever the playhead reads, so the plane is filed one frame away
    // instead of the playhead being moved.
    lumit_render::planes::clear();
    publish(instance, 1);
    let (missed, w, _) = r
        .render_rgba(&doc, comp, 0, 1.0)
        .expect("the passthrough render");
    assert_eq!(
        px(&missed, w, FAR)[0],
        255,
        "a frame outside the analysed span wears a neighbour's plane"
    );
    lumit_render::planes::clear();
}

fn cutting(view: u32, invert: bool) -> (Arc<Document>, Uuid, Uuid) {
    let red = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: red,
        name: "red".into(),
        colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
        width: COMP,
        height: COMP,
        extra: serde_json::Map::new(),
    }));

    let mut cut = lumit_core::fx::builtins::instantiate("remove_background").expect("a built-in");
    for p in &mut cut.params {
        match p.id.as_str() {
            "view" => p.value = EffectValue::Choice(view),
            "invert" => p.value = EffectValue::Bool(invert),
            _ => {}
        }
    }
    let instance = cut.id;

    let mut base = layer("cut me out", LayerKind::Solid { def: red });
    base.effects = vec![cut];

    let comp = comp_of(vec![base]);
    let comp_id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), comp_id, instance)
}

fn half_matte() -> PlaneOut {
    let mut data = Vec::with_capacity((PLANE as usize) * (PLANE as usize));
    for _ in 0..PLANE {
        for x in 0..PLANE {
            data.push(if x < PLANE / 2 { 0u8 } else { 255 });
        }
    }
    PlaneOut {
        width: PLANE,
        height: PLANE,
        kind: PlaneKind::Matte,
        data,
    }
}

fn publish_matte(instance: Uuid) {
    let run = lumit_render::planes::run_from_planes(
        60.0,
        1,
        "Written; rvm-test 1.0; ONNX Runtime none",
        &[(0, half_matte())],
    )
    .expect("a run");
    lumit_render::planes::publish(instance, run);
}

#[test]
fn composite_view_cuts_the_layer_and_matte_view_draws_the_coverage() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };

    lumit_render::planes::clear();
    let (doc, comp, instance) = cutting(0, false);
    let (before, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the plain render");
    assert_eq!(
        px(&before, w, FAR)[0],
        255,
        "with nothing analysed the effect cuts nothing"
    );

    publish_matte(instance);
    let (cut, w, h) = r.render_rgba(&doc, comp, 0, 1.0).expect("the cut render");
    assert_eq!((w, h), (COMP, COMP), "rendered at comp size");
    assert_eq!(
        px(&cut, w, FAR)[0],
        0,
        "the half the matte does not cover is cut away"
    );
    assert_eq!(
        px(&cut, w, NEAR),
        [255, 0, 0, 255],
        "and the half it covers is the layer's own red"
    );

    lumit_render::planes::clear();
    let (doc, comp, instance) = cutting(0, true);
    publish_matte(instance);
    let (turned, w, _) = r
        .render_rgba(&doc, comp, 0, 1.0)
        .expect("the inverted render");
    assert_eq!(
        px(&turned, w, FAR),
        [255, 0, 0, 255],
        "inverted, the far half"
    );
    assert_eq!(px(&turned, w, NEAR)[0], 0);

    lumit_render::planes::clear();
    let (doc, comp, instance) = cutting(1, false);
    publish_matte(instance);
    let (shown, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the matte render");
    assert_eq!(px(&shown, w, FAR), [0, 0, 0, 255], "no coverage is black");
    assert_eq!(
        px(&shown, w, NEAR),
        [255, 255, 255, 255],
        "and all of it is white"
    );
    lumit_render::planes::clear();
}

#[test]
fn a_layer_read_as_a_matte_source_draws_its_own_plane() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    lumit_render::planes::clear();

    let white = Uuid::now_v7();
    let red = Uuid::now_v7();
    let mut doc = Document::new();
    for (id, name, colour) in [
        (white, "white", LinearColour([1.0, 1.0, 1.0, 1.0])),
        (red, "red", LinearColour([1.0, 0.0, 0.0, 1.0])),
    ] {
        doc.items.push(ProjectItem::Solid(SolidDef {
            id,
            name: name.into(),
            colour,
            width: COMP,
            height: COMP,
            extra: serde_json::Map::new(),
        }));
    }

    let mut depth = lumit_core::fx::builtins::instantiate("depth").expect("depth is a built-in");
    let instance = depth.id;
    for p in &mut depth.params {
        if p.id == "view" {
            p.value = EffectValue::Choice(0);
        }
    }
    let mut source = layer("the depth", LayerKind::Solid { def: white });
    source.effects = vec![depth];
    let source_id = source.id;

    let mut set_matte = lumit_core::fx::builtins::instantiate("set_matte").expect("a built-in");
    match set_matte.params.iter_mut().find(|p| p.id == "matte") {
        Some(p) => p.value = EffectValue::Layer(Some(source_id)),
        None => set_matte.params.push(EffectParam::new(
            "matte",
            EffectValue::Layer(Some(source_id)),
        )),
    }
    assert_eq!(
        set_matte.layer_ref("matte"),
        Some(source_id),
        "the consumer is not pointed at the depth layer"
    );
    let mut consumer = layer("the consumer", LayerKind::Solid { def: red });
    consumer.effects = vec![set_matte];

    let nested = comp_of(vec![layer("inside", LayerKind::Solid { def: white })]);
    let mut from_a_comp = source.clone();
    from_a_comp.kind = LayerKind::Precomp { comp: nested.id };
    let small = comp_of(vec![consumer.clone(), from_a_comp]);
    let small_id = small.id;
    let comp = comp_of(vec![consumer, source]);
    let comp_id = comp.id;
    for comp in [comp, nested, small] {
        doc.items.push(ProjectItem::Composition(comp.into()));
    }
    let doc = Arc::new(doc);

    publish(instance, 0);
    let (cut, w, _) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("the render");
    assert_eq!(
        px(&cut, w, NEAR),
        [255, 0, 0, 255],
        "the near half kept the consuming layer"
    );
    assert_eq!(
        px(&cut, w, FAR),
        [0, 0, 0, 255],
        "the far half is still red, so the referenced layer's own plane did \
         not reach its stack"
    );

    publish_plane(instance, 0, plane_split_at(PLANE / 4));
    let small = lumit_render::plan::Quality {
        auto_res: true,
        display_scale: 0.5,
        ..Default::default()
    };
    let shown = r.render_preview(&doc, small_id, 0, small, 1.0);
    let (half, w, h) = shown.expect("the render");
    let row = |x: u32| ((h / 2 * w + x) * 4) as usize;
    let at = |x: u32| half[row(x)..row(x) + 3].to_vec();
    assert_eq!(
        (at(w * 3 / 8), at(w / 8)),
        (at(w - 4), at(1)),
        "a comp's plane is as large as its picture at half size"
    );
    assert_ne!(at(1), at(w - 4));
    lumit_render::planes::clear();
}

fn graph_cutting(size: u32) -> (Arc<Document>, Uuid, Uuid) {
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};

    let red = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: red,
        name: "red".into(),
        colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
        width: size,
        height: size,
        extra: serde_json::Map::new(),
    }));

    let cut = lumit_core::fx::builtins::instantiate("remove_background").expect("a built-in");
    let instance = cut.id;
    // A box between the Read and the one that cuts, so the file is found
    // through it rather than only beside it.
    let pass = lumit_core::fx::builtins::instantiate("transform").expect("a built-in");
    let (read, through, out) = (Uuid::now_v7(), pass.id, Uuid::now_v7());
    let wire = |from: Uuid, to: Uuid| GraphEdge {
        from,
        from_port: "output".into(),
        to,
        to_port: "input".into(),
    };

    let mut comp = comp_of(Vec::new());
    comp.graph = Some(CompGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        nodes: vec![
            GraphNode::Read {
                id: read,
                item: red,
                custom_name: None,
            },
            GraphNode::Fx(pass),
            GraphNode::Fx(cut),
            GraphNode::Output { id: out },
        ],
        edges: vec![
            wire(read, through),
            wire(through, instance),
            wire(instance, out),
        ],
        layout: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    });
    let comp_id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), comp_id, instance)
}

/// **A Remove background box in a node graph cuts by the matte of the file its
/// picture comes from**, and lays that matte where the file's picture is.
///
/// A box has no layer, so nothing used to carry a matte to it: Analyse did
/// nothing and the box passed its picture through. Here the picture is a red
/// solid read through one box into the one that cuts, and the coverage is
/// nothing on the left and everything on the right, as it is for the layer
/// above.
///
/// The second half is the placement. A Read lays its item centred at its own
/// size, so a solid half the frame's width sits in the middle of it, and the
/// matte made from that solid has to sit there with it: the cut falls down the
/// middle of the solid, which is the middle of the frame, and not down the
/// middle of some stretched copy.
#[test]
fn a_box_in_a_node_graph_cuts_by_the_matte_of_the_file_behind_it() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };

    lumit_render::planes::clear();
    let (doc, comp, instance) = graph_cutting(COMP);
    let (before, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the plain render");
    assert_eq!(px(&before, w, FAR), [255, 0, 0, 255]);

    publish_matte(instance);
    let (cut, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the cut render");
    assert_eq!(
        px(&cut, w, FAR)[0],
        0,
        "the half the matte does not cover is cut away"
    );
    assert_eq!(
        px(&cut, w, NEAR),
        [255, 0, 0, 255],
        "and the half it covers is the solid's own red"
    );

    lumit_render::planes::clear();
    let (doc, comp, instance) = graph_cutting(COMP / 2);
    publish_matte(instance);
    let (placed, w, _) = r
        .render_rgba(&doc, comp, 0, 1.0)
        .expect("the placed render");
    assert_eq!(
        px(&placed, w, COMP / 2 - 8)[0],
        0,
        "the solid's left half is cut, where the solid is"
    );
    assert_eq!(
        px(&placed, w, COMP / 2 + 8),
        [255, 0, 0, 255],
        "and its right half is kept"
    );
    lumit_render::planes::clear();
}

/// A model that covers the right half of the sixth frame it is shown and
/// nothing of any other, so a matte drawn on the wrong frame cannot pass.
struct SixthFrame(usize);

impl lumit_render::planes::PlaneModel for SixthFrame {
    fn run(
        &mut self,
        _: &[u8],
        w: u32,
        h: u32,
    ) -> Result<PlaneOut, lumit_render::planes::PlaneFailure> {
        assert_eq!((w, h), (COMP, COMP), "the comp is read at its own size");
        self.0 += 1;
        let mut out = half_matte();
        if self.0 != 6 {
            out.data.fill(0);
        }
        Ok(out)
    }

    fn made_with(&self) -> String {
        "Written; rvm-test 1.0; ONNX Runtime none".into()
    }
}

#[test]
fn a_precomp_layer_is_cut_by_the_matte_of_its_nested_comp() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    lumit_render::planes::clear();

    let (inner_doc, nested, _) = cutting(0, false);
    let mut doc = (*inner_doc).clone();
    for item in &mut doc.items {
        if let ProjectItem::Composition(comp) = item {
            let comp = Arc::make_mut(comp);
            comp.layers[0].effects.clear();
            comp.duration = Duration(Rational::new(1, 5).unwrap());
        }
    }
    let cut = lumit_core::fx::builtins::instantiate("remove_background").expect("a built-in");
    let instance = cut.id;
    let mut precomp = layer("the precomp", LayerKind::Precomp { comp: nested });
    precomp.start_offset = CompTime(Rational::new(1, 2).unwrap());
    precomp.effects = vec![cut.clone()];
    let outer = comp_of(vec![precomp]);
    let outer_id = outer.id;
    doc.items.push(ProjectItem::Composition(outer.into()));
    let doc = Arc::new(doc);

    let job = lumit_render::planes::job_for_comp(&cut, Arc::clone(&doc), nested, true)
        .expect("a planes-tier effect");
    let never = std::sync::atomic::AtomicBool::new(false);
    let (run, _) = lumit_render::planes::analyse(job, None, &mut SixthFrame(0), &never, &|_| {})
        .expect("the nested comp was read");
    assert_eq!((run.first_frame, run.last_frame), (0, 11), "every frame");
    lumit_render::planes::publish(instance, run);

    let (cut, w, _) = r.render_rgba(&doc, outer_id, 35, 1.0).expect("the render");
    assert_eq!(px(&cut, w, FAR)[0], 0, "the uncovered half is cut away");
    assert_eq!(
        px(&cut, w, NEAR),
        [255, 0, 0, 255],
        "the covered half is kept"
    );

    let (next, w, _) = r.render_rgba(&doc, outer_id, 36, 1.0).expect("the render");
    assert_eq!(
        px(&next, w, NEAR)[0],
        0,
        "the next frame wears its own matte"
    );
    lumit_render::planes::clear();
}

fn flat(kind: PlaneKind, half: impl Fn(u32) -> bool) -> PlaneOut {
    let mut data = Vec::new();
    for _ in 0..PLANE {
        for x in 0..PLANE {
            let v = if half(x) { 0.5 } else { 0.0 };
            match kind {
                PlaneKind::Matte => data.push((v * 255.0) as u8),
                PlaneKind::Depth => {
                    data.extend_from_slice(&((v * 65535.0) as u16).to_le_bytes());
                }
            }
        }
    }
    PlaneOut {
        width: PLANE,
        height: PLANE,
        kind,
        data,
    }
}

#[test]
fn a_soft_plane_keeps_its_own_values() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let half = |v: u8| assert!((186..=190).contains(&v), "half came out as {v}");
    lumit_render::planes::clear();
    let (doc, comp, instance) = project(0, false);
    publish_plane(instance, 0, flat(PlaneKind::Depth, |_| true));
    let (depth, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the depth");
    half(px(&depth, w, NEAR)[0]);

    let (doc, comp, instance) = cutting(0, false);
    publish_plane(instance, 0, flat(PlaneKind::Matte, |_| true));
    let (cut, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the cut");
    half(px(&cut, w, NEAR)[0]);

    let (doc, comp, instance) = graph_cutting(COMP);
    publish_plane(instance, 0, flat(PlaneKind::Matte, |_| true));
    let (boxed, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the box");
    half(px(&boxed, w, NEAR)[0]);
    lumit_render::planes::clear();
}

#[test]
fn a_matte_below_a_time_effect_is_the_layers_own_frame_where_the_layer_is() {
    use lumit_core::anim::Property;
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for time_effect in ["echo", "timewarp"] {
        lumit_render::planes::clear();
        let (inner_doc, nested, _) = cutting(0, false);
        let mut doc = (*inner_doc).clone();
        for item in &mut doc.items {
            if let ProjectItem::Composition(comp) = item {
                Arc::make_mut(comp).layers[0].effects.clear();
            }
        }
        let cut = lumit_core::fx::builtins::instantiate("remove_background").expect("a built-in");
        let above = lumit_core::fx::builtins::instantiate(time_effect).expect("a built-in");
        let instance = cut.id;
        let mut precomp = layer("moved", LayerKind::Precomp { comp: nested });
        let half = f64::from(COMP) / 2.0;
        precomp.transform.anchor_x = Property::fixed(half);
        precomp.transform.anchor_y = Property::fixed(half);
        precomp.transform.position_x = Property::fixed(half * 1.5);
        precomp.transform.position_y = Property::fixed(half);
        precomp.transform.scale_x = Property::fixed(50.0);
        precomp.transform.scale_y = Property::fixed(50.0);
        precomp.effects = vec![above, cut];
        let outer = comp_of(vec![precomp]);
        let outer_id = outer.id;
        doc.items.push(ProjectItem::Composition(outer.into()));
        let doc = Arc::new(doc);

        let now = 12;
        let shown = if time_effect == "timewarp" { 6 } else { now };
        let empty = || {
            let mut out = half_matte();
            out.data.fill(0);
            out
        };
        let frames: Vec<_> = (0..=now)
            .map(|f| (f, if f == shown { half_matte() } else { empty() }))
            .collect();
        let run = lumit_render::planes::run_from_planes(
            60.0,
            1,
            "Written; rvm-test 1.0; ONNX Runtime none",
            &frames,
        )
        .expect("a run");
        lumit_render::planes::publish(instance, run);
        let (cut, w, _) = r
            .render_rgba(&doc, outer_id, now as u64, 1.0)
            .expect("the render");
        assert_eq!(px(&cut, w, 40)[0], 0, "{time_effect}: its left half is cut");
        assert!(
            px(&cut, w, 56)[0] > 250,
            "{time_effect}: its right half stays"
        );
    }
    lumit_render::planes::clear();
}
