use super::*;

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
#[frb(ignore)]
pub(super) fn prime_playback(state: &mut WorkerState) {
    if crate::export::export_running() || crate::turns::in_background() {
        return;
    }
    let Some((_, comp, frame, scale)) = &state.last_shown else {
        return;
    };
    let _stop = lumit_render::cancel::Scope::new(state.epochs.any.token());
    let Some(doc) = measure_document(&state.project) else {
        return;
    };
    state.renderer.prime_playback(
        &doc,
        comp.id,
        *frame,
        frame.saturating_add(crate::playback::MAX_LOOKAHEAD as u64),
        still_quality(*scale),
    );
}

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
