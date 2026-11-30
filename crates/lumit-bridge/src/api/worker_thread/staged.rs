use std::sync::Arc;

use super::{
    publish_preview, render_comp, BridgePlaybackMode, RenderCompRequest, WorkerResponseStream,
    WorkerState, PREVIEW_LANE,
};
use crate::api::BridgeError;

pub(super) fn render(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    if state.playback.is_some() {
        return Ok(());
    }
    let Some((view, comp, frame, scale)) = state.last_shown.clone() else {
        return Ok(());
    };
    let store = {
        let project = state.project.state()?;
        let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
        Arc::clone(&project.store)
    };
    let Some((document, _seq)) = store.staged(crate::realtime::draft_flares, true) else {
        let prefix = state.prefix;
        let request = RenderCompRequest {
            comp,
            frame,
            scale,
            mode: BridgePlaybackMode::EveryFrame,
            prefix,
            view,
            active: true,
        };
        return render_comp(request, state, stream);
    };
    #[cfg(feature = "media")]
    crate::audio::staged::staged(&document, _seq);
    let watch = vec![state.epochs.lane(PREVIEW_LANE).token()];
    let settle = vec![state.epochs.lane(state.active_view()).token()];
    let epochs = state.epochs.clone();
    let turn = crate::lanes::Lanes::begin(&epochs.stops, PREVIEW_LANE, watch, settle);
    let out = publish_preview(state, stream, &comp, frame, scale, document);
    crate::lanes::Lanes::end(&epochs.stops, turn);
    out
}
