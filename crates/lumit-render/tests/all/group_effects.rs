//! **Effects on a layer group, end to end** (docs/impl/group-effects.md §7).
//!
//! # In plain terms
//!
//! A group header carrying effects renders as an implicit per-frame
//! precompose: the members composited alone, the header's stack run on that
//! one picture, the result composited back as one slab. These tests build
//! documents the way a user would and push them through the same public
//! entries the Viewer and the exporter use, to catch what would break
//! silently:
//!
//! - **The promise that grouped and ungrouped render alike.** A group whose
//!   header carries no effects (or only bypassed ones) must render
//!   byte-identical to no group at all, and keep the very same frame key.
//! - **The scope.** The header's blur reaches the members and nothing else —
//!   the layer above stays crisp, the plate below stays crisp.
//! - **The machine itself.** A grouped run with a live header is *the same
//!   picture* as packing the members into a Precomp layer wearing the same
//!   stack — that equivalence is the whole design (§2), so it is asserted
//!   directly, at full and at half preview resolution.
//! - **Mattes cross the boundary** in both directions while the header is
//!   live, because a matte source renders alone by construction.
//! - **An empty run runs nothing**: eyes off ⇒ no unit, and a generator on
//!   the header of an empty group paints not one pixel.
//! - **The name.** A header edit renames the frame; membership changes that
//!   move the drawn run rename it too; bypassing the stack gives the old
//!   name back.
//!
//! The export checks also decode a PNG written by the exporter and compare
//! its RGB to the Viewer. One scene exercises Multiply and cross-group
//! mattes. The other exercises Stroke on the joined alpha and compares the
//! per-member version with individual layer styles. The older compatibility
//! tests compare the frame key and the full-size and reduced-size pictures
//! of the original composite path.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::group::LayerGroup;
use lumit_core::model::{
    BlendMode, Composition, Document, EffectInstance, EffectValue, Layer, LayerInputSource,
    LayerKind, LinearColour, MatteChannel, MatteRef, ProjectItem, SolidDef, Switches,
    TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_render::plan::Quality;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const COMP: u32 = 64;
static GROUP_EXPORTS: Mutex<()> = Mutex::new(());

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
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

/// A solid layer whose top-left corner sits at `(x, y)` — the default
/// transform puts a solid at the comp's origin, so a plain position offset is
/// the whole placement.
fn placed(name: &str, def: Uuid, x: f64, y: f64) -> Layer {
    let mut l = layer(name, LayerKind::Solid { def });
    l.transform.position_x = lumit_core::anim::Property::fixed(x);
    l.transform.position_y = lumit_core::anim::Property::fixed(y);
    l
}

fn comp_of(name: &str, layers: Vec<Layer>, groups: Vec<LayerGroup>) -> Composition {
    Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups,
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

fn group(members: &[Uuid], effects: Vec<EffectInstance>) -> LayerGroup {
    LayerGroup {
        id: Uuid::now_v7(),
        name: "band".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: members.to_vec(),
        effects,
    }
}

fn effect(name: &str, edits: &[(&str, f64)]) -> EffectInstance {
    let mut inst = lumit_core::fx::builtins::instantiate(name)
        .unwrap_or_else(|| panic!("{name} is a builtin"));
    for (id, value) in edits {
        for p in &mut inst.params {
            if p.id == *id {
                p.value = EffectValue::Float(lumit_core::anim::Property::fixed(*value));
            }
        }
    }
    inst
}

/// The scene every scoping test reads: a crisp red square top-right, a grey
/// square centre (the member), a crisp blue square bottom-left — three bands
/// that never touch, so softness can be read per band.
///
/// Topmost first, as `Composition::layers` stores them.
fn three_bands(doc: &mut Document) -> (Layer, Layer, Layer) {
    let (ra, rb, rc) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    doc.items
        .push(solid(ra, "red", [1.0, 0.0, 0.0, 1.0], 16, 16));
    doc.items
        .push(solid(rb, "grey", [0.5, 0.5, 0.5, 1.0], 24, 24));
    doc.items
        .push(solid(rc, "blue", [0.0, 0.0, 1.0, 1.0], 16, 16));
    (
        placed("above", ra, 40.0, 4.0),   // covers 40..56 × 4..20
        placed("member", rb, 20.0, 20.0), // covers 20..44 × 20..44
        placed("below", rc, 4.0, 44.0),   // covers 4..20 × 44..60
    )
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

fn key_of(doc: &Arc<Document>, comp: Uuid) -> lumit_eval::FrameKey {
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.id == comp => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    lumit_eval::comp_frame_key(doc, &comp, 0.0, lumit_eval::Quality::default(), &Stub)
        .expect("a solid comp is always keyable")
}

fn assert_export_matches_preview(doc: Arc<Document>, comp: Uuid, preview: &[u8]) {
    assert_export_frame_matches_preview(doc, comp, 0, preview);
}

fn assert_export_frame_matches_preview(
    doc: Arc<Document>,
    comp: Uuid,
    frame: usize,
    preview: &[u8],
) {
    let stills = exported(doc, comp, frame..frame + 1);
    let [(size, pixels)] = &stills[..] else {
        panic!("one frame was asked for");
    };
    assert_eq!(*size, (COMP, COMP));
    for (a, b) in preview.chunks_exact(4).zip(pixels) {
        for channel in 0..3 {
            assert!(
                a[channel].abs_diff(b[channel]) <= 3,
                "preview {a:?}, export {b:?}"
            );
        }
    }
}

type Still = ((u32, u32), Vec<[u8; 3]>);

pub(super) fn exported(
    doc: Arc<Document>,
    comp: Uuid,
    frames: std::ops::Range<usize>,
) -> Vec<Still> {
    use lumit_media::encode::ImageFormat;
    use lumit_render::export::format::ExportFormat;
    use lumit_render::export::{self, ExportEvent, ExportSpec};
    let _export = GROUP_EXPORTS.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("group.png");
    let handle = export::start(
        doc,
        comp,
        vec![],
        path.clone(),
        ExportSpec {
            format: ExportFormat::Images(ImageFormat::Png),
            range: Some((frames.start, frames.end)),
            include_audio: false,
            ..ExportSpec::default()
        },
    );
    loop {
        match handle
            .events
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap()
        {
            ExportEvent::Done(_) => break,
            ExportEvent::Failed(error) => panic!("{error}"),
            _ => {}
        }
    }
    let still = |n| {
        let path = lumit_media::encode::sequence_frame_path(&path, n);
        let file = std::fs::File::open(path).unwrap();
        let mut png = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; png.output_buffer_size().unwrap()];
        let result = png.next_frame(&mut pixels).unwrap();
        let components = result.color_type.samples();
        assert!(matches!(components, 3 | 4));
        let rgb = pixels.chunks_exact(components).map(|p| [p[0], p[1], p[2]]);
        ((result.width, result.height), rgb.collect())
    };
    (1..=frames.len()).map(still).collect()
}

fn time_curve(points: &[(i64, f64)]) -> lumit_core::anim::Property {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    Property {
        animation: Animation::Keyframed(
            points
                .iter()
                .map(|&(time, value)| Keyframe {
                    time: Rational::new(time, 1).unwrap(),
                    value,
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                })
                .collect(),
        ),
        ..Property::zero()
    }
}

#[test]
fn nested_group_ramp_hold_and_reverse_keep_the_external_matte_on_its_clock() {
    use lumit_core::anim::Property;
    use lumit_core::group::GroupPosition;

    let mut doc = Document::new();
    let def = Uuid::now_v7();
    doc.items.push(solid(def, "white", [1.0; 4], 20, 20));
    let mut subject = placed("Timed picture", def, 0.0, 12.0);
    subject.transform.position_x = time_curve(&[(0, 0.0), (5, 50.0)]);
    let mut matte = placed("External matte", def, 0.0, 12.0);
    matte.switches.visible = false;
    matte.transform.position_x = time_curve(&[(0, 4.0), (5, 24.0)]);
    subject.matte = Some(MatteRef {
        layer: matte.id,
        channel: MatteChannel::Alpha,
        inverted: false,
        source: LayerInputSource::None,
    });
    let mut outer = group(&[], vec![]);
    outer.position = Some(GroupPosition {
        parent: None,
        index: 0,
    });
    outer.retime = Some(time_curve(&[
        (0, 0.0),
        (1, 1.0),
        (2, 3.0),
        (3, 3.0),
        (4, 1.0),
    ]));
    let mut inner = group(&[subject.id], vec![]);
    inner.position = Some(GroupPosition {
        parent: Some(outer.id),
        index: 0,
    });
    inner.retime = Some(time_curve(&[(0, 0.0), (4, 2.0)]));
    let comp = comp_of("Nested retime", vec![subject, matte], vec![outer, inner]);
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    let doc = Arc::new(doc);
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut exported = None;
    for (frame, subject_x, matte_x) in [
        (90, 10.0, 10.0),
        (120, 15.0, 12.0),
        (150, 15.0, 14.0),
        (180, 15.0, 16.0),
        (210, 10.0, 18.0),
        (0, 0.0, 4.0),
    ] {
        let mut reference = Document::clone(&doc);
        let comp = reference.comp_mut(id).unwrap();
        comp.groups.clear();
        comp.layers[0].transform.position_x = Property::fixed(subject_x);
        comp.layers[1].transform.position_x = Property::fixed(matte_x);
        let (actual, ..) = r
            .render_preview(&doc, id, frame, Quality::default(), 1.0)
            .unwrap();
        let (expected, ..) = r
            .render_preview(&Arc::new(reference), id, frame, Quality::default(), 1.0)
            .unwrap();
        assert_eq!(actual, expected, "frame {frame}");
        if frame == 210 {
            exported = Some(actual);
        }
    }
    drop(r);
    assert_export_frame_matches_preview(doc, id, 210, &exported.unwrap());
}

#[test]
#[ignore = "requires the 1080p60 flash-and-tone fixture in LUMIT_GROUP_SYNC_FIXTURE"]
fn the_live_group_mix_and_viewer_keep_the_flash_and_tone_in_sync() {
    use lumit_render::headless::{AudioJobsBuilder, HeadlessRenderer};
    use lumit_render::mix::{graph, live::RackBakes, render};
    use std::{path::PathBuf, sync::atomic::AtomicBool};

    let path = PathBuf::from(std::env::var_os("LUMIT_GROUP_SYNC_FIXTURE").unwrap());
    let (mut doc, _) = lumit_project::open(&path).unwrap();
    for item in &mut doc.items {
        if let ProjectItem::Footage(footage) = item {
            let media = &mut footage.media;
            media.absolute_path = path
                .parent()
                .unwrap()
                .join(&media.relative_path)
                .to_str()
                .unwrap()
                .to_owned();
        }
    }
    let doc = Arc::new(doc);
    let comp = doc
        .items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Composition(comp) => Some(comp.as_ref()),
            _ => None,
        })
        .unwrap();
    let jobs = AudioJobsBuilder::new().audio_jobs(&doc, comp);
    assert_eq!(jobs.len(), 1);
    let rate = 48_000;
    let (plan, _) = graph::build_graph(
        &doc,
        comp,
        jobs,
        &|job| Some(lumit_audio::stream::pool().source(&job.sound, rate)),
        rate,
        5.0,
        &mut RackBakes::default(),
        None,
        false,
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    let audio = render::render(Arc::new(plan), rate, true, &mut |_| {});
    let Ok(mut viewer) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut centres = Vec::new();
    for frame in [105, 195] {
        let expected = frame as f64 / 60.0;
        let first = ((expected - 0.02) * f64::from(rate)) as usize;
        let last = ((expected + 0.02) * f64::from(rate)) as usize;
        let (energy, moment) = audio
            .chunks_exact(2)
            .enumerate()
            .take(last)
            .skip(first)
            .map(|(index, sample)| (index, f64::from(sample[0]).powi(2)))
            .fold((0.0, 0.0), |(energy, moment), (index, power)| {
                (energy + power, moment + index as f64 * power)
            });
        assert!(energy > 1.0, "silence around frame {frame}");
        let heard = moment / energy / f64::from(rate);
        assert!(
            (heard - expected).abs() <= 0.5 / 60.0,
            "{heard} vs {expected}"
        );
        let (rgba, width, _) = viewer
            .render_preview(&doc, comp.id, frame, Quality::default(), 1.0)
            .unwrap();
        let (count, sum) = rgba
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, px)| px[0] > 220)
            .fold((0usize, 0usize), |(count, sum), (index, _)| {
                (count + 1, sum + index % width as usize)
            });
        assert!(count > 5_000, "missing flash at {frame}");
        centres.push(sum as f64 / count as f64);
    }
    assert!(
        centres[1] - centres[0] > 90.0,
        "the external matte should have moved"
    );
    for frame in [120, 150, 180] {
        let (rgba, ..) = viewer
            .render_preview(&doc, comp.id, frame, Quality::default(), 1.0)
            .unwrap();
        assert!(
            rgba.chunks_exact(4)
                .filter(|px| (85..=155).contains(&px[0]))
                .count()
                > 5_000
        );
    }
}

