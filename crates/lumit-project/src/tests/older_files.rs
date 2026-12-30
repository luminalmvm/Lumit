use super::*;
use lumit_core::captions::{titles, Captions, CaptionsEdit};
use lumit_core::model::{Composition, LinearColour, TextDocument, TransformGroup};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::text::TextAnimator;
use lumit_core::time::{Duration, FrameRate, Rational};
use std::sync::Arc;

fn captions(said: &str) -> Arc<Captions> {
    let text = format!("1\n00:00:01,000 --> 00:00:02,000\n{said}\n");
    Arc::new(serde_json::from_value(serde_json::json!({ "cues": cues(&text) })).unwrap())
}

fn cues(text: &str) -> Vec<lumit_core::captions::cues::Cue> {
    lumit_core::captions::srt::read(text).unwrap()
}

fn text_layer(captions: Option<Arc<Captions>>) -> Layer {
    let mut document: TextDocument = serde_json::from_value(serde_json::json!({
        "text": "One two",
        "size": 60.0,
        "fill": [1.0, 1.0, 1.0, 1.0],
    }))
    .unwrap();
    document.captions = captions;
    lumit_core::edits::base_layer(
        "Text".into(),
        LayerKind::Text { document },
        Rational::new(10, 1).unwrap(),
        TransformGroup::default(),
    )
}

fn holding(layer: Layer) -> Document {
    let mut doc = Document::new();
    doc.items
        .push(ProjectItem::Composition(Arc::new(Composition {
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
            name: "Main".into(),
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::new(25, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![layer],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        })));
    doc
}

fn comp(doc: &Document) -> &Composition {
    match &doc.items[0] {
        ProjectItem::Composition(comp) => comp,
        other => panic!("not a composition: {other:?}"),
    }
}

/// `doc` as Lumit 0.12.0 wrote it, at `path`.
fn written_before(doc: &Document, path: &Path) {
    written_by("0.12.0", doc, path);
}

fn written_by(version: &str, doc: &Document, path: &Path) {
    written_as("0.5.0", version, doc, path);
}

fn written_as(schema: &str, version: &str, doc: &Document, path: &Path) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    let opts = SimpleFileOptions::default();
    zip.start_file("manifest.json", opts).unwrap();
    let manifest = serde_json::json!({
        "format": "lumit-project",
        "schema_version": schema,
        "written_by": format!("lumit {version}"),
        "min_reader": "0.1.0",
    });
    zip.write_all(manifest.to_string().as_bytes()).unwrap();
    zip.start_file("project.json", opts).unwrap();
    zip.write_all(serde_json::to_string(doc).unwrap().as_bytes())
        .unwrap();
    zip.finish().unwrap();
}

fn said(doc: &Document) -> Vec<String> {
    let comp = comp(doc);
    let read = titles::read(doc, &comp.layers[0]).unwrap();
    read.cues.iter().map(|cue| cue.text()).collect()
}

fn clips(doc: &Document) -> Vec<Clip> {
    match &comp(doc).layers[0].kind {
        LayerKind::Sequence { clips } => clips.to_vec(),
        other => panic!("not a row of clips: {other:?}"),
    }
}

#[test]
fn a_journal_from_before_captions_were_clips_still_replays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let doc = holding(text_layer(Some(captions("Hello"))));
    written_before(&doc, &path);
    let (main, layer) = (comp(&doc).id, comp(&doc).layers[0].id);
    let edit = |said: &str| Op::EditCaptions {
        comp: main,
        layer,
        edit: Box::new(CaptionsEdit::Cues {
            at: 0,
            remove: 1,
            cues: captions(said).cues.clone(),
        }),
    };
    let ops = [edit("Hello there"), edit("Goodbye")];
    let (doc, found, applied) = recover(&path, |_| Ok(ops.to_vec()), |_, _| true).unwrap();
    assert_eq!((found, applied), (2, 2));
    assert!(titles::is_row(&comp(&doc).layers[0]));
    assert_eq!(said(&doc), ["Goodbye"]);

    let (stopped, _, applied) = recover(&path, |_| Ok(ops.to_vec()), |done, _| done < 1).unwrap();
    assert_eq!(
        (applied, said(&stopped)),
        (1, vec!["Hello there".to_owned()])
    );

    let mut later = clips(&doc)[0].clone();
    later.place_start = Rational::new(3, 1).unwrap();
    let after = Op::SetSequenceClips {
        comp: main,
        layer,
        clips: vec![later.clone()],
    };
    let ops = [&ops[..], &[after]].concat();
    let (doc, _, applied) = recover(&path, |_| Ok(ops.to_vec()), |_, _| true).unwrap();
    assert_eq!((applied, clips(&doc)), (3, vec![later]));
}

#[test]
fn a_journal_made_after_captions_became_clips_replays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    written_before(&holding(text_layer(Some(captions("Hello")))), &path);
    let (doc, _) = open(&path).unwrap();
    let main = comp(&doc);
    let mut later = clips(&doc)[0].clone();
    later.place_start = Rational::new(3, 1).unwrap();
    let op = Op::SetSequenceClips {
        comp: main.id,
        layer: main.layers[0].id,
        clips: vec![later],
    };
    let (doc, _, applied) = recover(&path, |_| Ok(vec![op.clone()]), |_, _| true).unwrap();
    assert_eq!(applied, 1);
    let read = titles::read(&doc, &comp(&doc).layers[0]).unwrap();
    assert_eq!(read.cues[0].start, Rational::new(3, 1).unwrap());
}

