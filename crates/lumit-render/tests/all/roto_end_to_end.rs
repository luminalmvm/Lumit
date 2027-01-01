//! **A propagated matte cuts a layer in a real render** (docs/impl/roto.md
//! §5 and §10 item 7).
//!
//! # In plain terms
//!
//! The unit tests either side of this one prove half the story each. The
//! `lumit-render::roto` tests prove the propagation job produces mattes, caches
//! them, and copies rather than re-solves what a correction did not touch; the
//! `lumit-core::roto` tests prove which frames an edit invalidates. Neither
//! renders anything.
//!
//! This one does. It puts a Roto brush on a layer, files a matte for that
//! layer's source frame under the effect's own id, and pushes the document
//! through the same public entry the Viewer and the exporter use
//! (`HeadlessRenderer::render_rgba`, the one comp walk there is). So it crosses
//! every seam at once: the store, the draw builder's roto carriage, the upload,
//! and the pass in `run_ops`.
//!
//! The picture is arranged so the answer is unmissable. A flat white layer fills
//! the frame; the matte is solid on the left half and empty on the right. Where
//! the matte is solid the layer is opaque and the frame is white; where it is
//! empty the layer is cut away entirely and the frame is the comp's own black
//! background. And a **second render with the matte filed one frame away**
//! proves the passthrough: outside the propagated span the layer is whole, not
//! wearing a neighbour's matte.

// A test binary: a failed setup step should stop this test, loudly, and the
// no-panic rule of docs/14 is about the engine's own paths.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{
    Composition, Document, EffectValue, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
    Switches, TransformGroup,
};
use lumit_core::roto::{RotoBlock, RotoStroke, RotoStrokeKind};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const COMP: u32 = 64;
const KEPT: u32 = 12;
const CUT: u32 = 52;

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

fn project() -> (Arc<Document>, Uuid, Uuid) {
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

    let mut brush =
        lumit_core::fx::builtins::instantiate("roto_brush").expect("roto brush is a built-in");
    // Stroked, so the frame key stamps a chain hash and the panel would offer
    // Propagate. The strokes themselves are not read here — the matte is filed
    // directly, exactly as the bridge's own tests file a camera solve.
    brush.roto = Some(RotoBlock {
        base_frame: Some(0),
        strokes: vec![RotoStroke {
            id: Uuid::now_v7(),
            points: vec![(4.0, 32.0), (20.0, 32.0)],
            radius: 3.0,
            kind: RotoStrokeKind::Foreground,
            frame: 0,
        }],
        prompts: Vec::new(),
    });
    let instance = brush.id;

    let mut base = layer("cut me", LayerKind::Solid { def: white });
    base.effects = vec![brush];

    let comp = comp_of("Comp", vec![base]);
    let comp_id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), comp_id, instance)
}

fn half_matte() -> Vec<u8> {
    (0..COMP)
        .flat_map(|_| (0..COMP).map(|x| if x < COMP / 2 { 255u8 } else { 0 }))
        .collect()
}

