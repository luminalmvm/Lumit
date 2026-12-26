use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn publish_frame(
    state: &mut WorkerState,
    comp: Uuid,
    frame: u64,
    scale: f32,
    document: &std::sync::Arc<lumit_core::model::Document>,
    stream: &mut WorkerResponseStream,
    mode: BridgePlaybackMode,
    cacheable: bool,
) {
    #[cfg(windows)]
    let _first_frame = lumit_gpu::device::first_viewer_frame();
    #[cfg(any(
        all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    ))]
    {
        if state.playback.is_none() {
            state.disk.cancel_reads();
            state.disk_wanted.clear();
        }
        state.renderer.keep_effect_outputs(cacheable);
        let starved = state.renderer.frames_starved();
        publish_zero_copy(state, comp, frame, scale, document, stream, mode, cacheable);
        let retry = state.playback.is_none() && state.renderer.frames_starved() != starved;
        super::idle::drawn(state, retry);
        state.renderer.keep_effect_outputs(false);
    }

    #[cfg(not(any(
        all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    )))]
    {
        let _ = (state, comp, frame, scale, document, stream, mode, cacheable);
        note!("No zero-copy transport in this build; dropping the frame");
    }
}

#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
fn stand_in(
    state: &mut WorkerState,
    comp: Uuid,
    frame: u64,
    scale: f32,
    document: &std::sync::Arc<lumit_core::model::Document>,
    bgra: bool,
) -> Option<lumit_render::headless::PreparedFrame> {
    if !crate::framecache::preview_enabled() {
        return None;
    }
    let view = state.view_id();
    let showing = state
        .stand_ins
        .iter()
        .rev()
        .find(|(v, ..)| *v == view)
        .map(|(_, c, _)| *c);
    if showing.is_none_or(|c| c == comp) {
        return None;
    }

    if state
        .renderer
        .frame_key(document, comp, frame, still_quality(scale))
        .is_some_and(|key| state.renderer.has_frame_texture(key, bgra))
    {
        return None;
    }
    if let Some((.., last)) = state
        .stand_ins
        .iter()
        .rev()
        .find(|(v, c, _)| *v == view && *c == comp)
    {
        frame_trace::mark("stand_in", 0, 0, 0);
        return Some(last.clone());
    }
    let size = document.comp(comp)?;
    let s = scale.clamp(0.05, 1.0);
    frame_trace::mark("blank", 0, 0, 0);
    state.renderer.blank_frame(
        ((size.width as f32 * s) as u32).max(1),
        ((size.height as f32 * s) as u32).max(1),
        bgra,
    )
}

#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
fn remember_shown(
    state: &mut WorkerState,
    comp: Uuid,
    frame: u64,
    prepared: &lumit_render::headless::PreparedFrame,
) {
    state.refusals.shown += 1;
    let view = state.view_id();
    if crate::framecache::preview_enabled() {
        state.stand_ins.retain(|(v, c, _)| (*v, *c) != (view, comp));
        state.stand_ins.push((view, comp, prepared.clone()));
        if state.stand_ins.len() > 8 {
            state.stand_ins.remove(0);
        }
    }
    state.presented = Some((view, comp, frame, prepared.clone()));
}

#[cfg(all(
    target_os = "linux",
    feature = "shared-texture-linux",
    not(feature = "desktop-vulkan")
))]
#[allow(clippy::too_many_arguments)]
fn publish_zero_copy(
    state: &mut WorkerState,
    comp: Uuid,
    frame: u64,
    scale: f32,
    document: &std::sync::Arc<lumit_core::model::Document>,
    stream: &mut WorkerResponseStream,
    mode: BridgePlaybackMode,
    cacheable: bool,
) {
    let _ = mode;
    if let Some(shown) = stand_in(state, comp, frame, scale, document, false) {
        send_dmabuf(state, frame, &shown, stream);
    }

    let prepared = match prepare_frame(
        state,
        document,
        comp,
        frame,
        still_quality(scale),
        false,
        cacheable,
    ) {
        Ok(prepared) => prepared,
        Err(err) => {
            if err != lumit_render::cancel::CANCELLED {
                note!("Shared DMA-BUF render failed, dropping frame: {err}");
            }
            return;
        }
    };
    if send_dmabuf(state, frame, &prepared, stream) {
        remember_shown(state, comp, frame, &prepared);
    }
}

#[cfg(all(
    target_os = "linux",
    feature = "shared-texture-linux",
    not(feature = "desktop-vulkan")
))]
pub(super) fn send_dmabuf(
    state: &mut WorkerState,
    frame: u64,
    prepared: &lumit_render::headless::PreparedFrame,
    stream: &mut WorkerResponseStream,
) -> bool {
    let shared = match state
        .renderer
        .present_prepared_dmabuf(prepared, state.view_id())
    {
        Ok(shared) => shared,
        Err(err) => {
            crate::faults::record_dmabuf_failure(&err);
            return false;
        }
    };

    _ = stream.add(WorkerResponse::RenderedDMABuf(BridgeSharedFrameInfoLinux {
        fd: shared.fd,
        frame,
        width: shared.width,
        height: shared.height,
        stride: shared.stride,
        offset: shared.offset,
        drm_fourcc: shared.drm_fourcc,
        modifier: shared.modifier,
        render_node: shared
            .render_node
            .map(|(major, minor)| BridgeDrmNode { major, minor }),
        primary_node: shared
            .primary_node
            .map(|(major, minor)| BridgeDrmNode { major, minor }),

        tier: lumit_eval::schedule::FINEST_TIER,
        view: state.view_id(),
        reach: prepared.reach().map(|r| r.rect.map(f64::from)),
        reach_at_limit: prepared.reach().is_some_and(|r| r.at_limit),
        cut: prepared.cut(),
        stand_in: lumit_render::nearest::active(),
        preparing: state.renderer.effects_preparing(),
    }));
    true
}

