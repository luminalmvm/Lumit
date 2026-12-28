use super::*;

/// A project that was never saved leaves nothing behind when it closes. The
/// cache used to keep a journal folder for every project ever made.
#[test]
fn closing_a_never_saved_project_removes_its_journal() {
    let journals = tempfile::tempdir().expect("temp dir");
    let _journals = crate::api::state::journals_in(journals.path());
    let held = || std::fs::read_dir(journals.path()).expect("listed").count();

    let project = LumitBridgeState::new_project(None).expect("a new project");
    project
        .new_composition("Scene".into(), None)
        .expect("an edit");
    let state = project.state().expect("state");
    let journal = state
        .read()
        .expect("read")
        .journal
        .lock()
        .expect("journal")
        .clone();
    assert!(journal.is_some_and(|journal| journal.size() > 0));
    assert_eq!(held(), 1, "the edit was journalled");

    project.close().expect("closed");
    assert_eq!(held(), 0, "its journal and folders went with it");
}

#[test]
fn a_staged_bridge_edit_is_shown_but_never_committed_journalled_or_dirty() {
    let (project, layer) = project_with_layer();
    let dirty = project.is_dirty().expect("dirty");
    let history = project.history_entries().expect("history");
    let before = layer.get_volume_db().expect("volume");

    project.stage_arm().expect("arm");
    layer
        .set_volume_db(BridgeScalar::Static(-9.0))
        .expect("a staged edit is taken");
    project.stage_disarm().expect("disarm");

    let store = project
        .state()
        .expect("state")
        .read()
        .expect("read")
        .store
        .clone();
    let (staged, _) = store.staged(true).expect("a stage is open");
    let volume = staged
        .comp(layer.comp_id)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer.layer_id))
        .map(|l| l.volume_db.animation.clone());
    assert_eq!(volume, Some(lumit_core::anim::Animation::Static(-9.0)));
    assert_eq!(layer.get_volume_db().expect("volume"), before);
    assert_eq!(project.is_dirty().expect("dirty"), dirty);
    assert_eq!(project.history_entries().expect("history"), history);

    project.stage_end().expect("end");
    assert!(store.staged(true).is_none());
    assert_eq!(layer.get_volume_db().expect("volume"), before);
    layer
        .set_volume_db(BridgeScalar::Static(-9.0))
        .expect("a real edit");
    assert!(project.is_dirty().expect("dirty"));
}

fn footage_paths(project: &crate::api::project::ProjectReference) -> Vec<std::path::PathBuf> {
    let state = project.state().expect("state");
    let doc = state.read().expect("read").store.snapshot();
    paths(&doc)
}

fn paths(doc: &lumit_core::model::Document) -> Vec<std::path::PathBuf> {
    doc.items
        .iter()
        .filter_map(|item| match item {
            lumit_core::model::ProjectItem::Footage(f) => Some(&f.media.absolute_path),
            _ => None,
        })
        .map(|path| std::fs::canonicalize(path).unwrap_or_default())
        .collect()
}

#[test]
fn recovery_finds_the_footage_and_keeps_later_edits() {
    let journals = tempfile::tempdir().expect("temp dir");
    let _journals = crate::api::state::journals_in(journals.path());
    let dir = tempfile::tempdir().expect("temp dir");
    let (home, elsewhere) = (dir.path().join("project"), dir.path().join("card"));
    let clip = |folder: &std::path::Path, name: &str| {
        std::fs::create_dir_all(folder).expect("folder");
        std::fs::write(folder.join(name), name).expect("clip");
        folder.join(name).canonicalize().expect("clip")
    };
    let saved = clip(&home, "saved.mp4");
    let later = clip(&elsewhere, "later.mp4");
    let import = |project: &crate::api::project::ProjectReference, path: &std::path::Path| {
        project
            .import_footage(path.to_string_lossy().into_owned())
            .expect("imported");
    };
    let file = home.join("edit.lum").to_string_lossy().into_owned();
    let project = LumitBridgeState::new_project(None).expect("a new project");
    import(&project, &saved);
    project.save(file.clone()).expect("saved");
    import(&project, &later);
    let autosave = project.autosave(file.clone(), 5).expect("autosaved");

    let journal = project
        .state()
        .expect("state")
        .read()
        .expect("read")
        .journal
        .lock()
        .expect("journal")
        .clone()
        .expect("journalled");
    let _ = journal.size();
    let path = walk(journals.path()).expect("the journal");
    let torn = |text: &[u8]| {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(text))
            .expect("torn");
    };
    torn(b"{\"AddI");

    let restored = project
        .restore_journal(file.clone(), None)
        .expect("restored");
    assert_eq!((restored.found, restored.replayed), (1, 1));
    assert_eq!(footage_paths(&project), [saved.clone(), later.clone()]);

    project.new_composition("After".into(), None).expect("comp");
    assert_eq!(journal.read().expect("read").len(), 2, "a second crash");

    let autosave = std::path::Path::new(&autosave);
    let (mut doc, _) = lumit_project::open(autosave).expect("the autosave");
    let beside = autosave.parent().expect("its folder");
    crate::footage::find_all(&mut doc, Some(autosave), beside);
    assert_eq!(paths(&doc), [saved, later]);
}

fn walk(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            walk(&path)
        } else {
            Some(path)
        }
    })
}

#[test]
fn closing_a_project_keeps_the_cut_outs_of_the_one_that_replaced_it() {
    use lumit_render::roto::{propagated, publish, run_from_planes};
    let _store = track_store_test();
    let (old, _) = project_with_layer();
    let (new, layer) = project_with_layer();
    layer
        .add_effect(lumit_core::roto::ROTO_BRUSH.to_owned())
        .expect("a brush");
    let stack = layer.get_effects().expect("stack");
    let brush = stack.last().expect("the brush").id();
    let matte = run_from_planes(4, 4, 25.0, 1, &[(0, [1; 32], vec![255; 16])]);
    publish(brush, matte.expect("a run"));

    old.close().expect("closed");
    assert!(propagated(brush).is_some());
    old.close().expect("closed again, as File > Open does");
    assert!(propagated(brush).is_some());
    new.close().expect("closed");
    assert!(propagated(brush).is_none());
}
