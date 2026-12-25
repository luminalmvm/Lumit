use super::*;

pub(super) fn render_comp(
    req: RenderCompRequest,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    #[cfg(any(windows, target_os = "macos"))]
    state.resolve_scales.insert(req.comp.id, req.scale);
    let (document, revision, can_undo) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        let (snapshot, revision) = document.store.snapshot_and_revision();
        (snapshot, revision, document.store.undo_takes_back(revision))
    };

    // Whose picture this is, from here until a request says otherwise
    // (docs/impl/multi-viewer.md §2.1), and looking the way that view looks.
    state.set_view_id(req.view);
    look_at(state, req.view);
    // Only the active view moves what the user is looking at: the fill's
    // anchor, and the chip, which only it carries. Another pane's render must
    // not pull either over to itself.
    let prefix = if req.active {
        state.last_shown = Some((req.view, req.comp.clone(), req.frame, req.scale));
        state.fill_at = None;
        state.fill_exhausted = false;
        set_prefix(state, req.prefix);
        state.prefix
    } else {
        state.beside_shown.retain(|shown| shown.0 != req.view);
        let shown = (req.view, req.comp.clone(), req.frame, req.scale);
        state.beside_shown.push(shown);
        None
    };
    let playing = req.active
        && state.playback.as_ref().is_some_and(|p| {
            p.last_presented.is_none()
                && p.ring.is_empty()
                && p.comp.id == req.comp.id
                && p.view == req.view
                && p.next == req.frame
                && p.scale == req.scale
                && p.revision == revision
        });
    let view = state.camera_view();
    let document = viewed_through(prefix, view, document);
    let _memo = lumit_eval::key_memo::KeyMemo::enter();
    // A committed document: cacheable, and a held frame serves the scrub.
    // Not a 3D viewport's draft, which is never banked, so it never pushes
    // the Viewer's own frames out.
    let cacheable = !view.is_some_and(|v| v.draft);
    let before = over_budget::mark(state);
    let yields = state.renderer.frames_yielded();
    if state.sharpen.as_ref().is_some_and(|s| s.view() == req.view) {
        state.sharpen = None;
    }
    let size = sharpen::still_size(state, &req, &document, cacheable, revision);
    let divisor = size.divisor;
    if playing && (!size.edited || divisor == 1) {
        return Ok(());
    }
    let shown_doc = if divisor > 1 {
        sharpen::drafted(&document)
    } else {
        document.clone()
    };
    if !cacheable || size.edited || scrub::ready(state, stream, &req, &shown_doc, divisor) {
        watched(state, stream, req.frame, size.measure, |state, stream| {
            let scale = req.scale / divisor as f32;
            let _draft = (size.edited && divisor > 1)
                .then(|| lumit_render::plan::drag_preview(still_quality(scale).display_scale));
            publish_frame(
                state,
                req.comp.id,
                req.frame,
                scale,
                &shown_doc,
                stream,
                req.mode,
                cacheable && divisor == 1,
            );
        });
    }
    scrub::finished();
    if playing {
        return Ok(());
    }
    if req.active && divisor == 1 && !size.edited && !size.scrubbing {
        let quality = still_quality(req.scale);
        let last = document.comp(req.comp.id).map_or(0, |c| {
            c.frame_rate
                .frame_at(lumit_core::time::CompTime(c.duration.0))
                .max(1) as u64
                - 1
        });
        crate::name_ahead::name_ahead(
            &mut state.names,
            &state.renderer,
            &document,
            (revision, req.view, req.comp.id, crate::names::tag(quality)),
            quality,
            req.frame,
            last,
            1,
        );
    }
    let full = document.clone();
    sharpen::after_still(state, &req, size, (shown_doc, document), cacheable);
    if state.renderer.frames_yielded() != yields || over_budget::smaller(state, before).is_some() {
        sharpen::after_yield(state, &req, full, cacheable, before);
    }
    over_budget::tell(state, stream, before, revision, req.comp.id, can_undo);
    // A view drawn while another plays hands the renderer back to the run.
    if let Some(playing) = state.playback.as_ref().map(|p| p.view) {
        state.set_view_id(playing);
        look_at(state, playing);
    }
    Ok(())
}