#[test]
fn precompose_keeps_group_processing_mattes_and_history() {
    use lumit_core::edits::{precompose_ops, Precompose};
    use lumit_core::group::GroupPosition;
    use lumit_core::ops::Op;
    use lumit_core::store::DocumentStore;

    let mut doc = Document::new();
    let def = Uuid::now_v7();
    doc.items
        .push(solid(def, "plate", [0.25, 0.25, 0.25, 1.0], 24, 24));
    let mut matte = placed("Outside matte", def, 4.0, 5.0);
    matte.switches.visible = false;
    matte.transform.position_x = time_curve(&[(0, 4.0), (5, 28.0)]);
    let mut picture = placed("Picture", def, 8.0, 5.0);
    picture.transform.position_x = time_curve(&[(0, 8.0), (5, 33.0)]);
    picture.matte = Some(MatteRef {
        layer: matte.id,
        channel: MatteChannel::Alpha,
        inverted: false,
        source: LayerInputSource::None,
    });
    let mut outer = group(
        &[],
        vec![
            effect("exposure", &[("stops", 1.0)]),
            effect("style_stroke", &[("size", 3.0)]),
        ],
    );
    outer.position = Some(GroupPosition {
        parent: None,
        index: 1,
    });
    outer.retime = Some(time_curve(&[(0, 0.0), (2, 3.0), (3, 3.0), (4, 1.0)]));
    let mut inner = group(&[picture.id], vec![]);
    inner.position = Some(GroupPosition {
        parent: Some(outer.id),
        index: 0,
    });
    inner.retime = Some(time_curve(&[(0, 0.0), (5, 2.5)]));
    let original = comp_of("Precompose group", vec![matte, picture], vec![outer, inner]);
    let comp_id = original.id;
    let group_id = original.groups[0].id;
    let matte_id = original.layers[0].id;
    doc.items
        .push(ProjectItem::Composition(original.clone().into()));
    let store = DocumentStore::new(doc.clone());
    let (ops, precomp) = precompose_ops(
        &doc,
        &original,
        Precompose {
            layers: &[],
            name: "Packed group".into(),
            leave_attributes: true,
            adjust_duration: true,
            group: Some(group_id),
            keep_group: true,
            source_length: &|_| None,
            source_size: &|_| None,
        },
    )
    .unwrap();
    let converted = store.commit(Op::Batch { ops }).unwrap();
    let parent = converted.comp(comp_id).unwrap();
    assert!(parent.groups.is_empty());
    assert_eq!(parent.layers[0].id, matte_id);
    assert_eq!(parent.layers[1].id, precomp);
    let LayerKind::Precomp { comp: packed_id } = parent.layers[1].kind else {
        unreachable!()
    };
    let packed = converted.comp(packed_id).unwrap();
    assert_eq!(packed.duration, original.duration);
    assert_eq!(packed.groups[0].effects, original.groups[0].effects);
    assert_eq!(packed.groups[0].retime, original.groups[0].retime);
    assert_eq!(packed.groups[1], original.groups[1]);
    assert_ne!(packed.layers[0].matte.unwrap().layer, matte_id);
    assert_eq!(packed.layers[0].matte.unwrap().layer, packed.layers[1].id);
    let undone = store.undo().unwrap().unwrap();
    assert_eq!(undone.comp(comp_id).unwrap(), &original);
    assert!(undone.comp(packed_id).is_none());
    let redone = store.redo().unwrap().unwrap();
    assert_eq!(*redone, *converted);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("group.lum");
    lumit_project::save(&redone, &path).unwrap();
    let reopened = Arc::new(lumit_project::open(&path).unwrap().0);
    assert_eq!(reopened.comp(packed_id).unwrap(), packed);
    let Ok(mut viewer) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let before = Arc::new(doc);
    let mut output = None;
    for frame in [210, 0, 150, 90, 195, 120, 180] {
        let (old, ..) = viewer
            .render_preview(&before, comp_id, frame, Quality::default(), 1.0)
            .unwrap();
        let (new, ..) = viewer
            .render_preview(&reopened, comp_id, frame, Quality::default(), 1.0)
            .unwrap();
        assert_eq!(new, old, "frame {frame}");
        if frame == 210 {
            output = Some(new);
        }
    }
    drop(viewer);
    assert_export_frame_matches_preview(reopened, comp_id, 210, &output.unwrap());
}