#[test]
fn the_first_save_over_an_older_file_keeps_it_beside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    written_before(&holding(text_layer(Some(captions("Hello")))), &path);
    let old = fs::read(&path).unwrap();
    let (doc, _) = open(&path).unwrap();
    save(&doc, &path).unwrap();
    save(&doc, &path).unwrap();
    let kept = dir.path().join("edit (Lumit 0.12.0).lum");
    assert_eq!(fs::read(&kept).unwrap(), old);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(open(&path).unwrap().0, doc);

    written_before(&holding(text_layer(None)), &path);
    let (doc, _) = open(&path).unwrap();
    save(&doc, &path).unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

    written_before(&holding(text_layer(Some(captions("Removed")))), &path);
    let prior = fs::read(&path).unwrap();
    let (mut doc, _) = open(&path).unwrap();
    doc.items.clear();
    save(&doc, &path).unwrap();
    save(&doc, &path).unwrap();
    let second = dir.path().join("edit (Lumit 0.12.0) 2.lum");
    assert_eq!(fs::read(second).unwrap(), prior);
    assert_eq!(fs::read(kept).unwrap(), old);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn the_first_save_over_a_newer_lumits_file_keeps_it_beside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let mut doc = holding(text_layer(None));
    written_as(SCHEMA_VERSION, "99.1.0", &doc, &path);
    let newer = fs::read(&path).unwrap();
    doc.items.clear();
    save(&doc, &path).unwrap();
    save(&Document::new(), &path).unwrap();
    let kept = dir.path().join("edit (Lumit 99.1.0).lum");
    assert_eq!(fs::read(&kept).unwrap(), newer);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn a_file_only_newer_versions_read_right_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let reader = |doc: &Document| {
        save(doc, &path).unwrap();
        open(&path).unwrap().1.min_reader
    };
    let mut layer = text_layer(None);
    assert_eq!(reader(&holding(layer.clone())), MIN_READER);
    let second = Rational::new(1, 1).unwrap();
    let clip = |source| Clip::new(source, Rational::ZERO, second, Rational::ZERO, second);
    layer.kind = LayerKind::Sequence {
        clips: vec![clip(ClipSource::Adjustment)].into(),
    };
    assert_eq!(reader(&holding(layer)), SCHEMA_VERSION);
}

#[test]
fn letters_of_an_older_file_go_on_turning_about_their_own_middles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let mut layer = text_layer(None);
    if let LayerKind::Text { document } = &mut layer.kind {
        let mut turned = TextAnimator::new("Turn");
        turned.selector.basis = lumit_core::text::selector::SelectorBasis::Words;
        turned.rotation = lumit_core::anim::Property::fixed(30.0);
        document.animators.push(turned);
    }
    let doc = holding(layer);
    let marks = |path: &Path| match &comp(&open(path).unwrap().0).layers[0].kind {
        LayerKind::Text { document } => document.extra.len(),
        _ => 0,
    };
    save(&doc, &path).unwrap();
    assert_eq!(marks(&path), 0);
    written_before(&doc, &path);
    assert_eq!(marks(&path), 1);
}

#[test]
fn copies_in_a_file_from_before_they_took_their_layers_place_stay_put() {
    use lumit_core::fx::builtins::{instantiate, stamps_unplaced};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let mut layer = text_layer(None);
    layer.effects = vec![instantiate("clone_to_points").unwrap()];
    let doc = holding(layer);
    let unplaced = || {
        let doc = open(&path).unwrap().0;
        let kept = stamps_unplaced(&comp(&doc).layers[0].effects[0], "clone_layer");
        (kept, doc)
    };
    for version in ["0.11.0", "0.12.2-nightly.20261228.150"] {
        written_by(version, &doc, &path);
        assert!(!unplaced().0, "{version}");
    }
    for version in ["0.6.0", "0.10.3-nightly.20261106.92"] {
        written_by(version, &doc, &path);
        let (kept, doc) = unplaced();
        assert!(kept, "{version}");
        save(&doc, &path).unwrap();
        assert!(unplaced().0, "{version}, saved again");
    }
}

#[test]
fn recovering_effect_edits_from_before_copies_were_placed_keeps_them_unplaced() {
    use lumit_core::fx::builtins::{instantiate, stamps_unplaced};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let mut layer = text_layer(None);
    layer.effects = vec![instantiate("clone_to_points").unwrap()];
    let doc = holding(layer);
    let main = comp(&doc);
    let mut effects = main.layers[0].effects.clone();
    effects.push(instantiate("blur").unwrap());
    let edit = Op::SetLayerEffects {
        comp: main.id,
        layer: main.layers[0].id,
        effects,
    };
    for (version, kept) in [("0.10.2", true), ("0.12.0", false)] {
        written_by(version, &doc, &path);
        let (doc, _, applied) = recover(&path, |_| Ok(vec![edit.clone()]), |_, _| true).unwrap();
        let effects = &comp(&doc).layers[0].effects;
        assert_eq!((applied, effects.len()), (1, 2));
        assert_eq!(
            stamps_unplaced(&effects[0], "clone_layer"),
            kept,
            "{version}"
        );
    }
}

#[test]
fn a_camera_saved_before_0_4_keeps_its_view() {
    let kind = serde_json::json!({ "Camera": { "zoom": { "animation": { "Static": 800.0 } } } });
    let mut camera = text_layer(None);
    camera.kind = serde_json::from_value(kind).unwrap();
    camera.transform.position_z = lumit_core::anim::Property::fixed(-100.0);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    written_as("0.2.0", "0.3.3", &holding(camera), &path);
    let (doc, _) = open(&path).unwrap();
    let z = &comp(&doc).layers[0].transform.position_z;
    assert_eq!(z.value_at(0.0), -900.0);
    save(&doc, &path).unwrap();
    let (again, _) = open(&path).unwrap();
    assert_eq!(comp(&again).layers[0].transform.position_z, *z);
}