/// Publish one provisional frame of `document`, a staged copy nobody
/// committed, which the stage hands over whole for every kind of drag.
///
/// A drag is not playback, so EveryFrame: the adaptive tier learns from a
/// dozen measured frames and a drag is over before it has finished, which is
/// why the drag has a resolution rule of its own. Every call that
/// reaches here is a live drag (a release commits and comes back through
/// the ordinary render path at the Viewer's own scale), so the reduction is
/// unconditional here rather than being flagged from Dart, and it covers
/// every drag the frontend has: effects, transform, masks, shapes, text,
/// paint, the graph's boxes, and the Viewer gizmos.
///
/// NOT cacheable either: these pixels are of provisional values the
/// document never committed, so they must neither be served back later nor
/// displace honest frames. It IS the case the bar exists for, though: a
/// dragged value on a heavy comp is exactly where the picture goes quiet.
/// The cut goes on **after** the drag's patches, so dragging the very effect
/// the chip names shows that effect's own picture moving, which is the
/// gesture the chip exists for.
#[frb(ignore)]
pub(super) fn publish_preview(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    comp: &CompositionReference,
    frame: u64,
    asked: f32,
    mut document: std::sync::Arc<lumit_core::model::Document>,
) -> Result<(), BridgeError> {
    // Live Update off: a drag draws nothing until the release commits. While
    // playing, playback draws the staged values itself (`staged::playing`).
    if !crate::realtime::live_update() || state.playback.is_some() {
        return Ok(());
    }
    let wireframe = crate::realtime::wireframe_drags();
    if wireframe {
        crate::realtime::wireframe_document(std::sync::Arc::make_mut(&mut document));
    }
    let full_res = crate::realtime::full_res_drags();
    let settled =
        (!wireframe && !full_res && sharpen::has_flare(&document)).then(|| document.clone());
    if settled.is_some() {
        crate::realtime::draft_flares(std::sync::Arc::make_mut(&mut document));
    }
    // A drag is in the active view, whichever pane rendered last.
    state.serve_active();
    let document = viewed_through(state.prefix, state.camera_view(), document);
    let settled = settled.map(|d| viewed_through(state.prefix, state.camera_view(), d));
    let _memo = lumit_eval::key_memo::KeyMemo::enter();
    let view = state.view_id();
    let limit = crate::realtime::drag_limit();
    let started = web_time::Instant::now();
    let divisor = if wireframe || full_res {
        1
    } else {
        let pixels = crate::preview_size::pixels(&document, comp.id, asked);
        crate::preview_size::drag_divisor(comp.id, view, asked, pixels, limit, started)
    };
    let divisor = if divisor > 1
        && settled.is_none()
        && state
            .renderer
            .recomposites(&document, comp.id, frame, still_quality(asked))
    {
        1
    } else {
        divisor
    };
    let scale = asked / divisor as f32;
    lumit_render::build::set_outlines_only(wireframe);
    let yields = state.renderer.frames_yielded();
    watched(state, stream, frame, false, |state, stream| {
        let _draft = (divisor > 1)
            .then(|| lumit_render::plan::drag_preview(still_quality(scale).display_scale));
        publish_frame(
            state,
            comp.id,
            frame,
            scale,
            &document,
            stream,
            BridgePlaybackMode::EveryFrame,
            false,
        );
    });
    lumit_render::build::set_outlines_only(false);
    // What the drag frame cost, so the next is drawn coarser while drags are
    // slow (the adaptive resolution limit). A wireframe frame is not a
    // measure of the picture, so it teaches nothing.
    if state.renderer.frames_yielded() != yields {
        crate::preview_size::yielded(comp.id, view, asked, divisor);
    } else if !wireframe {
        let cost = started.elapsed().as_secs_f64();
        crate::preview_size::observe_drag(comp.id, view, asked, divisor, cost, limit);
    }
    state.sharpen = None;
    if !wireframe && (divisor > 1 || settled.is_some()) {
        let full = settled.unwrap_or_else(|| document.clone());
        sharpen::after_coarse(state, comp, frame, asked, divisor, document, full, true);
    }
    Ok(())
}