#[test]
fn pass_through_multiply_and_mattes_match_the_export() {
    let mut doc = Document::new();
    let (grey, white, plate) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    doc.items
        .push(solid(grey, "grey", [0.2, 0.2, 0.2, 1.0], 24, 24));
    doc.items
        .push(solid(white, "white", [1.0, 1.0, 1.0, 1.0], 14, 14));
    doc.items
        .push(solid(plate, "plate", [0.35, 0.55, 0.7, 1.0], COMP, COMP));
    let mut matte_in = placed("matte inside", white, 40.0, 10.0);
    let mut matte_out = placed("matte outside", white, 10.0, 10.0);
    matte_in.switches.visible = false;
    matte_out.switches.visible = false;
    let alpha = |layer| {
        Some(MatteRef {
            layer,
            channel: MatteChannel::Alpha,
            inverted: false,
            source: LayerInputSource::EffectsAndMasks,
        })
    };
    let mut inside = placed("inside", grey, 5.0, 5.0);
    inside.blend = BlendMode::Multiply;
    inside.matte = alpha(matte_out.id);
    let mut outside = placed("outside", grey, 35.0, 5.0);
    outside.matte = alpha(matte_in.id);
    let exposure = effect("exposure", &[("stops", 1.0)]);
    let mut header = group(&[inside.id, matte_in.id], vec![exposure]);
    header.pass_through = true;
    let comp = comp_of(
        "Multiply and mattes",
        vec![
            outside,
            inside,
            matte_in,
            matte_out,
            layer("plate", LayerKind::Solid { def: plate }),
        ],
        vec![header],
    );
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    let mut composite = doc.clone();
    composite.comp_mut(id).unwrap().groups[0].pass_through = false;
    let precompose = |doc: &Document| {
        use lumit_core::edits::{precompose_ops, Precompose};
        let comp = doc.comp(id).unwrap();
        precompose_ops(
            doc,
            comp,
            Precompose {
                layers: &[],
                name: "Packed mattes".into(),
                leave_attributes: false,
                adjust_duration: false,
                group: Some(comp.groups[0].id),
                keep_group: true,
                source_length: &|_| None,
                source_size: &|_| None,
            },
        )
    };
    assert!(matches!(
        precompose(&doc),
        Err(lumit_core::ops::OpError::InvalidGroup)
    ));
    let mut packed = composite.clone();
    let (ops, _) = precompose(&packed).unwrap();
    lumit_core::ops::apply(&mut packed, &lumit_core::ops::Op::Batch { ops }).unwrap();
    let doc = Arc::new(doc);
    let composite = Arc::new(composite);
    assert_ne!(key_of(&doc, id), key_of(&composite, id));
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (preview, width, _) = r
        .render_preview(&doc, id, 0, Quality::default(), 1.0)
        .unwrap();
    let (isolated, ..) = r
        .render_preview(&composite, id, 0, Quality::default(), 1.0)
        .unwrap();
    let (converted, ..) = r
        .render_preview(&Arc::new(packed), id, 0, Quality::default(), 1.0)
        .unwrap();
    assert_eq!(converted, isolated);
    let bg = rgb(&preview, width, 59, 33);
    let multiplied = rgb(&preview, width, 15, 15);
    assert!(multiplied[0] < bg[0]);
    let on_clear = rgb(&isolated, width, 15, 15);
    assert_ne!(multiplied, on_clear);
    assert!(on_clear[0] > bg[0], "over nothing it keeps its own colour");
    assert_eq!(rgb(&preview, width, 7, 15), bg);
    assert_ne!(rgb(&preview, width, 45, 15), bg);
    assert_eq!(rgb(&preview, width, 37, 15), bg);
    drop(r);
    assert_export_matches_preview(doc, id, &preview);
}

