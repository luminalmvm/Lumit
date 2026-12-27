use crate::api::project::ProjectReference;

pub(crate) fn let_go(project: &ProjectReference) {
    crate::api::share::stop(project.id);
    crate::claim::release(project.id);
    crate::api::cut::forget_copied(project.id);
    project.stop_blenders_where(true);
    let state = project.state().ok();
    let closing = state.and_then(|s| Some(s.read().ok()?.store.snapshot().id));
    if let Some(closing) = closing {
        crate::export::keep_analyses(|id| id == closing);
    }
}
