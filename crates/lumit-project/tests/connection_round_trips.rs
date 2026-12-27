#![allow(clippy::unwrap_used)]

use lumit_core::{
    connections::pending,
    model::{Document, MediaRef, ProjectItem},
    ops::{apply, Op},
    store::DocumentStore,
};
use lumit_project::{
    connections::{forget, picked},
    fingerprint_path, open,
    pack::{restore_packed, save_packed, PackSource},
    rebase_for_save, resolve_all_media, save, JournalFile,
};
use std::path::Path;
use uuid::Uuid;

fn media(relative: &str, absolute: &str) -> MediaRef {
    MediaRef {
        relative_path: relative.into(),
        absolute_path: absolute.into(),
        fingerprint: None,
        extra: Default::default(),
    }
}

fn add(doc: &mut Document, reference: MediaRef) -> Uuid {
    let id = Uuid::now_v7();
    let mut footage: lumit_core::model::FootageItem = serde_json::from_value(serde_json::json!({
        "id":id,"name":"shot.wav","media":{"relative_path":""}
    }))
    .unwrap();
    footage.media = reference;
    doc.items.push(ProjectItem::Footage(footage));
    id
}

fn round_trip(doc: &Document, dir: &Path, expected: &Document) -> Document {
    let path = dir.join("edit.lum");
    save(&rebase_for_save(doc, dir), &path).unwrap();
    let (opened, _) = open(&path).unwrap();
    let control = dir.join("control.lum");
    save(expected, &control).unwrap();
    let archive = |file: &Path| {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
        let entry = zip.by_name("project.json").unwrap();
        serde_json::from_reader::<_, serde_json::Value>(entry).unwrap()
    };
    assert_eq!(archive(&path), archive(&control));
    opened
}

#[test]
fn removing_a_computer_after_import_keeps_the_location() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new();
    let file = r"\\stage.invalid\media\shot.wav";
    picked([file]).unwrap();
    let id = add(&mut doc, media("shot.wav", file));
    let mut expected = doc.clone();
    expected.packed_ref_mut(id).unwrap().relative_path = file.into();
    forget("stage.invalid").unwrap();
    std::fs::write(dir.path().join("shot.wav"), b"unrelated sound").unwrap();
    resolve_all_media(&mut doc, dir.path(), &[]);
    let opened = round_trip(&doc, dir.path(), &expected);
    assert_eq!(pending(&opened)[0].files, [file]);
    assert_eq!(doc.packed_ref(id).unwrap().absolute_path, file);
}

#[test]
fn a_replacement_on_another_drive_supersedes_the_old_share() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new();
    let old = r"\\old.invalid\media\shot.wav";
    let id = add(&mut doc, media(old, ""));
    let file = dir.path().join("local.wav");
    std::fs::write(&file, b"new sound").unwrap();
    apply(
        &mut doc,
        &Op::SetMediaRef {
            id,
            media: Box::new(media(old, file.to_str().unwrap())),
        },
    )
    .unwrap();
    let mut expected = doc.clone();
    let next = expected.packed_ref_mut(id).unwrap();
    next.relative_path = "local.wav".into();
    next.fingerprint = Some(fingerprint_path(&file).unwrap());
    let mut opened = round_trip(&doc, dir.path(), &expected);
    assert!(resolve_all_media(&mut opened, dir.path(), &[]).1.is_empty());
    assert_eq!(Path::new(opened.packed_ref(id).unwrap().on_disk()), file);
}

#[test]
fn removing_a_computer_between_undo_and_redo_keeps_the_choice() {
    let dir = tempfile::tempdir().unwrap();
    let file = r"\\grade.invalid\media\show.ocio";
    picked([file]).unwrap();
    let store = DocumentStore::new(Document::new());
    store
        .commit(Op::SetColourConfig {
            config: Some(Box::new(media("", file))),
        })
        .unwrap();
    store.undo().unwrap().unwrap();
    forget("grade.invalid").unwrap();
    let doc = store.redo().unwrap().unwrap();
    let mut expected = (*doc).clone();
    expected.colour.config.as_mut().unwrap().relative_path = file.into();
    let opened = round_trip(&doc, dir.path(), &expected);
    assert_eq!(pending(&opened)[0].files, [file]);
}