#[test]
fn composite_stroke_follows_the_joined_alpha_in_preview_and_export() {
    let mut doc = Document::new();
    let def = Uuid::now_v7();
    doc.items.push(solid(def, "white", [1.0; 4], 20, 20));
    let left = placed("left", def, 10.0, 20.0);
    let right = placed("right", def, 29.0, 20.0);
    let mut stroke = effect("style_stroke", &[("size", 5.0)]);
    let positioning = stroke
        .params
        .iter_mut()
        .find(|p| p.id == "position")
        .unwrap();
    positioning.value = EffectValue::Choice(2);
    let header = group(&[left.id, right.id], vec![stroke]);
    let comp = comp_of("Group stroke", vec![left, right], vec![header]);
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    let mut pass = doc.clone();
    pass.comp_mut(id).unwrap().groups[0].pass_through = true;
    let mut independent = doc.clone();
    let expected = independent.comp_mut(id).unwrap();
    let style = expected.groups.remove(0).effects.remove(0);
    for layer in &mut expected.layers {
        layer.styles.push(EffectInstance {
            id: Uuid::now_v7(),
            ..style.clone()
        });
    }
    let doc = Arc::new(doc);
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (preview, width, _) = r
        .render_preview(&doc, id, 0, Quality::default(), 1.0)
        .unwrap();
    let [red, green, _] = rgb(&preview, width, 10, 30);
    assert!(red > 180 && green < 90);
    let [_, green, _] = rgb(&preview, width, 29, 30);
    assert!(green > 220);
    let (pass, ..) = r
        .render_preview(&Arc::new(pass), id, 0, Quality::default(), 1.0)
        .unwrap();
    let (independent, ..) = r
        .render_preview(&Arc::new(independent), id, 0, Quality::default(), 1.0)
        .unwrap();
    assert_eq!(pass, independent);
    drop(r);
    assert_export_matches_preview(doc, id, &preview);
}

