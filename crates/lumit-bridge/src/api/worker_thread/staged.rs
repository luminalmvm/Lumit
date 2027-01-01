use std::cell::Cell;
use std::sync::Arc;

use lumit_core::model::Document;
use lumit_core::store::DocumentStore;

use super::{
    publish_preview, render_comp, BridgePlaybackMode, RenderCompRequest, WorkerResponseStream,
    WorkerState, PREVIEW_LANE,
};
use crate::api::BridgeError;

thread_local! {
    static AT: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

pub(super) fn render(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    at: Option<u64>,
) -> Result<(), BridgeError> {
    if state.playback.is_some() {
        return Ok(());
    }
    let Some((view, comp, shown, scale)) = state.last_shown.clone() else {
        return Ok(());
    };
    let store = {
        let project = state.project.state()?;
        let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
        Arc::clone(&project.store)
    };
    let opened = store.staging();
    let Some((document, _seq)) = store.staged(true) else {
        let prefix = state.prefix.clone();
        let plays = state.fill_at.as_ref().filter(|at| at.0.id == comp.id);
        let play_scale = plays.map_or(scale, |at| at.2);
        let request = RenderCompRequest {
            comp,
            frame: shown,
            scale,
            play_scale,
            mode: BridgePlaybackMode::EveryFrame,
            prefix,
            view,
            active: true,
        };
        return render_comp(request, state, stream);
    };
    if let (Some(opened), Some(at)) = (opened, at) {
        AT.set(Some((opened, at)));
    }
    let frame = match AT.get() {
        Some((held, at)) if Some(held) == opened => at,
        _ => shown,
    };
    #[cfg(feature = "media")]
    if !store.stage_holds_sound() {
        crate::audio::staged::staged(&document, _seq);
    }
    let watch = vec![state.epochs.lane(PREVIEW_LANE).token()];
    let settle = vec![state.epochs.lane(state.active_view()).token()];
    let epochs = state.epochs.clone();
    let turn = crate::lanes::Lanes::begin(&epochs.stops, PREVIEW_LANE, watch, settle);
    let out = publish_preview(state, stream, &comp, frame, scale, document);
    crate::lanes::Lanes::end(&epochs.stops, turn);
    if let (Some(s), Some(opened)) = (state.sharpen.as_mut(), opened) {
        s.staged_by(opened, store.revision());
    }
    out
}

pub(super) fn playing(store: &DocumentStore) -> (Arc<Document>, u64, u64, Arc<Document>) {
    let (committed, revision) = store.snapshot_and_revision();
    match store.staged(true) {
        Some((document, seq)) => {
            let heard = if store.stage_holds_sound() {
                committed
            } else {
                Arc::clone(&document)
            };
            (document, revision ^ seq.rotate_left(32), revision, heard)
        }
        None => (Arc::clone(&committed), revision, revision, committed),
    }
}
