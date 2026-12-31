use super::*;
use crate::api::assets::{BridgeColourRgba, BridgeSolidDef};
use crate::api::composition::layer_edit::BridgeLayerEdit;
use crate::api::composition::timeline_model::BridgeTimelineControls;
use crate::api::cut::BridgeCutResult;
use crate::api::retime::BridgeRetimeInterp;
use crate::api::solid::SolidReference;
use crate::api::stabilise::{
    can_stabilise, make_stabilised_precomp, stabilise_bake_keyframes, stabilise_status,
};
use crate::api::template::{BridgeRowKind, BridgeRowRef};
use crate::api::track::{fire_effect_action, BridgeTrackStage};
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::fx::drivers::measure;
use lumit_core::fx::effects::{bake_points, track_points};
use lumit_core::model::{Document, Layer, LayerKind};
use lumit_core::planes::sources;
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::stabilise::analysis::{publish, Analysis, Step};
use lumit_core::stabilise::resolve::stamp;
use lumit_core::time::Rational;
use std::sync::Arc;

struct Placed {
    _dir: tempfile::TempDir,
    project: ProjectReference,
    comp: CompositionReference,
    footage: FootageReference,
    layer: LayerReference,
}

impl Placed {
    fn doc(&self) -> Arc<Document> {
        self.comp.document().expect("a document")
    }

    fn row(&self) -> Layer {
        self.layer.item().expect("a layer")
    }

    fn clips(&self) -> Vec<Clip> {
        row_clips(&self.row())
    }

    fn set_clips(&self, clips: Vec<Clip>) {
        self.layer
            .commit(Op::SetSequenceClips {
                comp: self.comp.id(),
                layer: self.layer.id(),
                clips,
            })
            .expect("clips");
    }

    fn cut_in_two(&self) {
        let mut first = self.clips().remove(0);
        let half = Rational::new(1, 1).expect("a second");
        let mut second = first.clone();
        second.id = Uuid::now_v7();
        second.source_in = half;
        second.place_start = half;
        second.place_duration = half;
        first.source_out = half;
        first.place_duration = half;
        self.set_clips(vec![first, second]);
    }

    fn effect(&self, name: &str) -> Uuid {
        self.layer.add_effect(name.into()).expect("an effect");
        self.row().effects.last().expect("worn").id
    }

    fn clip_effect(&self, name: &str) -> Uuid {
        let clip = self.clips()[0].id;
        self.layer
            .add_clip_effect(clip, name.into())
            .expect("an effect");
        self.clips()[0].effects.last().expect("worn").id
    }

    fn steady_with(&self, effect: Uuid, analysis: Analysis) {
        lumit_render::stabilise::wait_for(&self.doc(), None, &|| false);
        publish(effect, [9; 32], self.footage.id(), analysis);
    }

    fn replace(&self, source: ItemReference) {
        self.comp
            .edit_layers(
                vec![self.layer.id()],
                BridgeLayerEdit::ReplaceSource { item: source },
                None,
            )
            .expect("replaced");
    }

    fn on_the_cut_page(self) -> Self {
        let at = |num| BridgeRational { num, den: 1 };
        let done = self
            .comp
            .cut_place(None, &self.footage, at(0), at(1), 0, false, true, None);
        assert_eq!(done.expect("placed"), BridgeCutResult::Done);
        let layer = self.comp.get_layers().expect("layers").remove(0);
        Self { layer, ..self }
    }

    fn solid(&self) -> (LayerReference, SolidReference) {
        let layer = self.comp.add_solid_layer(None).expect("a solid");
        let Ok(Some(ItemReference::Solid(solid))) = layer.get_source_item() else {
            panic!("a solid layer names its solid");
        };
        (layer, solid)
    }
}

fn seconds(num: i64) -> Rational {
    Rational::new(num, 1).expect("seconds")
}

fn straight(from: f64, to: f64) -> Option<Property> {
    let key = |time, value| Keyframe {
        time: seconds(time),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Some(Property {
        animation: Animation::Keyframed(vec![key(0, from), key(1, to)]),
        extra: serde_json::Map::new(),
    })
}

fn row_clips(layer: &Layer) -> Vec<Clip> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        panic!("a placed video is a row of clips");
    };
    clips.to_vec()
}

fn placed() -> Option<Placed> {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = lumit_media::index::tests_support::fixture(dir.path())?;
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let footage = project
        .import_footage(file.to_string_lossy().into_owned())
        .expect("imported");
    comp.add_footage_layer(&footage, None, None)
        .expect("placed");
    let layer = comp.get_layers().expect("layers").remove(0);
    Some(Placed {
        _dir: dir,
        project,
        comp,
        footage,
        layer,
    })
}

