use crate::api::project::ProjectReference;
use crate::api::state::PROJECTS;
use lumit_core::model::Document;

pub(crate) fn is_open(document: uuid::Uuid) -> bool {
    any_open(|open| open.id == document)
}

pub(crate) fn shares_items(document: &Document) -> bool {
    any_open(|open| open.items.iter().any(|i| document.item(i.id()).is_some()))
}

fn any_open(test: impl Fn(&Document) -> bool) -> bool {
    let open = PROJECTS.read().map(|p| p.values().cloned().collect());
    let open: Vec<_> = open.unwrap_or_default();
    open.iter().any(|state| {
        let state = state.read();
        state.is_ok_and(|state| test(&state.store.snapshot()))
    })
}

pub(crate) fn let_go(project: &ProjectReference) {
    crate::api::share::stop(project.id);
    crate::claim::release(project.id);
    if let Some(id) = project
        .state()
        .ok()
        .and_then(|state| state.read().ok().map(|s| s.store.snapshot().id))
    {
        #[cfg(feature = "media")]
        crate::audio::prepare_mix::close(id);
        crate::export::keep_analyses(|doc| doc == id);
    }
    crate::api::cut::forget_copied(project.id);
    project.stop_blenders_where(true);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn another_copy_of_an_open_project_shares_its_items() {
        let project = crate::api::state::LumitBridgeState::new_project(None).unwrap();
        project.new_composition("Scene".into(), None).unwrap();
        let state = project.state().unwrap();
        let mut copy = Document::clone(&state.read().unwrap().store.snapshot());
        drop(state);
        copy.id = uuid::Uuid::now_v7();
        assert!(shares_items(&copy) && !is_open(copy.id));
        project.close().unwrap();
        assert!(!shares_items(&copy));
    }
}