/// Answer one dropper read: find the pixels, cut the window, publish it.
///
/// **A window, not a pixel.** The reply carries a whole square of the picture —
/// [`MAX_WINDOW`] a side — so the frontend can follow the pointer through it
/// without asking again. One read then serves a whole sweep of the pointer and
/// every change of sample size, instead of a request, a render lookup and a
/// stream message per mouse move. It stays a *reading* rather than a picture:
/// 129×129 is 66 KiB, a fraction of a millisecond in the codec, against 8 MiB
/// for a 1080p frame (the reason the read-back transport went).
///
/// The picture comes from the same places a trace's does, in the same order:
/// the frame **held on the card**, which on a zero-copy build is where the one
/// the Viewer is showing lives and the only place it lives; else the frame
/// banked in RAM — read **in place**, never cloned, since cutting a window out
/// of eight megabytes by copying all eight is the cost this is here to avoid —
/// else a render of it, banked so the next read of the same frame is free. The
/// dropper reads what is on screen, so taking it from the frame that IS on
/// screen is both the cheap answer and the true one. A **layer** read is the
/// one that can reuse neither: it
/// needs that layer alone, which is not what the composite shows, so it renders
/// the composition with the layer soloed and keeps the result in
/// `layer_sample`.
#[frb(ignore)]
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sample_pixels(
    req: SamplePixelsRequest,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) -> Result<(), BridgeError> {
    let (document, revision) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        document.store.snapshot_and_revision()
    };

    let layer_alone = req.layer.is_some();

    // The point arrives as a FRACTION of the picture, not as a pixel of
    // anything, and that is deliberate: the picture actually read may be a
    // reduced-resolution preview, so its pixel grid is not the composition's
    // and neither side can name a pixel in the other's. The reply says which
    // raster it cut from, and every pixel the caller then names is in that one.
    let (u, v) = (req.u.clamp(0.0, 1.0), req.v.clamp(0.0, 1.0));

    let cut = match &req.layer {
        Some(layer) => sample_layer_alone(&document, revision, layer.layer_id, &req, state)
            .and_then(|(w, h, rgba)| cut_patch(&rgba, w, h, u, v, req.window).map(|p| (p, w, h))),
        None => {
            // The picture this view shows, through its own 3D view, never
            // its matte view: a pick reads the picture itself.
            let view = state.camera_views.get(&req.view);
            let view = view.map(|v| ViewLatch { matte: None, ..*v });
            let document = viewed_through(None, view, document);
            // **The frame the Viewer is showing, wherever it is being kept.**
            // The dropper reads what is on screen, so the ladder is the same
            // one `trace_scope` walks, and in the same order — and naming the
            // frame here is what makes the rest of it honest. A banked frame
            // judged against a `None` name was thrown away as stale, and the
            // picture composited a second time for every window read.
            let quality = quality_for(req.scale);
            let name = state
                .renderer
                .frame_key(&document, req.comp.id, req.frame, quality);

            // The card first: on a zero-copy build the frame the Viewer shows
            // lives in VRAM and is banked in RAM nowhere at all, so the bank
            // below could never answer and every read of a few pixels cost a
            // whole composite. The window is cut out of the read-back before
            // any of it is put right, so this copies 129 pixels a side and not
            // the frame.
            let bgra = zero_copy_wants_bgra();
            let on_card = name.and_then(|key| {
                dropper::cut_from_card(&state.renderer, key, bgra, (u, v), req.window)
            });

            // Then the RAM bank, in place under the cache lock: a bounded copy
            // of the window's own pixels, not of the frame around them. A frame
            // that came down off the card is BGRA on two of the three
            // platforms, thus the window — and only the window — is put right
            // after the cut. Stale entries are passed over here for the same
            // reason as in `trace_scope`: a dropper reading the picture
            // frame 12 used to show is a wrong number, not a stale one.
            let still_current = |key: u128, quality: lumit_render::plan::Quality| {
                state
                    .renderer
                    .frame_key_presynced(&document, req.comp.id, req.frame, quality)
                    == Some(key)
            };
            let held = on_card.or_else(|| {
                crate::framecache::with_best_frame(
                    req.comp.id,
                    req.frame,
                    still_current,
                    |bytes, w, h, bgra| {
                        cut_patch(bytes, w, h, u, v, req.window).map(|mut p| {
                            if bgra {
                                for px in p.rgba.chunks_exact_mut(4) {
                                    px.swap(0, 2);
                                }
                            }
                            (p, w, h)
                        })
                    },
                )
                .flatten()
            });
            match held {
                Some(cut) => Some(cut),
                // Nothing held for this frame anywhere: render it once (banked
                // under the frame's content name, so a re-read of the same
                // frame is free) and cut from that.
                None => {
                    // A frame that cannot be named yet (its footage is still
                    // being probed, or a flare bake is being made) is rendered
                    // and not banked: an entry under a name the renderer did
                    // not keep is worse than no entry. A flare can also fall
                    // back to the previous lens *during* the render, which
                    // only the render can report — hence the count read
                    // either side of it.
                    let provenance = lumit_render::headless::FrameProvenance {
                        comp: req.comp.id,
                        frame: req.frame,
                        scale_q: lumit_render::headless::preview_scale_q(quality),
                        quality,
                    };
                    let made = match name.and_then(crate::framecache::get) {
                        Some(hit) => Some(hit),
                        None => {
                            let subs_before = state.renderer.flare_substitutions();
                            let made = state
                                .renderer
                                .render_preview(
                                    &document,
                                    req.comp.id,
                                    req.frame,
                                    quality,
                                    req.scale,
                                )
                                .ok()
                                .map(|(rgba, width, height)| (width, height, rgba));
                            if let (Some(key), Some((w, h, px))) = (name, made.as_ref()) {
                                if state.renderer.flare_substitutions() == subs_before {
                                    crate::framecache::put_rendered(key, provenance, *w, *h, px);
                                }
                            }
                            made
                        }
                    };
                    made.and_then(|(w, h, rgba)| {
                        cut_patch(&rgba, w, h, u, v, req.window).map(|p| (p, w, h))
                    })
                }
            }
        }
    };

    // Nothing to read: no reply is itself the answer — the magnifier keeps the
    // window it had until a new one arrives, rather than blanking.
    let Some((patch, width, height)) = cut else {
        return Ok(());
    };

    _ = stream.add(WorkerResponse::Sampled(
        crate::api::state::BridgeSampledPixels {
            window: patch.window,
            rgba: patch.rgba,
            width,
            height,
            x: patch.x,
            y: patch.y,
            frame: req.frame,
            view: req.view,
            layer_alone,
        },
    ));
    Ok(())
}

