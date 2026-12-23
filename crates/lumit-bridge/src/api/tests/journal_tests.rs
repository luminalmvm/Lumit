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
