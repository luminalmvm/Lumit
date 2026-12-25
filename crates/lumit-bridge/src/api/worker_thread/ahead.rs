use super::*;

#[frb(ignore)]
pub(super) fn read_sims_ahead(state: &mut WorkerState) {
    if crate::export::export_running() {
        state.ahead_done = true;
        return;
    }
    let room = if state.disk_sent.location.1.is_some() {
        let Some(room) = state.disk_sent.room else {
            return;
        };
        let cap = state.disk_sent.budget.min(room);
        cap.saturating_sub(state.disk.stats().0)
    } else {
        0
    };
    let _stop = lumit_render::cancel::Scope::new(state.epochs.any.token());
    state.ahead_done = !state.renderer.read_sims_ahead(room);
}