/// Render one frame and publish it to Dart — always as a GPU handle.
///
/// Two implementations, selected at compile time, because the zero-copy entry
/// points only *exist* under their own platform and feature:
///
/// 1. Linux + `shared-texture-linux` → a DMA-BUF handle.
/// 2. Windows + `shared-texture` → a shared texture handle, and
///    macOS + `shared-texture-macos` → an `IOSurfaceID`. One body: both
///    report one opaque integer naming a surface, plus its size.
///
/// The engine draws straight into a texture the runner displays and no pixels
/// cross the boundary at all; the read-back transport that copied every pixel
/// off the card and serialised it a byte at a time (~6 ms per 1.4 MB) is
/// deleted. A failed render, or a build with no zero-copy path at all, drops the
/// frame and says so; it never takes the worker down.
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
        all(windows, feature = "shared-texture"),
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    ))]
    {
        // Everything that reaches here is a scrub, an edit's render or a drag
        // — never playback or the idle fill, which call `prepare_frame`
        // directly. Of those, only a committed document's render may add to
        // the per-effect cache; a drag's provisional pictures read
        // from it and leave it alone. Off again afterwards, so the flag can
        // never leak into a playback run.
        state.renderer.keep_effect_outputs(cacheable);
        let starved = state.renderer.frames_starved();
        publish_zero_copy(state, comp, frame, scale, document, stream, mode, cacheable);
        let starved = state.renderer.frames_starved() != starved;
        super::idle::drawn(state, starved && cacheable);
        state.renderer.keep_effect_outputs(false);
    }

    #[cfg(not(any(
        all(windows, feature = "shared-texture"),
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    )))]
    {
        let _ = (state, comp, frame, scale, document, stream, mode, cacheable);
        note!("No zero-copy transport in this build; dropping the frame");
    }
}