#[test]
fn a_header_with_no_live_effects_changes_nothing_at_all() {
    let build = |effects: Option<Vec<EffectInstance>>| {
        let mut doc = Document::new();
        let (a, b, c) = three_bands(&mut doc);
        let groups = effects
            .map(|fx| vec![group(&[b.id], fx)])
            .unwrap_or_default();
        let comp = comp_of("Comp", vec![a, b, c], groups);
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (Arc::new(doc), id)
    };
    let bare = group(&[Uuid::now_v7()], Vec::new());
    let json = serde_json::to_value(&bare).unwrap();
    assert!(
        json.get("effects").is_none(),
        "an empty header stack must leave no trace in the file"
    );
    let back: LayerGroup = serde_json::from_value(json).unwrap();
    assert_eq!(back, bare, "and an older group loads to the same thing");

    let (ungrouped, comp_a) = build(None);
    let (grouped, comp_b) = build(Some(Vec::new()));
    let mut bypassed_fx = effect("blur", &[("radius", 6.0)]);
    bypassed_fx.enabled = false;
    let (bypassed, comp_c) = build(Some(vec![bypassed_fx]));

    // The keys agree before any pixel is rendered — a group that is not live
    // feeds nothing (§4), so every key ever made holds.
    let k = key_of(&ungrouped, comp_a);
    assert_eq!(k, key_of(&grouped, comp_b), "an empty header keeps the key");
    assert_eq!(
        k,
        key_of(&bypassed, comp_c),
        "a wholly bypassed header keeps the key"
    );

    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (base, ..) = r.render_rgba(&ungrouped, comp_a, 0, 1.0).unwrap();
    let (empty, ..) = r.render_rgba(&grouped, comp_b, 0, 1.0).unwrap();
    let (byp, ..) = r.render_rgba(&bypassed, comp_c, 0, 1.0).unwrap();
    assert_eq!(base, empty, "an empty header renders as no group at all");
    assert_eq!(base, byp, "a bypassed header renders as no group at all");
}