#[test]
fn legacy_fallback_survives_open_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let file = r"\\legacy.invalid\media\shot.wav";
    let mut doc = Document::new();
    let mut old = media("clips/shot.wav", "");
    old.extra.insert("absolute_path".into(), file.into());
    let id = add(&mut doc, old);
    let path = dir.path().join("legacy.lum");
    save(&doc, &path).unwrap();
    let (mut legacy, _) = open(&path).unwrap();
    resolve_all_media(&mut legacy, dir.path(), &[]);
    let mut expected = legacy.clone();
    expected.packed_ref_mut(id).unwrap().relative_path = file.into();
    let opened = round_trip(&legacy, dir.path(), &expected);
    assert_eq!(pending(&opened)[0].files, [file]);
    assert_eq!(
        legacy.packed_ref(id).unwrap().relative_path,
        "clips/shot.wav"
    );
    assert_eq!(legacy.packed_ref(id).unwrap().absolute_path, file);
    std::fs::create_dir(dir.path().join("clips")).unwrap();
    let local = dir.path().join("clips/shot.wav");
    std::fs::write(&local, b"moved sound").unwrap();
    let (mut moved, _) = open(&path).unwrap();
    assert!(resolve_all_media(&mut moved, dir.path(), &[]).1.is_empty());
    assert_eq!(Path::new(moved.packed_ref(id).unwrap().on_disk()), local);
    assert!(pending(&moved).is_empty());
}

#[test]
fn a_journal_restores_the_choice_when_the_computer_is_no_longer_known() {
    let dir = tempfile::tempdir().unwrap();
    let file = r"\\journal.invalid\media\shot.wav";
    let mut doc = Document::new();
    let id = add(&mut doc, media("shot.wav", file));
    let mut expected = doc.clone();
    expected.packed_ref_mut(id).unwrap().relative_path = file.into();
    let journal = JournalFile::at_path(dir.path().join("journal"));
    journal
        .append(&Op::AddItem {
            index: 0,
            item: Box::new(doc.items.remove(0)),
        })
        .unwrap();
    for op in journal.read().unwrap() {
        apply(&mut doc, &op).unwrap();
    }
    let opened = round_trip(&doc, dir.path(), &expected);
    assert_eq!(pending(&opened)[0].files, [file]);
}

#[test]
fn save_as_rebases_only_resolved_file_links() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("copy");
    std::fs::create_dir(&child).unwrap();
    let file = dir.path().join("local.wav");
    std::fs::write(&file, b"original").unwrap();
    std::fs::write(child.join("local.wav"), b"another sound").unwrap();
    let mut doc = Document::new();
    let id = add(&mut doc, media("file:local.wav", ""));
    add(&mut doc, media("file:missing%20file.wav", ""));
    let path = dir.path().join("original.lum");
    save(&doc, &path).unwrap();
    let (mut original, _) = open(&path).unwrap();
    resolve_all_media(&mut original, dir.path(), &[]);
    let mut expected = doc.clone();
    let next = expected.packed_ref_mut(id).unwrap();
    next.relative_path = "../local.wav".into();
    next.fingerprint = Some(fingerprint_path(&file).unwrap());
    let mut opened = round_trip(&original, &child, &expected);
    resolve_all_media(&mut opened, &child, &[]);
    assert_eq!(
        std::fs::read(opened.packed_ref(id).unwrap().on_disk()).unwrap(),
        b"original"
    );
}

#[test]
fn verified_packed_media_needs_no_connection() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new();
    let id = add(&mut doc, media(r"\\packed.invalid\media\shot.wav", ""));
    let file = dir.path().join("source.wav");
    std::fs::write(&file, b"packed sound").unwrap();
    let path = dir.path().join("packed.lum");
    save_packed(
        &doc,
        &path,
        None,
        &[PackSource {
            item: id,
            files: vec![file.clone()],
        }],
        &mut |_, _| true,
    )
    .unwrap();
    std::fs::remove_file(file).unwrap();
    let (mut opened, _) = open(&path).unwrap();
    let dest = dir.path().join("copies");
    let (count, missing) =
        restore_packed(&mut opened, &[path], dir.path(), &dest, &mut |_, _| true).unwrap();
    assert_eq!(count, 1);
    assert!(missing.is_empty());
    assert!(resolve_all_media(&mut opened, dir.path(), &[]).1.is_empty());
    assert!(pending(&opened).is_empty());
    assert_eq!(
        std::fs::read(opened.packed_ref(id).unwrap().on_disk()).unwrap(),
        b"packed sound"
    );
}

#[cfg(unix)]
#[test]
fn a_doubled_separator_still_opens_the_local_volume() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shot.wav");
    std::fs::write(&file, b"sound").unwrap();
    let mut doc = Document::new();
    add(&mut doc, media(&format!("/{}", file.display()), ""));
    let path = dir.path().join("mounted.lum");
    save(&doc, &path).unwrap();
    let (mut opened, _) = open(&path).unwrap();
    assert!(pending(&opened).is_empty());
    assert!(resolve_all_media(&mut opened, dir.path(), &[]).1.is_empty());
}

#[test]
fn several_shares_name_only_the_computer() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new();
    add(&mut doc, media(r"\\cut.invalid\foley\bird.wav", ""));
    add(&mut doc, media(r"\\CUT.invalid\music\title.wav", ""));
    let path = dir.path().join("cut.lum");
    save(&doc, &path).unwrap();
    let (opened, _) = open(&path).unwrap();
    let requests = pending(&opened);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].location, r"\\cut.invalid");
    assert_eq!(requests[0].files.len(), 2);
}
