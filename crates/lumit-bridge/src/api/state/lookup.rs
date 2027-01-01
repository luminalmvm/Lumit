use super::{LumitBridgeState, PROJECTS};
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};
use uuid::Uuid;

pub(crate) type State = RwLock<LumitBridgeState>;
type Stages = BTreeMap<Uuid, (Weak<State>, bool)>;
static STAGES: LazyLock<Mutex<Stages>> = LazyLock::new(Mutex::default);

fn healed(state: Arc<State>) -> Arc<State> {
    if state.is_poisoned() {
        note!("An edit ended early; the project carries on as it last was");
        state.clear_poison();
        if let Ok(held) = state.try_read() {
            held.journal.clear_poison();
            held.store.close_undo_groups();
        }
    }
    state
}

#[frb(ignore)]
pub(crate) fn snapshot(
    project: &State,
) -> Result<(Arc<lumit_core::model::Document>, Option<std::path::PathBuf>), BridgeError> {
    let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
    Ok((state.store.snapshot(), state.path.clone()))
}

#[frb(ignore)]
pub(crate) fn project(id: Uuid) -> Result<Arc<State>, BridgeError> {
    if PROJECTS.is_poisoned() {
        PROJECTS.clear_poison();
    }
    let open = PROJECTS
        .read()
        .map_err(|_| BridgeError::ReadFailed)?
        .get(&id)
        .cloned();
    if let Some(state) = open {
        return Ok(healed(state));
    }
    STAGES
        .lock()
        .map_err(|_| BridgeError::ReadFailed)?
        .get(&id)
        .and_then(|(state, _)| state.upgrade())
        .map(healed)
        .ok_or(BridgeError::InvalidProject)
}

pub(crate) fn while_open<T>(found: Result<T, BridgeError>) -> Result<Option<T>, BridgeError> {
    match found {
        Err(BridgeError::InvalidProject) => Ok(None),
        found => found.map(Some),
    }
}

pub(crate) fn open() -> Vec<Arc<State>> {
    if PROJECTS.is_poisoned() {
        PROJECTS.clear_poison();
    }
    let open: Vec<_> = PROJECTS
        .read()
        .map(|open| open.values().cloned().collect())
        .unwrap_or_default();
    open.into_iter().map(healed).collect()
}

pub(crate) fn attach(id: Uuid, state: &Arc<State>, sample: bool) -> Result<(), BridgeError> {
    STAGES
        .lock()
        .map_err(|_| BridgeError::WriteFailed)?
        .insert(id, (Arc::downgrade(state), sample));
    Ok(())
}

pub(crate) fn detach(id: Uuid) {
    if let Ok(mut stages) = STAGES.lock() {
        stages.remove(&id);
    }
}

pub(crate) fn sample(id: Uuid) -> bool {
    STAGES
        .lock()
        .is_ok_and(|stages| stages.get(&id).is_some_and(|(_, sample)| *sample))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    #[test]
    fn a_project_is_edited_and_saved_after_an_edit_that_ends_early() {
        let dir = tempfile::tempdir().unwrap();
        let _journals = crate::api::state::journals_in(&dir.path().join("journals"));
        let open = LumitBridgeState::new_project(None).unwrap();
        let state = project(open.id).unwrap();
        let ended = catch_unwind(AssertUnwindSafe(|| {
            let held = state.write().unwrap();
            let _journal = held.journal.lock().unwrap();
            panic!("an edit that ends early");
        }));
        assert!(ended.is_err() && state.is_poisoned());

        open.new_composition("Later".into(), None).unwrap();
        let journal = state.read().unwrap().journal.lock().unwrap().clone();
        assert!(!journal.unwrap().read().unwrap().is_empty());
        let path = dir.path().join("kept.lum").to_string_lossy().into_owned();
        let saved = open.save(path).unwrap();
        let (document, _) = lumit_project::open(std::path::Path::new(&saved)).unwrap();
        assert!(document.items.iter().any(|item| item.name() == "Later"));
        assert!(!open.is_dirty().unwrap());
        open.close().unwrap();
    }

    #[test]
    fn an_edit_after_one_that_ended_early_is_a_step_of_its_own() {
        let open = LumitBridgeState::new_project(None).unwrap();
        let state = project(open.id).unwrap();
        let ended = catch_unwind(AssertUnwindSafe(|| {
            let held = state.write().unwrap();
            held.store.begin_undo_group();
            panic!("a group that ends early");
        }));
        assert!(ended.is_err());
        for name in ["First", "Second"] {
            open.new_composition(name.into(), None).unwrap();
        }
        open.undo().unwrap();
        let document = state.read().unwrap().store.snapshot();
        let names: Vec<_> = document.items.iter().map(|item| item.name()).collect();
        assert!(names.contains(&"First") && !names.contains(&"Second"));
        open.close().unwrap();
    }

    #[test]
    fn an_edit_is_whole_when_telling_of_it_ends_early() {
        let open = LumitBridgeState::new_project(None).unwrap();
        let store = Arc::clone(&project(open.id).unwrap().read().unwrap().store);
        store.set_callback(Arc::new(|_| panic!("telling that ends early")));
        let edit = || open.new_composition("Told".into(), None);
        assert!(catch_unwind(AssertUnwindSafe(edit)).is_err());
        store.set_callback(Arc::new(|_| {}));

        let held = || {
            let document = store.snapshot();
            document.items.iter().any(|item| item.name() == "Told")
        };
        assert!(open.is_dirty().unwrap() && held());
        open.undo().unwrap();
        assert!(!held());
        open.redo().unwrap();
        assert!(held());
        open.close().unwrap();
    }
}