/// **Tests 3 and 9 — the machine itself, pinned.** A grouped run with a live
/// header is byte-for-byte the picture of packing the same members into a
/// nested comp and putting the same stack on the Precomp layer — including a
/// Multiply member over a plate below, which is exactly the isolation §3
/// chooses (the member stops multiplying the backdrop; the slab meets it as
/// one Normal picture). Asserted at full size and at half preview resolution,
/// which is the preview rescale riding the same equivalence.
#[test]
fn a_live_group_is_the_precompose_it_claims_to_be() {
    let mk_items = |doc: &mut Document| -> (Uuid, Uuid) {
        let (grey, backdrop) = (Uuid::now_v7(), Uuid::now_v7());
        doc.items
            .push(solid(grey, "grey", [0.5, 0.5, 0.5, 1.0], 24, 24));
        doc.items.push(solid(
            backdrop,
            "backdrop",
            [0.5, 0.5, 0.5, 1.0],
            COMP,
            COMP,
        ));
        (grey, backdrop)
    };
    let fx = || vec![effect("blur", &[("radius", 5.0)])];

    let mut doc_g = Document::new();
    let (grey, backdrop) = mk_items(&mut doc_g);
    let mut member = placed("member", grey, 20.0, 20.0);
    member.blend = BlendMode::Multiply;
    let plate = layer("plate", LayerKind::Solid { def: backdrop });
    let g = group(&[member.id], fx());
    let comp_g = comp_of("grouped", vec![member, plate], vec![g]);
    let comp_g_id = comp_g.id;
    doc_g.items.push(ProjectItem::Composition(comp_g.into()));
    let doc_g = Arc::new(doc_g);

    let mut doc_p = Document::new();
    let (grey, backdrop) = mk_items(&mut doc_p);
    let mut member = placed("member", grey, 20.0, 20.0);
    member.blend = BlendMode::Multiply;
    let nested = comp_of("packed", vec![member], Vec::new());
    let nested_id = nested.id;
    doc_p.items.push(ProjectItem::Composition(nested.into()));
    let mut pre = layer("pre", LayerKind::Precomp { comp: nested_id });
    pre.effects = fx();
    let plate = layer("plate", LayerKind::Solid { def: backdrop });
    let comp_p = comp_of("parent", vec![pre, plate], Vec::new());
    let comp_p_id = comp_p.id;
    doc_p.items.push(ProjectItem::Composition(comp_p.into()));
    let doc_p = Arc::new(doc_p);

    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for scale in [1.0f32, 0.5] {
        let (g, w, _) = r.render_rgba(&doc_g, comp_g_id, 0, scale).unwrap();
        let (p, pw, _) = r.render_rgba(&doc_p, comp_p_id, 0, scale).unwrap();
        assert_eq!(w, pw);
        assert_eq!(
            g, p,
            "a live group at scale {scale} must be the Precomp picture exactly"
        );
    }
    let mut doc_u = Document::new();
    let (grey, backdrop) = mk_items(&mut doc_u);
    let mut member = placed("member", grey, 20.0, 20.0);
    member.blend = BlendMode::Multiply;
    let plate = layer("plate", LayerKind::Solid { def: backdrop });
    let comp_u = comp_of("ungrouped", vec![member, plate], Vec::new());
    let comp_u_id = comp_u.id;
    doc_u.items.push(ProjectItem::Composition(comp_u.into()));
    let (u, w, _) = r.render_rgba(&Arc::new(doc_u), comp_u_id, 0, 1.0).unwrap();
    let (g, ..) = r.render_rgba(&doc_g, comp_g_id, 0, 1.0).unwrap();
    let centre = rgb(&u, w, 32, 32);
    assert!(
        centre[0].abs_diff(137) <= 1,
        "ungrouped, Multiply must darken the plate: {centre:?}"
    );
    assert!(
        rgb(&g, w, 32, 32)[0].abs_diff(188) <= 1,
        "grouped with a live header, the member composites in isolation (§3)"
    );
}