#[test]
fn an_edit_never_waits_for_a_file_being_read() {
    let Some(p) = placed() else { return };
    let p = p.on_the_cut_page();
    let clip = p.clips()[0].id;
    let source = {
        let (doc, path) = p.footage.snapshot().expect("a document");
        let Some(lumit_core::model::ProjectItem::Footage(f)) = doc.item(p.footage.id()) else {
            panic!("the footage");
        };
        FootageReference::source_at(path.as_deref(), f).expect("its file")
    };
    let project = p.footage.project().expect("open");
    type Read<'a> = Box<dyn Fn() + Send + Sync + 'a>;
    let reads: [(&str, Read<'_>); 5] = [
        (
            "a clip's picture",
            Box::new(|| drop(p.layer.clip_thumbnail(clip, 64, None))),
        ),
        (
            "a file's rate",
            Box::new(|| drop(crate::api::roto::media_rate((p.project.id, p.footage.id())))),
        ),
        (
            "a file's sounds",
            Box::new(|| drop(p.footage.audio_streams())),
        ),
        (
            "a layer's sounds",
            Box::new(|| drop(p.layer.audio_streams())),
        ),
        (
            "a clip's sounds",
            Box::new(|| drop(p.layer.clip_audio_streams(clip))),
        ),
    ];
    for (what, read) in &reads {
        std::thread::scope(|s| {
            crate::probe::while_being_read(source.clone(), || {
                let reading = s.spawn(read);
                for _ in 0..30 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    let free = project.try_write().is_ok();
                    if !free {
                        crate::probe::while_being_read(source.clone(), || ());
                    }
                    assert!(free, "{what} holds the project while the file is read");
                }
                assert!(!reading.is_finished(), "{what} waits for the file");
            });
        });
    }
}

#[test]
fn a_placed_video_names_its_file_and_takes_another_in_its_place() {
    let Some(p) = placed() else { return };
    let file = ItemReference::Footage(p.footage.clone());
    assert_eq!(p.layer.get_source_item().expect("source"), Some(file));
    let other = p
        .project
        .new_composition("Other".into(), None)
        .expect("comp");
    let source = ItemReference::Composition(other.clone());
    let offered = |p: &Placed| {
        let rows = p.project.source_choices(vec![p.layer.clone()]);
        rows.expect("choices").iter().any(|c| c.item == source)
    };
    assert!(offered(&p));

    p.cut_in_two();
    assert!(offered(&p), "a cut leaves one file on the row");
    let before = p.clips();
    p.comp
        .edit_layers(
            vec![p.layer.id()],
            BridgeLayerEdit::ReplaceSource {
                item: source.clone(),
            },
            None,
        )
        .expect("replaced");
    assert_eq!(p.layer.get_source_item().expect("source"), Some(source));
    let after = p.clips();
    assert_eq!(after.len(), 2);
    for (was, is) in before.iter().zip(&after) {
        assert_eq!(is.source, ClipSource::Comp(other.id()));
        assert_eq!(
            (is.place_start, is.place_duration, is.source_in),
            (was.place_start, was.place_duration, was.source_in)
        );
    }
}

#[test]
fn replacing_a_picture_on_its_own_leaves_its_sound_on() {
    let Some(p) = placed() else { return };
    let nested = |name: &str| {
        let comp = p.project.new_composition(name.into(), None);
        comp.expect("comp")
    };
    let (first, second) = (nested("First"), nested("Second"));
    let layer = p
        .comp
        .add_precomp_layer(&first, None, None)
        .expect("nested");
    assert!(layer.get_info().expect("info").switches.audible);
    p.comp
        .edit_layers(
            vec![layer.id()],
            BridgeLayerEdit::ReplaceSource {
                item: ItemReference::Composition(second),
            },
            None,
        )
        .expect("replaced");
    assert!(layer.get_info().expect("info").switches.audible);
}

#[test]
fn a_placed_videos_footage_can_be_a_template_control() {
    use lumit_core::template::{rows, Fit, Picture, Value};
    let Some(p) = placed() else { return };
    let made = p
        .comp
        .add_controls(vec![BridgeRowRef {
            kind: BridgeRowKind::Source,
            layer: p.layer.id(),
            props: Vec::new(),
            owner: None,
            param: None,
            param_y: None,
            label: "Footage".into(),
        }])
        .expect("added");
    assert_eq!(made.len(), 1);
    let doc = p.doc();
    let template = doc.comp(p.comp.id()).and_then(|c| c.template());
    let target = template.expect("a template").controls[0].target.clone();
    let other = p
        .project
        .new_composition("Other".into(), None)
        .expect("comp");
    let mut doc = (*p.doc()).clone();
    let picture = Value::Picture(Picture {
        item: other.id(),
        size: (640, 480),
        fit: Fit::Fill,
    });
    assert!(rows::write(&mut doc, p.comp.id(), &target, &picture));
    let slot = &doc.comp(p.comp.id()).expect("comp").layers[0];
    let (was, is) = (p.clips().remove(0), row_clips(slot).remove(0));
    let ClipSource::Comp(fitted) = is.source else {
        panic!("the clip shows the picture given");
    };
    let fitted = doc.comp(fitted).expect("fitted");
    assert_eq!((fitted.width, fitted.height), (320, 240));
    assert_eq!(
        fitted.layers[0].kind,
        LayerKind::Precomp { comp: other.id() }
    );
    assert_eq!(
        (is.place_start, is.place_duration, is.source_in),
        (was.place_start, was.place_duration, was.source_in)
    );
}

