use crate::api::project::ProjectReference;
use crate::api::state::PROJECTS;

pub(crate) fn is_open(document: uuid::Uuid) -> bool {
    let open = PROJECTS.read().map(|p| p.values().cloned().collect());
    let open: Vec<_> = open.unwrap_or_default();
    open.iter().any(|state| {
        let state = state.read();
        state.is_ok_and(|state| state.store.snapshot().id == document)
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