#[test]
fn the_frame_key_follows_the_header_and_the_run() {
    let build = |fx: Vec<EffectInstance>, members_of: fn(&[Uuid]) -> Vec<Uuid>| {
        let mut doc = Document::new();
        let (a, b, c) = three_bands(&mut doc);
        let ids = [a.id, b.id, c.id];
        let g = group(&members_of(&ids), fx);
        let comp = comp_of("Comp", vec![a, b, c], vec![g]);
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (Arc::new(doc), id)
    };
    let two = |ids: &[Uuid]| vec![ids[0], ids[1]];
    let one = |ids: &[Uuid]| vec![ids[1]];

    let (doc, comp) = build(Vec::new(), one);
    let bare = key_of(&doc, comp);

    let (doc, comp) = build(vec![effect("blur", &[("radius", 6.0)])], one);
    let live = key_of(&doc, comp);
    assert_ne!(bare, live, "a header effect must rename the frame");

    let (doc, comp) = build(vec![effect("blur", &[("radius", 12.0)])], one);
    let edited = key_of(&doc, comp);
    assert_ne!(live, edited, "a parameter edit must rename it again");

    let mut off = effect("blur", &[("radius", 6.0)]);
    off.enabled = false;
    let (doc, comp) = build(vec![off], one);
    assert_eq!(
        bare,
        key_of(&doc, comp),
        "bypassing the last instance restores the no-effects name"
    );

    let (doc, comp) = build(vec![effect("blur", &[("radius", 6.0)])], two);
    let wide = key_of(&doc, comp);
    assert_ne!(live, wide, "widening the drawn run must rename the frame");
    let (doc, comp) = build(vec![effect("blur", &[("radius", 6.0)])], one);
    assert_eq!(
        live,
        key_of(&doc, comp),
        "and narrowing it back restores the name — deterministic, twice"
    );
}