#[test]
fn flow_is_set_on_a_placed_videos_clips_and_keeps_its_tuning() {
    let Some(p) = placed() else { return };
    p.cut_in_two();
    let info = || p.layer.get_info().expect("info");
    assert_eq!(info().interpolation, Some(BridgeRetimeInterp::Nearest));
    p.layer.set_flow_enabled(true).expect("on");
    let drawn = |p: &Placed| {
        let flows = |c: &Clip| BridgeRetimeInterp::read(&c.interpolation);
        p.clips().iter().map(flows).collect::<Vec<_>>()
    };
    assert_eq!(drawn(&p), [BridgeRetimeInterp::Flow; 2]);
    let mut tuned = info().flow.expect("a flow group");
    tuned.smoothness = 12.0;
    p.layer.set_flow_params(tuned).expect("tuned");
    p.layer.set_flow_enabled(false).expect("off");
    assert_eq!(drawn(&p), [BridgeRetimeInterp::Nearest; 2]);
    assert!(info().flow.is_none());
    p.layer.set_flow_enabled(true).expect("on again");
    assert_eq!(info().flow.expect("a flow group").smoothness, 12.0);
    p.project.undo().expect("undo");
    assert_eq!(drawn(&p), [BridgeRetimeInterp::Nearest; 2]);

    p.comp
        .edit_layers(
            vec![p.layer.id()],
            BridgeLayerEdit::Interpolation {
                value: BridgeRetimeInterp::Blend,
            },
            None,
        )
        .expect("blend");
    assert_eq!(drawn(&p), [BridgeRetimeInterp::Blend; 2]);
}

#[test]
fn an_environment_lit_by_a_placed_video_follows_it_into_a_copy_of_the_comp() {
    let Some(p) = placed() else { return };
    let light = p.comp.add_light_layer(0, None).expect("a light");
    let LayerKind::Light { light: held } = light.item().expect("light").kind else {
        panic!("a light");
    };
    let mut settings = held.settings();
    settings.environment.source = Some(p.layer.id());
    light
        .commit(Op::SetLightSettings {
            comp: p.comp.id(),
            layer: light.id(),
            settings,
        })
        .expect("lit");
    let copy = p.comp.duplicate(false).expect("copied");
    let doc = p.doc();
    let layers = &doc.comp(copy.id()).expect("the copy").layers;
    let video = layers
        .iter()
        .find(|l| matches!(l.kind, LayerKind::Sequence { .. }))
        .expect("the video");
    let lit = layers.iter().find_map(|l| match &l.kind {
        LayerKind::Light { light } => light.environment.source,
        _ => None,
    });
    assert_ne!(video.id, p.layer.id());
    assert_eq!(lit, Some(video.id));
}

#[test]
fn effects_that_read_a_placed_videos_file_find_it() {
    let Some(p) = placed() else { return };
    let item = p.footage.id();
    measure::note_footage_frame(item, 320, 240);
    let own = p.effect("track_points");
    let worn = p.clip_effect("track_points");
    let doc = p.doc();
    let comp = doc.comp(p.comp.id()).expect("comp");
    let row = p.row();
    assert_eq!(measure::source_frame(&doc, comp, &row), (320, 240));
    assert_eq!(lumit_text::seed::raster_size(&doc, comp, &row), (320, 240));
    for effect in [own, worn] {
        let inst = sources::instance(&row, effect).expect("worn");
        let asked = track_points::Analysis::of(inst, &row).expect("footage to track");
        assert_eq!(asked.source, item);
    }

    let print = |doc: &Arc<Document>| {
        let comp = doc.comp(p.comp.id()).expect("comp");
        bake_points::fingerprint(doc, comp, &comp.layers[0], own).expect("a fingerprint")
    };
    let mut moved = (*doc).clone();
    for held in &mut moved.items {
        if let ProjectItem::Footage(f) = held {
            f.media.relative_path = "another.mp4".into();
        }
    }
    assert_ne!(print(&doc), print(&Arc::new(moved)), "the bake is stale");
}