#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
#[allow(clippy::too_many_arguments)]
fn publish_zero_copy(
    state: &mut WorkerState,
    comp: Uuid,
    frame: u64,
    scale: f32,
    document: &std::sync::Arc<lumit_core::model::Document>,
    stream: &mut WorkerResponseStream,
    mode: BridgePlaybackMode,
    cacheable: bool,
) {
    let _ = mode;
    let _trace = frame_trace::begin(comp, state.view_id(), frame, None);
    if let Some(shown) = stand_in(state, comp, frame, scale, document, zero_copy_wants_bgra()) {
        send_shared(state, frame, &shown, stream);
    }

    let prepared = match prepare_frame(
        state,
        document,
        comp,
        frame,
        still_quality(scale),
        zero_copy_wants_bgra(),
        cacheable,
    ) {
        Ok(prepared) => prepared,
        Err(err) => {
            if err != lumit_render::cancel::CANCELLED {
                note!("Shared-texture render failed, dropping frame: {err}");
            }
            return;
        }
    };
    frame_trace::mark("requested_picture", 0, 0, 0);
    if send_shared(state, frame, &prepared, stream) {
        remember_shown(state, comp, frame, &prepared);
    }
}

#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
pub(super) fn send_shared(
    state: &mut WorkerState,
    frame: u64,
    prepared: &lumit_render::headless::PreparedFrame,
    stream: &mut WorkerResponseStream,
) -> bool {
    let shared = match state.renderer.present_prepared(prepared, state.view_id()) {
        Ok(shared) => shared,
        Err(err) => {
            note!("Shared-texture present failed, dropping frame: {err}");
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                crate::faults::record(&format!("the Viewer texture could not be made: {err}"));
            });
            return false;
        }
    };

    frame_trace::mark(
        "shown_size",
        frame,
        u64::from(shared.width),
        u64::from(shared.height),
    );
    _ = stream.add(WorkerResponse::RenderedSharedTexture(
        BridgeSharedFrameInfo {
            handle: shared.handle,
            frame,
            width: shared.width,
            height: shared.height,

            tier: lumit_eval::schedule::FINEST_TIER,
            view: state.view_id(),
            reach: prepared.reach().map(|r| r.rect.map(f64::from)),
            reach_at_limit: prepared.reach().is_some_and(|r| r.at_limit),
            cut: prepared.cut(),
            stand_in: lumit_render::nearest::active(),
            preparing: state.renderer.effects_preparing(),
        },
    ));
    true
}

pub(super) fn prepare_frame(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
    bgra: bool,
    cacheable: bool,
) -> Result<lumit_render::headless::PreparedFrame, String> {
    let name = (cacheable && crate::framecache::preview_enabled())
        .then(|| state.renderer.frame_key(document, comp, frame, quality))
        .flatten();
    prepare_named(state, document, comp, frame, quality, bgra, name)
}

pub(super) fn prepare_named(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
    bgra: bool,
    name: Option<u128>,
) -> Result<lumit_render::headless::PreparedFrame, String> {
    let measuring = state.renderer.measuring();
    if let Some(key) = name.filter(|key| !state.renderer.has_frame_texture(*key, bgra)) {
        let provenance = lumit_render::headless::FrameProvenance {
            comp,
            frame,
            scale_q: lumit_render::headless::preview_scale_q(quality),
            quality,
        };
        if let Some(held) = crate::framecache::held(key).filter(|h| h.bgra == bgra) {
            if let Some(prepared) =
                state
                    .renderer
                    .upload_frame_texture(lumit_render::headless::Promotion {
                        key,
                        bgra,
                        width: held.width,
                        height: held.height,
                        bytes: &held.bytes,
                        cost_ms: held.cost_ms,
                        provenance,
                        kept_below: true,
                    })
            {
                mark_banked(
                    state.published_bar,
                    &mut state.bar_strip,
                    &mut state.bar_dirty,
                    comp,
                    frame,
                    provenance.scale_q,
                );
                if measuring {
                    state.pending_measure = Some((comp, frame, quality));
                }
                return Ok(prepared);
            }
        }
    }
    let hits_before = state.renderer.frame_texture_hits();
    let started = web_time::Instant::now();
    let prepared = state
        .renderer
        .render_prepared_named(document, comp, frame, quality, bgra, name);
    if state.renderer.frame_texture_hits() == hits_before {
        let cost = started.elapsed().as_secs_f64();
        match &prepared {
            Ok(_) => crate::preview_size::observe_still(
                comp,
                state.view_id(),
                quality.display_scale,
                cost,
            ),
            Err(_) => {
                crate::preview_size::observe_cut(comp, state.view_id(), quality.display_scale, cost)
            }
        }
    }

    if state.renderer.frame_texture_hits() > hits_before {
        frame_trace::mark("cache_gpu", 0, 0, 0);
    }
    if measuring && state.renderer.frame_texture_hits() > hits_before {
        state.pending_measure = Some((comp, frame, quality));
    }

    if prepared.is_ok()
        && name.is_some_and(|key| {
            state.renderer.has_frame_texture(key, bgra) || crate::framecache::contains(key)
        })
    {
        mark_banked(
            state.published_bar,
            &mut state.bar_strip,
            &mut state.bar_dirty,
            comp,
            frame,
            lumit_render::headless::preview_scale_q(quality),
        );
    }
    prepared
}

pub(super) fn current(
    project: &crate::api::project::ProjectReference,
) -> Option<(std::sync::Arc<lumit_core::model::Document>, u64)> {
    let state = project.state().ok()?;
    let held = state.read().ok()?;
    Some(held.store.snapshot_and_revision())
}