#[test]
fn a_nested_group_keeps_its_own_effects() {
    use lumit_core::group::GroupPosition;
    let build = |outer_fx: Option<Vec<EffectInstance>>| {
        let mut doc = Document::new();
        let (above, member, below) = three_bands(&mut doc);
        let mut inner = group(&[member.id], vec![effect("blur", &[("radius", 12.0)])]);
        let repeat = inner.effects[0]
            .params
            .iter_mut()
            .find(|p| p.id == "repeat_edge_pixels")
            .unwrap();
        repeat.value = EffectValue::Bool(false);
        let mut groups = Vec::new();
        match outer_fx {
            None => {
                inner.position = Some(GroupPosition {
                    parent: None,
                    index: 1,
                })
            }
            Some(fx) => {
                let mut outer = group(&[], fx);
                outer.position = Some(GroupPosition {
                    parent: None,
                    index: 1,
                });
                inner.position = Some(GroupPosition {
                    parent: Some(outer.id),
                    index: 0,
                });
                groups.push(outer);
            }
        }
        groups.push(inner);
        let comp = comp_of("Nested", vec![above, member, below], groups);
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (Arc::new(doc), id)
    };
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut frame = |(doc, id): (Arc<Document>, Uuid)| {
        r.render_preview(&doc, id, 0, Quality::default(), 1.0)
            .unwrap()
            .0
    };
    let alone = frame(build(None));
    let [outside, ..] = rgb(&alone, COMP, 16, 32);
    assert!(
        outside > 10,
        "the inner blur spreads past the member: {outside}"
    );
    assert_eq!(
        frame(build(Some(Vec::new()))),
        alone,
        "an outer group with no effects"
    );
    assert_eq!(
        frame(build(Some(vec![effect("exposure", &[("stops", 0.0)])]))),
        alone,
        "a live outer group that changes nothing"
    );
}

#[test]
fn a_collapsed_precomp_wears_its_pass_through_group_effects() {
    let mut doc = Document::new();
    let grey = Uuid::now_v7();
    doc.items
        .push(solid(grey, "grey", [0.1, 0.1, 0.1, 1.0], 24, 24));
    let nested = comp_of("nested", vec![placed("grey", grey, 20.0, 20.0)], Vec::new());
    let mut precomp = layer("precomp", LayerKind::Precomp { comp: nested.id });
    precomp.switches.collapse = true;
    let mut header = group(&[precomp.id], vec![effect("exposure", &[("stops", 2.0)])]);
    header.pass_through = true;
    let comp = comp_of("Collapsed", vec![precomp], vec![header]);
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(nested.into()));
    doc.items.push(ProjectItem::Composition(comp.into()));
    let mut ordinary = doc.clone();
    ordinary.comp_mut(id).unwrap().layers[0].switches.collapse = false;
    let mut plain = doc.clone();
    plain.comp_mut(id).unwrap().groups[0].effects[0].enabled = false;
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut middle = |doc: Document| {
        let (picture, width, _) = r
            .render_preview(&Arc::new(doc), id, 0, Quality::default(), 1.0)
            .unwrap();
        rgb(&picture, width, 32, 32)
    };
    let (collapsed, ordinary, plain) = (middle(doc), middle(ordinary), middle(plain));
    assert!(ordinary[0] > plain[0] + 40, "{ordinary:?} {plain:?}");
    assert_eq!(collapsed, ordinary);
}