#[test]
fn particles_and_channels_on_a_clip_are_edited_there() {
    let Some(p) = placed() else { return };
    p.layer
        .set_switch(crate::api::layer::BridgeLayerSwitch::ThreeD, true)
        .expect("in 3D");
    let effect = p.clip_effect("particulate");
    let wires = p.layer.get_particle_wires(effect, 5, Vec::new());
    let wires = wires.expect("read").expect("handles");
    let free = |h: &&crate::api::particle_wires::BridgeParticleHandle| !h.rows.is_empty();
    let grip = wires.handles.iter().find(free).expect("a handle");
    let to: Vec<f64> = grip.at.iter().map(|v| v + 40.0).collect();
    let dragged = p
        .layer
        .drag_particle_handle(effect, 5, grip.id, to, Vec::new());
    let dragged = dragged.expect("dragged").expect("moved");
    assert!(!dragged.values.is_empty());
    assert_ne!(dragged.wires, wires);

    let file = lumit_media::index::tests_support::multichannel_exr(p._dir.path());
    let passes = p
        .project
        .import_footage(file.to_string_lossy().into_owned())
        .expect("imported");
    let mut clips = p.clips();
    clips[0].source = ClipSource::Footage(passes.id());
    p.set_clips(clips);
    let named = |p: &Placed| {
        let clips = p.clips();
        let worn = clips[0].effects.last().expect("worn");
        let list = &worn.extra[lumit_core::fx::effects::extract_channels::EXTRA_KEY];
        list["channels"].as_array().map_or(0, Vec::len)
    };
    let effect = p.clip_effect("extract_channels");
    assert_eq!(named(&p), 6);
    let mut clips = p.clips();
    let worn = clips[0].effects.last_mut().expect("worn");
    let key = lumit_core::fx::effects::extract_channels::EXTRA_KEY;
    worn.extra
        .insert(key.into(), serde_json::json!({ "channels": [] }));
    p.set_clips(clips);
    fire_effect_action(p.layer.clone(), effect, "reload".into(), None).expect("reloaded");
    assert_eq!(named(&p), 6);
}

#[test]
fn project_from_camera_takes_a_placed_video_as_its_picture() {
    let Some(p) = placed() else { return };
    let model = p.comp.add_solid_layer(None).expect("above");
    let doc = p.doc();
    let comp = doc.comp(p.comp.id()).expect("comp");
    assert_eq!(comp.layers[0].id, model.id());
    let found =
        lumit_core::model_material::projection_source(comp, model.id(), &[p.layer.id()], 0.0);
    assert_eq!(found, Some((None, p.layer.id())));
}

fn shaken(frames: u32) -> Analysis {
    let step = |i: u32| Step {
        similarity: [1.0, 0.0, if i.is_multiple_of(2) { 5.0 } else { -5.0 }, 0.0],
        homography: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        kept: 100,
        kept_similarity: 100,
        seen: 100,
        cut: false,
    };
    Analysis {
        fps: 60.0,
        rate_scale: 1.0,
        width: 320,
        height: 240,
        scale: 1.0,
        first: 0,
        frames,
        asked: frames,
        steps: (1..frames).map(step).collect(),
        runs: Vec::new(),
        readout: [0.0; 2],
    }
}

#[test]
fn stabilise_steadies_a_placed_video_from_its_row_and_from_its_clip() {
    let Some(p) = placed() else { return };
    let mut clip = p.clips().remove(0);
    let quarter = Rational::new(1, 4).expect("a quarter");
    clip.source_in = quarter;
    clip.place_start = quarter.checked_add(quarter).expect("a half");
    clip.place_duration = Rational::new(1, 1).expect("a second");
    clip.source_out = clip
        .source_in
        .checked_add(clip.place_duration)
        .expect("the end");
    p.set_clips(vec![clip]);
    for effect in [p.effect("stabilise"), p.clip_effect("stabilise")] {
        assert!(stabilise_status(p.layer.clone(), effect).analysable);
        p.steady_with(effect, shaken(120));
        let status = stabilise_status(p.layer.clone(), effect);
        assert_eq!(status.frames, 120);
        assert!(status.can_precomp && status.can_convert);
        fire_effect_action(p.layer.clone(), effect, "use_frame".into(), Some(30))
            .expect("the frame is taken");

        let (doc, row) = (p.doc(), p.row());
        let comp = doc.comp(p.comp.id()).expect("comp");
        let inst = sources::instance(&row, effect).expect("worn");
        assert!(stamp(&doc, comp, &row, inst, 1.0).is_some(), "it draws");
        let played = sources::played(&row, effect);
        for lt in [0.5, 0.75, 1.2] {
            let shown = p.clips()[0].source_time(lt);
            assert!((played.source_time_at(lt) - shown).abs() < 1e-9, "at {lt}");
        }
    }
}