/// What a view that has just changed comps shows while its frame is made:
/// that comp's last picture there, or a blank one, rather than the comp it
/// left. None when the view is not changing comps or the frame is held.
#[cfg(any(
    all(windows, feature = "shared-texture"),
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
    // A frame the card holds is on screen straight away anyway.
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
        return Some(last.clone());
    }
    let size = document.comp(comp)?;
    let s = scale.clamp(0.05, 1.0);
    state.renderer.blank_frame(
        ((size.width as f32 * s) as u32).max(1),
        ((size.height as f32 * s) as u32).max(1),
        bgra,
    )
}

/// Note what this view now shows of `comp`, for [`stand_in`].
#[cfg(any(
    all(windows, feature = "shared-texture"),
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
    state.stand_ins.retain(|(v, c, _)| (*v, *c) != (view, comp));
    state.stand_ins.push((view, comp, prepared.clone()));
    if state.stand_ins.len() > 8 {
        state.stand_ins.remove(0);
    }
    state.presented = Some((view, comp, frame, prepared.clone()));
}

#[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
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
    // **A still frame is rendered at the scale it was asked for.** The
    // adaptive tier is playback's own instrument — it buys a cheaper
    // composite so a run keeps time — and playback applies it itself, where
    // it is read beside the cost it is about to explain (`play_one_frame`).
    // Nothing that reaches here is playback: it is a scrub, a drag preview,
    // or the republish after a lens bake. Applying the tier to those was a
    // leftover from before playback moved into the worker, and it cost real
    // time: the tier survives a run, so after any heavy pass every later
    // scrub asked for `scale × tier` while the idle fill went on
    // banking at `scale` — different content names, so a frame the fill had
    // already made was invisible to the scrub that wanted it, and the picture
    // was composited from scratch with the cache bar showing green over it.
    let _ = mode;
    if let Some(shown) = stand_in(state, comp, frame, scale, document, false) {
        send_dmabuf(state, frame, &shown, stream);
    }
    // Through the ladder, not straight to a composite: a frame already held on
    // the card, in memory, or parked on disk costs a copy or an upload rather
    // than a render (see `prepare_frame`).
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
            // Dropped, not fatal: the next request renders afresh.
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

/// Show a prepared frame through the DMA-BUF; false when it could not be.
#[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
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
        // A still frame is made at Full, whatever playback last settled on,
        // so it must not report a tier it was not rendered at.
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
    all(windows, feature = "shared-texture"),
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
    // **A still frame is rendered at the scale it was asked for.** The
    // adaptive tier is playback's own instrument — it buys a cheaper
    // composite so a run keeps time — and playback applies it itself, where
    // it is read beside the cost it is about to explain (`play_one_frame`).
    // Nothing that reaches here is playback: it is a scrub, a drag preview,
    // or the republish after a lens bake. Applying the tier to those was a
    // leftover from before playback moved into the worker, and it cost real
    // time: the tier survives a run, so after any heavy pass every later
    // scrub asked for `scale × tier` while the idle fill went on
    // banking at `scale` — different content names, so a frame the fill had
    // already made was invisible to the scrub that wanted it, and the picture
    // was composited from scratch with the cache bar showing green over it.
    let _ = mode;
    if let Some(shown) = stand_in(state, comp, frame, scale, document, zero_copy_wants_bgra()) {
        send_shared(state, frame, &shown, stream);
    }
    // Through the ladder, not straight to a composite — see `prepare_frame`.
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
            // Dropped, not fatal: the next request renders afresh.
            if err != lumit_render::cancel::CANCELLED {
                note!("Shared-texture render failed, dropping frame: {err}");
            }
            return;
        }
    };
    if send_shared(state, frame, &prepared, stream) {
        remember_shown(state, comp, frame, &prepared);
    }
}

/// Show a prepared frame through the shared texture; false when it could not
/// be.
#[cfg(any(
    all(windows, feature = "shared-texture"),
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

    _ = stream.add(WorkerResponse::RenderedSharedTexture(
        BridgeSharedFrameInfo {
            handle: shared.handle,
            frame,
            width: shared.width,
            height: shared.height,
            // A still frame is made at Full, whatever playback last
            // settled on, so it must not report a tier it was not rendered
            // at.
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
