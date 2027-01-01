use crate::api::project::ProjectReference;
use crate::api::state::lookup;

pub(crate) fn is_open(document: uuid::Uuid) -> bool {
    lookup::open().iter().any(|state| {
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
    project.stop_blenders_where(true);
    lumit_project::conversions::closed();
}