#[test]
fn an_items_colour_space_is_drawn_on_a_placed_video() {
    const CONFIG: &str = r#"
ocio_profile_version: 1
roles:
  scene_linear: lin
  reference: lin
displays:
  sRGB:
    - !<View> {name: Standard, colorspace: lin}
colorspaces:
  - !<ColorSpace>
    name: lin
  - !<ColorSpace>
    name: dark
    to_reference: !<ExponentTransform> {value: [4, 4, 4, 1]}
"#;
    let Some(p) = placed() else { return };
    let Ok(mut renderer) = lumit_render::headless::HeadlessRenderer::new() else {
        return;
    };
    let path = p._dir.path().join("config.ocio");
    std::fs::write(&path, CONFIG).expect("a config");
    p.layer
        .commit(Op::SetColourConfig {
            config: Some(Box::new(MediaRef {
                relative_path: "config.ocio".into(),
                absolute_path: path.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            })),
        })
        .expect("loaded");
    let mut drawn = || {
        let doc = p.comp.document().expect("a document");
        let frame = renderer.render_rgba(&doc, p.comp.id(), 5, 0.25);
        frame.expect("a frame").0
    };
    let plain = drawn();
    p.footage
        .set_colour_space(Some("dark".into()))
        .expect("tagged");
    assert_ne!(plain, drawn());
}

#[test]
fn a_videos_picture_becomes_a_solid_and_comes_back_and_its_sound_stays() {
    let dir = tempfile::tempdir().expect("temp dir");
    let Some((project, comp, footage)) = two_stream_recording(dir.path()) else {
        return;
    };
    comp.add_footage_layer(&footage, None, None)
        .expect("placed");
    let rows = comp.get_layers().expect("layers");
    let [picture, sound] = [false, true].map(|heard| {
        let of_kind = |l: &&LayerReference| l.item().expect("a layer").audio_only == heard;
        rows.iter().find(of_kind).expect("a row").clone()
    });
    let p = Placed {
        _dir: dir,
        project,
        comp,
        footage,
        layer: picture,
    };
    let heard = sound.item().expect("sound");
    let before = p.clips();
    let (_, solid) = p.solid();
    p.replace(ItemReference::Solid(solid.clone()));
    assert_eq!(p.clips()[0].source, ClipSource::Solid(solid.id));
    assert_eq!(
        sound.item().expect("sound"),
        heard,
        "the sound is untouched"
    );
    p.project.undo().expect("undone");
    assert_eq!(p.clips(), before);
}

#[test]
fn a_clip_placed_in_the_nle_takes_the_size_of_what_replaces_it() {
    let Some(p) = placed().map(Placed::on_the_cut_page) else {
        return;
    };
    let held = |p: &Placed| p.clips()[0].placement.clone().expect("a placement");
    assert_eq!(held(&p).source, (320.0, 240.0));
    let (_, solid) = p.solid();
    let def = solid.definition().expect("a solid");
    p.replace(ItemReference::Solid(solid));
    assert_eq!(
        held(&p).source,
        (f64::from(def.width), f64::from(def.height))
    );
}

fn orange(name: &str, r: f64, width: u32) -> BridgeSolidDef {
    BridgeSolidDef {
        name: name.into(),
        colour: BridgeColourRgba {
            r,
            g: 0.5,
            b: 0.0,
            a: 1.0,
        },
        width,
        height: 48,
    }
}

#[test]
fn layer_settings_change_a_row_of_one_solid() {
    let Some(p) = placed() else { return };
    let (other, solid) = p.solid();
    let shared = solid.definition().expect("a solid");
    p.cut_in_two();
    p.replace(ItemReference::Solid(solid.clone()));
    assert_eq!(p.layer.solid_layer_count().expect("counted"), 2);

    let mut staged = (*p.doc()).clone();
    let picked = orange("Row", 1.0, 64).colour;
    crate::api::layer_solid::stage_solid(&mut staged, &p.layer, picked, false);
    let row = staged.comp(p.comp.id()).and_then(|c| {
        let found = c.layers.iter().find(|l| l.id == p.layer.id());
        found.and_then(|l| sources::item(&staged, l))
    });
    let shown = row.and_then(|id| staged.solid(id)).expect("a solid");
    assert_ne!(shown.colour, shared.colour, "seen while picking");

    let own = |p: &Placed| match p.layer.get_source_item().expect("source") {
        Some(ItemReference::Solid(solid)) => solid,
        other => panic!("{other:?}"),
    };
    p.layer
        .set_solid_settings(orange("Row", 1.0, 64), false, None)
        .expect("its own solid");
    let made = own(&p);
    assert_ne!(made, solid);
    assert_eq!(made.definition().expect("made").width, 64);
    assert_eq!(solid.definition().expect("shared"), shared);
    assert_eq!(p.layer.solid_layer_count().expect("counted"), 1);
    assert_eq!(other.solid_layer_count().expect("counted"), 1);

    p.layer
        .set_solid_settings(orange("Row", 0.2, 80), false, None)
        .expect("edited where it is");
    assert_eq!(own(&p), made);
    assert_eq!(made.definition().expect("made").width, 80);
}

