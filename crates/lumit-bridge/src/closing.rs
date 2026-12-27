use crate::api::project::ProjectReference;

pub(crate) fn let_go(project: &ProjectReference) {
    crate::api::share::stop(project.id);
    crate::claim::release(project.id);
    crate::api::cut::forget_copied(project.id);
    project.stop_blenders_where(true);
    let doc = project
        .state()
        .ok()
        .and_then(|state| Some(state.read().ok()?.store.snapshot()));
    if let Some(doc) = doc {
        lumit_eval::kept_text::forget_document(&doc);
    }
}
