use super::{playback_quality, quality_for, BridgePlaybackMode, WorkerState};
use lumit_core::model::Document;
use lumit_render::headless::PrefetchWant;
use lumit_render::plan::Quality;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn ready_quality(
    state: &mut WorkerState,
    document: &Arc<Document>,
    frame: u64,
    preferred: Quality,
    tier: u32,
    bgra: bool,
) -> (Quality, u32) {
    let Some(playback) = &state.playback else {
        return (preferred, tier);
    };
    let (comp, revision, scale) = (playback.comp.id, playback.revision, playback.scale);
    let view = state.view_id.load(Ordering::Relaxed);
    let cached = |state: &mut WorkerState, quality: Quality| {
        let name = state.names.get_or_compute(
            revision,
            view,
            comp,
            frame,
            crate::names::tag(quality),
            || {
                state
                    .renderer
                    .frame_key_presynced(document, comp, frame, quality)
            },
        );
        name.is_some_and(|key| {
            state.renderer.has_frame_texture(key, bgra)
                || crate::framecache::held(key).is_some_and(|held| held.bgra == bgra)
        })
    };

    let full = quality_for(scale);
    if tier > 1 && cached(state, full) {
        return (full, tier);
    }
    if cached(state, preferred) {
        return (preferred, tier);
    }
    let missing = missing_media(state, document, comp, frame, preferred);
    if missing.is_empty() {
        return (preferred, tier);
    }
    state.prefetcher.request(missing);
    for coarser in (tier + 1)..=lumit_eval::schedule::COARSEST_TIER {
        let quality = playback_quality(scale, BridgePlaybackMode::Adaptive, coarser);
        if cached(state, quality) || missing_media(state, document, comp, frame, quality).is_empty()
        {
            return (quality, coarser);
        }
    }
    (preferred, tier)
}

fn missing_media(
    state: &mut WorkerState,
    document: &Arc<Document>,
    comp: Uuid,
    frame: u64,
    quality: Quality,
) -> Vec<PrefetchWant> {
    let mut wants = state
        .renderer
        .prefetch_wants(document, comp, frame, quality);
    wants.retain(|want| {
        !state
            .renderer
            .holds_decoded(want.item, want.frame, want.target_width)
    });
    wants
}