#[test]
fn a_shared_solid_stays_put_when_one_layer_or_one_clip_changes() {
    let Some(p) = placed() else { return };
    let (other, solid) = p.solid();
    let shared = solid.definition().expect("a solid");
    p.cut_in_two();
    p.replace(ItemReference::Solid(solid.clone()));
    let (clips, kind) = (p.clips(), other.item().expect("a layer").kind);
    let settled = p.doc();

    let was = BridgeSolidDef::read(&shared);
    let recoloured = BridgeSolidDef {
        colour: orange("", 1.0, 1).colour,
        ..was.clone()
    };
    let resized = BridgeSolidDef { width: 64, ..was };
    for next in [recoloured, resized] {
        p.layer
            .set_solid_settings(next.clone(), false, Some(clips[0].id))
            .expect("the clip's own solid");
        let now = p.clips();
        assert_ne!(now[0].source, clips[0].source);
        assert_eq!(now[1], clips[1]);
        assert_eq!(other.item().expect("a layer").kind, kind);
        assert_eq!(solid.definition().expect("shared"), shared);
        p.project.undo().expect("undone");
        assert_eq!(*p.doc(), *settled);

        other
            .set_solid_settings(next, false, None)
            .expect("the layer's own solid");
        assert_ne!(other.item().expect("a layer").kind, kind);
        assert_eq!(p.clips(), clips);
        assert_eq!(solid.definition().expect("shared"), shared);
        p.project.undo().expect("undone");
        assert_eq!(*p.doc(), *settled);
    }
}

#[test]
fn in_between_frames_are_evened_out_where_the_clips_differ() {
    let Some(p) = placed() else { return };
    p.cut_in_two();
    let mut clips = p.clips();
    clips[1].interpolation = lumit_core::retime::Interpolation::Blend;
    p.set_clips(clips);
    p.layer
        .set_interpolation(BridgeRetimeInterp::Nearest)
        .expect("set");
    for clip in p.clips() {
        assert_eq!(
            BridgeRetimeInterp::read(&clip.interpolation),
            BridgeRetimeInterp::Nearest
        );
    }
}

#[test]
fn a_reversed_videos_template_picture_is_as_long_as_it_is_read() {
    use lumit_core::template::{rows, Fit, Picture, Target, Value};
    let Some(p) = placed() else { return };
    let mut clip = p.clips().remove(0);
    clip.retime = straight(2.0, 1.0);
    clip.source_in = seconds(2);
    clip.source_out = seconds(1);
    clip.place_duration = seconds(1);
    p.set_clips(vec![clip]);
    let made = p.comp.add_controls(vec![BridgeRowRef {
        kind: BridgeRowKind::Source,
        layer: p.layer.id(),
        props: Vec::new(),
        owner: None,
        param: None,
        param_y: None,
        label: "Footage".into(),
    }]);
    assert_eq!(made.expect("added").len(), 1);
    let mut doc = (*p.doc()).clone();
    let template = doc.comp(p.comp.id()).and_then(|c| c.template());
    let target: Target = template.expect("a template").controls[0].target.clone();
    doc.comp_mut(p.comp.id()).expect("comp").duration.0 = seconds(1);
    let picture = Value::Picture(Picture {
        item: p.footage.id(),
        size: (640, 480),
        fit: Fit::Fill,
    });
    assert!(rows::write(&mut doc, p.comp.id(), &target, &picture));
    let ClipSource::Comp(fitted) =
        row_clips(&doc.comp(p.comp.id()).expect("comp").layers[0])[0].source
    else {
        panic!("the clip shows the picture given");
    };
    assert_eq!(doc.comp(fitted).expect("fitted").duration.0, seconds(2));
}

fn wandering(frames: u32) -> Analysis {
    let mut analysis = shaken(frames);
    for (i, step) in (0u8..).zip(&mut analysis.steps) {
        step.similarity[2] = 5.0 * (f64::from(i) * 0.9).sin();
    }
    analysis
}