fn px(rgba: &[u8], w: u32, x: u32) -> [u8; 4] {
    let y = COMP / 2;
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn a_propagated_matte_cuts_the_layer_it_sits_on_and_passes_through_outside_its_span() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (doc, comp, instance) = project();

    lumit_render::roto::clear();
    let (before, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the plain render");
    assert_eq!(
        px(&before, w, CUT)[0],
        255,
        "with nothing propagated the Roto brush changes no pixel"
    );

    let run =
        lumit_render::roto::run_from_planes(COMP, COMP, 60.0, 1, &[(0, [1u8; 32], half_matte())])
            .expect("a run");
    lumit_render::roto::publish(instance, run);
    assert_eq!(lumit_render::roto::span(instance), Some((0, 0)));

    let (cut, w, h) = r
        .render_rgba(&doc, comp, 0, 1.0)
        .expect("the matted render");
    assert_eq!((w, h), (COMP, COMP), "rendered at comp size");
    let kept = px(&cut, w, KEPT);
    let gone = px(&cut, w, CUT);
    assert_eq!(
        kept[0], 255,
        "where the matte is solid the layer is untouched"
    );
    assert_eq!(
        gone,
        [0, 0, 0, 255],
        "where the matte is empty the layer is cut away and the comp's own \
         background shows through"
    );

    // **Every stroke undone.** The run stays in the store, but the brush has
    // no strokes any more, so the layer comes back whole.
    let base_alone = RotoBlock {
        base_frame: Some(0),
        ..RotoBlock::default()
    };
    for left in [None, Some(base_alone)] {
        let mut undone = (*doc).clone();
        for item in &mut undone.items {
            if let ProjectItem::Composition(c) = item {
                let c = Arc::make_mut(c);
                c.layers[0].effects[0].roto = left.clone();
            }
        }
        let (bare, w, _) = r
            .render_rgba(&Arc::new(undone), comp, 0, 1.0)
            .expect("the render with every stroke undone");
        assert_eq!(
            px(&bare, w, CUT)[0],
            255,
            "with every stroke undone the old matte no longer cuts"
        );
    }

    // **Outside the span, passthrough.** A Solid layer's source frame is nought
    // at every comp time — it is the same picture throughout — so the span is
    // moved rather than the playhead: a run holding only frame 5 has nothing to
    // say about the frame being drawn, and the layer must come back whole. Never
    // the nearest matte held over, which would be a wrong answer wearing a right
    // one's face.
    let elsewhere =
        lumit_render::roto::run_from_planes(COMP, COMP, 60.0, 8, &[(5, [2u8; 32], half_matte())])
            .expect("a run");
    lumit_render::roto::publish(instance, elsewhere);
    assert_eq!(lumit_render::roto::span(instance), Some((5, 5)));
    let (outside, w, _) = r
        .render_rgba(&doc, comp, 0, 1.0)
        .expect("a frame outside the span");
    assert_eq!(
        px(&outside, w, CUT)[0],
        255,
        "a frame outside the propagated span renders passthrough"
    );

    lumit_render::roto::clear();
}

/// A matte on the left quarter of the frame only, solid and then half, so a
/// crop round the centre or a darkened edge shows as a different picture.
fn quarter_matte() -> Vec<u8> {
    (0..COMP)
        .flat_map(|_| (0..COMP).map(|x| [255u8, 128, 0, 0][(x / 8).min(3) as usize]))
        .collect()
}

/// **A matte cuts the same place when the Viewer decodes the footage smaller.**
///
/// The matte is filed at the file's own size and the preview tiers decode
/// below it, so the matte has to be scaled to the decode rather than cut
/// round its centre.
#[test]
fn a_matte_cuts_the_same_place_at_a_reduced_preview_size() {
    use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
    use lumit_core::model::{FootageItem, MediaRef};
    use lumit_core::ops::{apply, Op};
    use lumit_render::plan::Quality;

    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("white.png");
    {
        let out = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
        let mut png = png::Encoder::new(out, COMP, COMP);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        let white = vec![255u8; (COMP * COMP * 4) as usize];
        png.write_header()
            .unwrap()
            .write_image_data(&white)
            .unwrap();
    }

    let mut doc = Document::new();
    let settings = CompSettings {
        width: COMP,
        height: COMP,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        background: [0.0, 0.0, 0.0, 1.0],
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let item = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "white.png".into(),
        media: MediaRef {
            relative_path: "white.png".into(),
            absolute_path: file.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let mut footage = base_layer(
        "cut me".into(),
        LayerKind::Footage { item },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(f64::from(COMP), f64::from(COMP), COMP, COMP),
    );
    let mut brush = lumit_core::fx::builtins::instantiate("roto_brush").unwrap();
    brush.roto = Some(RotoBlock {
        base_frame: Some(0),
        strokes: vec![RotoStroke {
            id: Uuid::now_v7(),
            points: vec![(4.0, 32.0), (12.0, 32.0)],
            radius: 3.0,
            kind: RotoStrokeKind::Foreground,
            frame: 0,
        }],
        prompts: Vec::new(),
    });
    let instance = brush.id;
    footage.effects = vec![brush];
    apply(
        &mut doc,
        &Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(footage),
        },
    )
    .unwrap();
    let doc = Arc::new(doc);

    lumit_render::roto::clear();
    let run = lumit_render::roto::run_from_planes(
        COMP,
        COMP,
        30.0,
        1,
        &[(0, [1u8; 32], quarter_matte())],
    )
    .expect("a run");
    lumit_render::roto::publish(instance, run);

    let mut half_kept = None;
    for (tier, quality) in [
        ("full", Quality::default()),
        (
            "half",
            Quality {
                divisor: 2,
                ..Quality::default()
            },
        ),
    ] {
        let (cut, w, _) = r
            .render_preview(&doc, comp, 0, quality, 1.0)
            .expect("the matted render");
        assert_eq!(px(&cut, w, 4)[0], 255, "{tier}: the left quarter is kept");
        let half = i32::from(px(&cut, w, 12)[0]);
        let full = *half_kept.get_or_insert(half);
        assert!(
            (half - full).abs() <= 6,
            "{tier}: the half matte reads {half}, not {full}"
        );
        assert_eq!(
            px(&cut, w, CUT),
            [0, 0, 0, 255],
            "{tier}: the rest is cut away"
        );
    }
    lumit_render::roto::clear();
}

#[test]
fn a_brush_box_in_a_node_graph_cuts_by_the_matte_filed_under_it() {
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};

    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    lumit_render::roto::clear();

    let (layered, _, instance) = project();
    let mut doc = (*layered).clone();
    let (white, brush) = doc
        .items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Composition(c) => match c.layers[0].kind {
                LayerKind::Solid { def } => Some((def, c.layers[0].effects[0].clone())),
                _ => None,
            },
            _ => None,
        })
        .expect("the layer project holds one solid layer");
    let (read, out) = (Uuid::now_v7(), Uuid::now_v7());
    let wire = |from: Uuid, to: Uuid| GraphEdge {
        from,
        from_port: "output".into(),
        to,
        to_port: "input".into(),
    };
    let mut graph = comp_of("Graph", Vec::new());
    graph.graph = Some(CompGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        nodes: vec![
            GraphNode::Read {
                id: read,
                item: white,
                custom_name: None,
            },
            GraphNode::Fx(brush),
            GraphNode::Output { id: out },
        ],
        edges: vec![wire(read, instance), wire(instance, out)],
        layout: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    });
    let comp = graph.id;
    doc.items.push(ProjectItem::Composition(graph.into()));
    let doc = Arc::new(doc);

    let (before, w, _) = r.render_rgba(&doc, comp, 0, 1.0).expect("the plain render");
    assert_eq!(
        px(&before, w, CUT)[0],
        255,
        "with nothing propagated the brush box changes no pixel"
    );

    let run =
        lumit_render::roto::run_from_planes(COMP, COMP, 60.0, 1, &[(0, [1u8; 32], half_matte())])
            .expect("a run");
    lumit_render::roto::publish(instance, run);
    let (cut, w, _) = r
        .render_rgba(&doc, comp, 0, 1.0)
        .expect("the matted render");
    assert_eq!(
        px(&cut, w, KEPT)[0],
        255,
        "where the matte is solid the picture is untouched"
    );
    assert_eq!(
        px(&cut, w, CUT),
        [0, 0, 0, 255],
        "where the matte is empty the picture is cut away"
    );
    lumit_render::roto::clear();
}

#[test]
fn an_inverted_matte_is_viewed_inverted() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    lumit_render::roto::clear();
    let (doc, comp, instance) = project();
    for (mode, kept, cut) in [(0, 255, 0), (1, 0, 255)] {
        let mut doc = (*doc).clone();
        let layer = &mut doc.comp_mut(comp).expect("the comp").layers[0];
        for p in &mut layer.effects[0].params {
            match p.id.as_str() {
                "view" => p.value = EffectValue::Choice(1),
                "mode" => p.value = EffectValue::Choice(mode),
                _ => {}
            }
        }
        let planes = [(0, [1u8; 32], half_matte())];
        let run = lumit_render::roto::run_from_planes(COMP, COMP, 60.0, 1, &planes);
        lumit_render::roto::publish(instance, run.expect("a run"));
        let (seen, w, _) = r
            .render_rgba(&Arc::new(doc), comp, 0, 1.0)
            .expect("the matte view");
        assert_eq!(px(&seen, w, KEPT), [kept, kept, kept, 255], "{mode}");
        assert_eq!(px(&seen, w, CUT), [cut, cut, cut, 255], "{mode}");
    }
    lumit_render::roto::clear();
}
