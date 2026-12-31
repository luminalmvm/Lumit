//! The Scopes panel's traces: what one request is called in the queue, and,
//! on the desktop, the trace itself. Runs on the render worker's thread.

use flutter_rust_bridge::frb;

use super::RenderScopeRequest;
#[cfg(not(target_arch = "wasm32"))]
use super::{
    quality_for, viewed_kept, zero_copy_wants_bgra, WorkerResponse, WorkerResponseStream,
    WorkerState,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::api::BridgeError;

impl RenderScopeRequest {
    /// Who is asking, as a number: the same composition, view, traces and
    /// colours are the same asker, whatever frame it wants. In the queue a
    /// newer request only replaces an older one with the same lane, so two
    /// Scopes panels, or a panel and the Levels row, never starve each other.
    #[frb(ignore)]
    pub(super) fn lane(&self) -> u64 {
        // FNV-1a, so the number is the same on every run.
        let bytes = self
            .comp
            .id
            .as_bytes()
            .iter()
            .copied()
            .chain(self.view.to_le_bytes())
            .chain(self.kinds.iter().flat_map(|k| k.to_le_bytes()))
            .chain(self.colours.iter().flatten().copied());
        bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
    }
}

/// Trace `frame` and publish the result.
///
/// Traced on the card from the texture the Viewer holds where there is one,
/// so only the traces come back. A failure
/// publishes nothing rather than taking the worker down — a scope that cannot
/// draw is a blank panel, not a lost picture.
#[frb(ignore)]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn trace_scope(
    req: RenderScopeRequest,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    let (document, revision) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        document.store.snapshot_and_revision()
    };
    // The picture that view shows: through its own 3D view, and the chip.
    // The kept copy, which playback has usually made already.
    let document = viewed_kept(
        &mut state.viewed,
        state.prefix.clone(),
        state.camera_views.get(&req.view).copied(),
        revision,
        document,
    );

    // Reuse the picture the Viewer already has, at whatever resolution it was
    // made at. Scopes read the *values* in a frame, so any size answers the
    // question — and compositing the composition a second time to ask it was
    // doubling the cost of every played frame with the panel open.
    // Only a frame that is still what this position *shows* will do:
    // an edit renames every frame it touches, and the entry the edit orphaned
    // keeps claiming the position it was made for. Asked at the quality each
    // candidate was made at, so a Half-resolution frame is judged by the Half
    // name and not by the Full one.
    // The card first: on a zero-copy build the frame the Viewer shows lives
    // there and nowhere else, so a frame the bar showed green was composited
    // a second time for every trace of it. Tracing it there is no copy at all.
    let quality = quality_for(req.scale);
    let bgra = zero_copy_wants_bgra();
    let shown = state
        .presented
        .as_ref()
        .filter(|_| state.playback.is_none())
        .filter(|(view, comp, frame, _)| {
            (*view, *comp, *frame) == (req.view, req.comp.id, req.frame)
        })
        .map(|(.., prepared)| {
            state
                .renderer
                .trace_prepared(prepared, &req.kinds, req.colours)
        });
    let on_card = match shown {
        Some(shown) => Some(shown),
        None => state
            .renderer
            .frame_key(&document, req.comp.id, req.frame, quality)
            .and_then(|key| {
                state
                    .renderer
                    .trace_frame_texture(key, bgra, &req.kinds, req.colours)
            }),
    };
    let traced = match on_card {
        Some(traced) => traced,
        None => match held_or_made(&req, state, &document, quality) {
            Some((width, height, rgba)) => {
                state
                    .renderer
                    .render_scope(&rgba, width, height, &req.kinds, req.colours)
            }
            None => {
                note!("Scope render failed, dropping the trace");
                return Ok(());
            }
        },
    };
    publish(&req.kinds, traced, stream);
    Ok(())
}

/// Trace the picture just shown without waiting for the card: the traces are
/// published as they come back.
#[frb(ignore)]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn trace_shown(
    req: RenderScopeRequest,
    renderer: &lumit_render::headless::HeadlessRenderer,
    shown: &lumit_render::headless::PreparedFrame,
    stream: &WorkerResponseStream,
) {
    let (kinds, mut stream) = (req.kinds.clone(), stream.clone());
    renderer.start_prepared_trace(shown, &req.kinds, req.colours, move |traced| {
        publish(&kinds, traced, &mut stream);
    });
}

#[frb(ignore)]
#[cfg(not(target_arch = "wasm32"))]
fn publish(kinds: &[u32], traced: Result<Vec<Vec<u8>>, String>, stream: &mut WorkerResponseStream) {
    match traced {
        Ok(traces) => {
            for (&kind, rgba) in kinds.iter().zip(traces) {
                _ = stream.add(WorkerResponse::Scope(crate::api::state::BridgeScopeTrace {
                    kind,
                    rgba,
                }));
            }
        }
        Err(err) => note!("Scope trace failed: {err}"),
    }
}

#[frb(ignore)]
#[cfg(not(target_arch = "wasm32"))]
fn held_or_made(
    req: &RenderScopeRequest,
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    quality: lumit_render::plan::Quality,
) -> Option<(u32, u32, Vec<u8>)> {
    let still_current = |key: u128, quality: lumit_render::plan::Quality| {
        state
            .renderer
            .frame_key_presynced(document, req.comp.id, req.frame, quality)
            == Some(key)
    };
    match crate::framecache::best_frame(req.comp.id, req.frame, still_current) {
        Some(held) => Some(held),
        None => {
            // Nothing held for this frame — the zero-copy Viewer keeps no bytes,
            // so on that path the trace still has to make its own. Cached under
            // the frame's content name, so a second trace of the same frame is
            // free; an unnameable frame (footage still being probed) is traced
            // without banking anything.
            let key = state
                .renderer
                .frame_key(document, req.comp.id, req.frame, quality);
            let provenance = lumit_render::headless::FrameProvenance {
                comp: req.comp.id,
                frame: req.frame,
                scale_q: lumit_render::headless::preview_scale_q(quality),
                quality,
            };
            match key.and_then(crate::framecache::get) {
                Some(hit) => Some(hit),
                None => {
                    // A flare that fell back to the previous lens during the
                    // render made a picture the name taken before it
                    // no longer describes. Banked only when no flare stood
                    // anything in.
                    let subs_before = state.renderer.flare_substitutions();
                    let made = state
                        .renderer
                        .render_preview(
                            document,
                            req.comp.id,
                            req.frame,
                            quality_for(req.scale),
                            req.scale,
                        )
                        .ok()
                        .map(|(rgba, width, height)| (width, height, rgba));
                    if let (Some(key), Some((w, h, px))) = (key, made.as_ref()) {
                        if state.renderer.flare_substitutions() == subs_before {
                            crate::framecache::put_rendered(key, provenance, *w, *h, px);
                        }
                    }
                    made
                }
            }
        }
    }
}