#[test]
fn stabilise_follows_a_cut_row_whose_clips_were_moved_and_sped_up() {
    let Some(p) = placed() else { return };
    p.cut_in_two();
    let mut clips = p.clips();
    clips[0].place_start = seconds(1);
    clips[1].place_start = seconds(0);
    clips[0].retime = straight(0.0, 1.5);
    clips[0].source_out = Rational::new(3, 2).expect("three halves");
    p.set_clips(clips);
    assert!(can_stabilise(p.layer.clone(), None));
    let effect = p.effect("stabilise");
    p.steady_with(effect, wandering(120));
    assert!(stabilise_status(p.layer.clone(), effect).can_convert);
    let keys = stabilise_bake_keyframes(p.layer.clone(), effect).expect("converted");
    let Animation::Keyframed(anchor) = p.row().transform.anchor_x.animation else {
        panic!("keys");
    };
    assert_eq!(anchor.len(), keys as usize);
    for half in [0, 1] {
        let within = |k: &&Keyframe| k.time >= seconds(half) && k.time < seconds(half + 1);
        let held: Vec<f64> = anchor.iter().filter(within).map(|k| k.value).collect();
        let moves = held.windows(2).filter(|w| (w[0] - w[1]).abs() > 1e-3);
        assert!(moves.count() > held.len() / 2, "second {half}: {held:?}");
    }
}

#[test]
fn stabilise_is_offered_where_it_steadies() {
    let Some(p) = placed() else { return };
    assert!(can_stabilise(p.layer.clone(), None));
    p.effect("stabilise");
    assert!(!can_stabilise(p.layer.clone(), None), "it has one");

    let p = p.on_the_cut_page();
    let clip = p.clips()[0].id;
    let inert = p.effect("stabilise");
    assert!(!stabilise_status(p.layer.clone(), inert).analysable);
    p.project.undo().expect("undone");
    assert!(!can_stabilise(p.layer.clone(), None));
    assert!(can_stabilise(p.layer.clone(), Some(clip)));
    let effect = p.clip_effect("stabilise");
    assert!(!can_stabilise(p.layer.clone(), Some(clip)), "it has one");
    p.steady_with(effect, shaken(120));
    let status = stabilise_status(p.layer.clone(), effect);
    assert!(status.analysable && status.can_precomp && !status.can_convert);
    assert!(stabilise_bake_keyframes(p.layer.clone(), effect).is_err());

    let made = make_stabilised_precomp(p.layer.clone(), effect, "Steady".into()).expect("made");
    let doc = p.doc();
    let comp = doc.comp(p.comp.id()).expect("comp");
    let row = comp.layers.iter().find(|l| l.id == made.id());
    let row = row.expect("the precomp layer");
    let LayerKind::Precomp { comp: inner } = row.kind else {
        panic!("a precomp");
    };
    let inner = &doc.comp(inner).expect("inner").layers[0];
    assert!(sources::wearing(inner, effect).is_some());
    assert!(p.clips()[0].effects.is_empty(), "the original gave it up");
    let status = stabilise_status(made.clone(), row.effects[0].id);
    assert_eq!(status.stage, BridgeTrackStage::Done);
    assert_eq!(status.reversing.as_deref(), Some(inner.name.as_str()));

    let nested = p.project.new_composition("Nested".into(), None);
    p.replace(ItemReference::Composition(nested.expect("comp")));
    assert!(!can_stabilise(p.layer.clone(), Some(clip)), "no footage");
}

#[test]
fn a_frame_a_clip_is_held_on_goes_with_the_clip() {
    let Some(p) = placed().map(Placed::on_the_cut_page) else {
        return;
    };
    let mut clip = p.clips().remove(0);
    clip.place_start = seconds(1);
    p.set_clips(vec![clip]);
    let effect = p.clip_effect("stabilise");
    let fps = p.comp.composition().expect("comp").frame_rate.fps();
    let frame = (1.5 * fps).round() as u64;
    fire_effect_action(p.layer.clone(), effect, "use_frame".into(), Some(frame))
        .expect("the frame is taken");
    let row = p.row();
    let inst = sources::instance(&row, effect).expect("worn");
    let Some(lumit_core::model::EffectValue::Float(at)) = inst.param("reference") else {
        panic!("a reference");
    };
    assert!((at.value_at(0.0) - 0.5).abs() < 1e-6);
}

#[test]
fn the_viewer_is_told_what_a_clips_stabilise_shows() {
    let Some(p) = placed() else { return };
    let effect = p.clip_effect("stabilise");
    let folded = BridgeTimelineControls {
        visible: Vec::new(),
        reveal: Vec::new(),
    };
    let read = p.comp.read_timeline(None, Some(folded)).expect("read");
    let clip = &read.model.layers[0].info.clips[0];
    assert!(!clip.controls_loaded);
    let worn = clip.effects.iter().find(|e| e.id == effect);
    let values = &worn.expect("worn").values;
    for id in ["mode", "show_points", "point_size"] {
        assert!(values.iter().any(|v| v.id == id), "{id}");
    }
}

#[test]
fn a_clip_with_a_transform_of_its_own_is_steadied_as_a_layer_is() {
    let Some(p) = placed() else { return };
    let Ok(mut renderer) = lumit_render::headless::HeadlessRenderer::new() else {
        return;
    };
    let effect = p.clip_effect("stabilise");
    let mut drawn = || {
        let frame = renderer.render_rgba(&p.doc(), p.comp.id(), 7, 0.5);
        frame.expect("a frame").0
    };
    let as_shot = drawn();
    p.steady_with(effect, wandering(120));
    let steady = drawn();
    assert_ne!(as_shot, steady);

    let settings = p.comp.composition().expect("comp");
    let canvas = (f64::from(settings.width), f64::from(settings.height));
    let mut clip = p.clips().remove(0);
    let mut own = PicturePlacement::new((320.0, 240.0), canvas, Sizing::Original);
    own.transform = p.row().transform;
    clip.placement = Some(Box::new(own));
    let centred = PicturePlacement::new(canvas, canvas, Sizing::Original).transform;
    use lumit_core::model::TransformProp as T;
    let mut ops: Vec<Op> = [
        (T::AnchorX, centred.anchor_x),
        (T::AnchorY, centred.anchor_y),
        (T::PositionX, centred.position_x),
        (T::PositionY, centred.position_y),
        (T::ScaleX, centred.scale_x),
        (T::ScaleY, centred.scale_y),
    ]
    .into_iter()
    .map(|(prop, value)| Op::SetTransformProperty {
        comp: p.comp.id(),
        layer: p.layer.id(),
        prop,
        animation: value.animation,
    })
    .collect();
    ops.push(Op::SetSequenceClips {
        comp: p.comp.id(),
        layer: p.layer.id(),
        clips: vec![clip],
    });
    p.layer.commit(Op::Batch { ops }).expect("placed");
    let on_canvas = drawn();
    let off = |a: &[u8], b: &[u8]| {
        let sum: u64 = a
            .iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        sum as f64 / a.len() as f64
    };
    assert!(off(&steady, &on_canvas) < 0.25 * off(&as_shot, &steady));
}

#[test]
fn a_frozen_frame_is_held_on_the_picture_its_clip_is() {
    use lumit_core::model::EffectValue;
    let Some(p) = placed().map(Placed::on_the_cut_page) else {
        return;
    };
    p.clip_effect("stabilise");
    let mut clips = p.clips();
    for row in &mut clips[0].effects[0].params {
        if row.id == "reference" {
            row.value = EffectValue::Float(Property::fixed(0.1));
        }
    }
    let was = clips[0].source_in.to_f64() + 0.1;
    let id = clips[0].id;
    p.set_clips(clips);
    p.comp.cut_freeze(id, 12, 6, false).expect("frozen");
    let clips = p.clips();
    let frozen = clips.iter().find(|c| c.retime.is_some()).expect("a freeze");
    let Some(EffectValue::Float(at)) = frozen.effects[0].param("reference") else {
        panic!("a reference");
    };
    assert!(frozen.source_in.to_f64() > was, "frozen after it");
    let held = frozen.source_in.to_f64() + at.value_at(0.0);
    assert!((held - was).abs() < 1e-5, "{held} for {was}");
}

#[test]
fn a_solid_as_big_as_the_composition_stays_centred_when_one_row_resizes_it() {
    let Some(p) = placed() else { return };
    let (_, solid) = p.solid();
    let settings = p.comp.composition().expect("comp");
    let canvas = (f64::from(settings.width), f64::from(settings.height));
    let done = p.comp.cut_place_solid(None, &solid, 0).expect("placed");
    assert_eq!(done, BridgeCutResult::Done);
    let layer = p.comp.get_layers().expect("layers").remove(0);
    let p = Placed { layer, ..p };
    assert!(p.clips()[0].placement.is_none());
    let halved = BridgeSolidDef {
        height: settings.height,
        ..orange("Half", 1.0, settings.width / 2)
    };
    p.layer
        .set_solid_settings(halved, false, None)
        .expect("its own");
    let held = p.clips()[0].placement.clone().expect("a placement");
    let half = (canvas.0 / 2.0, canvas.1);
    let centred = PicturePlacement::new(half, canvas, Sizing::Original);
    assert_eq!(held.source, half);
    assert_eq!(held.transform, centred.transform);
}
