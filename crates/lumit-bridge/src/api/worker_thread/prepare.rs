use super::*;

/// Name one frame through the worker's memo: computed at most once per
/// document revision however many consumers ask, served as a lookup after
/// that. A file the frame shows is probed the first time a name asks about
/// it, so the first name across an edit point costs that file's probe.
#[frb(ignore)]
pub(super) fn frame_name(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    revision: u64,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
) -> Option<u128> {
    // The name folds in the look the renderer is set to
    // (`named_under_view`), and each view looks its own way, so the memo is
    // keyed by view as well (docs/impl/multi-viewer.md §2.3).
    let view = state.view_id();
    named(
        &mut state.names,
        &state.renderer,
        (document, revision),
        (view, comp, frame),
        quality,
    )
}

#[frb(ignore)]
pub(super) fn named(
    names: &mut crate::names::NameCache,
    renderer: &HeadlessRenderer,
    (document, revision): (&std::sync::Arc<lumit_core::model::Document>, u64),
    (view, comp, frame): (u32, Uuid, u64),
    quality: lumit_render::plan::Quality,
) -> Option<u128> {
    if !crate::framecache::caching::on() {
        return None;
    }
    names.get_or_compute(
        revision,
        view,
        comp,
        frame,
        crate::names::tag(quality),
        || renderer.frame_key_presynced(document, comp, frame, quality),
    )
}

/// Make the renderer look the way `view` looks, if it does not already.
///
/// **The renderer holds exactly one look and there are several views**
/// (docs/impl/multi-viewer.md §2.3), so the view about to render sets its own
/// look first. Skipped when the renderer is already looking that way, which is
/// every frame of an ordinary one-view session and every frame of a two-up
/// whose views agree.
///
/// The frame's *name* already folds the look in
/// (`HeadlessRenderer::named_under_view`), so two views looking at one comp
/// differently bank separate frames and neither can be served the other's.
#[frb(ignore)]
pub(super) fn look_at(state: &mut WorkerState, view: u32) {
    let mut want = state.looks.get(&view).cloned().unwrap_or_default();
    want.ground = state.grounds.get(&view).copied();
    want.display = state
        .camera_views
        .get(&view)
        .map_or_else(Default::default, |v| v.display);
    if state.applied_look.0 == view && state.applied_look.1 == want {
        return;
    }
    apply_viewer_look(&mut state.renderer, &want);
    state.applied_look = (view, want);
}

/// Put a look on a renderer. The only place these four setters are called.
#[frb(ignore)]
pub(super) fn apply_viewer_look(renderer: &mut HeadlessRenderer, look: &ViewerLook) {
    renderer.set_display_view(lumit_gpu::DisplayParams::from_stops(
        look.stops,
        look.tone_map,
    ));
    renderer.set_transparent_background(look.transparent_background);
    renderer.set_region(look.region);
    renderer.set_colour_view(look.colour_view.clone());
    renderer.set_ground(look.ground);
    lumit_render::model::show_models(look.display);
}

/// Whether this build's zero-copy transport wants BGRA (Windows and macOS) or
/// RGBA (Linux, and any build without one). The channel order is part of a
/// cached texture's identity, so every consumer has to ask the same question.
#[frb(ignore)]
pub(super) fn zero_copy_wants_bgra() -> bool {
    cfg!(any(
        all(windows, feature = "shared-texture"),
        all(target_os = "macos", feature = "shared-texture-macos")
    ))
}

/// Put a frame playback will want soon onto the graphics card **before** it is
/// due — the "ahead of the playhead" half of docs/06 §5.1.
///
/// # Why each rung needs its own lead time
///
/// The ring renders ahead of the clock, thus a frame is composited before it is
/// shown. What was *not* ahead of anything was the trip up the ladder. Both
/// lower rungs were climbed at the moment the frame was wanted, inside the
/// render turn:
///
/// * **From memory** the climb is an upload, and an upload is quick — but it
///   happened on the worker thread in the middle of the turn that had to
///   produce the frame, so it was paid out of that frame's budget rather than
///   out of the slack the ring exists to bank.
/// * **From disk** the climb is a message to another thread, and the bytes come
///   back one or two turns of the loop later. Asked for at the moment the frame
///   was due, they always arrived too late for it, and playback composited the
///   frame from the beginning instead — so a span sitting in a file was worth
///   nothing to the pass that went over it.
///
/// This does both in advance, over the same look-ahead window whose source
/// decodes are already posted. By the time the ring reaches the frame it is a
/// hit on the card and no composite happens at all.
///
/// Nothing here waits. A copy that has not arrived is simply not there yet,
/// and the ordinary path composites as it always did. The caller names the
/// frame (through the memo, [`frame_name`]) — a frame that cannot be named yet
/// is not held anywhere under any name, so there is nothing to line up.
///
/// Returns whether it did work the caller should count: an upload happened.
/// Asking the disk for a copy is a message to another thread and costs this one
/// nothing, thus it does not count.
#[frb(ignore)]
pub(super) fn line_up_frame(
    renderer: &mut lumit_render::headless::HeadlessRenderer,
    disk: &lumit_render::diskio::DiskIo,
    disk_wanted: &mut std::collections::HashMap<u128, DiskWant>,
    key: u128,
    provenance: lumit_render::headless::FrameProvenance,
) -> bool {
    let bgra = zero_copy_wants_bgra();
    if renderer.has_frame_texture(key, bgra) {
        // Already where it needs to be.
        return false;
    }
    // Memory first: it is one upload away, which is cheaper than a file and far
    // cheaper than a composite. Doing it now means the render turn finds a hit.
    if let Some(held) = crate::framecache::held(key) {
        // Only the order it came down in can go back up: the other order would
        // show with red and blue swapped.
        if held.bgra == bgra {
            // Early, so it can wait: the render turn promotes it if this
            // does not.
            if card_backed_up(renderer) {
                return false;
            }
            return renderer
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
                .is_some();
        }
    }
    if !wants_disk_lead(
        false,
        crate::framecache::contains(key),
        disk.contains(key),
        disk_wanted.contains_key(&key),
    ) {
        return false;
    }
    disk_wanted.insert(
        key,
        DiskWant {
            provenance,
            asked: web_time::Instant::now(),
        },
    );
    _ = disk
        .tx
        .send(lumit_render::diskio::Cmd::Load { hash: key, bgra });
    false
}

/// Whether another frame on the card now would push one off it that cannot
/// be saved: the card's cache is full and every read-back slot is taken.
///
/// A frame pushed off the card is read back so memory and disk can keep it,
/// a few at a time, and one pushed off with no slot free is simply lost. The
/// ring fills by promoting eight frames in a couple of milliseconds, which
/// lost half of what they displaced, and those were composited again the next
/// time round. Work that is ahead of the picture waits a turn instead.
#[frb(ignore)]
pub(super) fn card_backed_up(renderer: &lumit_render::headless::HeadlessRenderer) -> bool {
    let (used, _, entries) = renderer.frame_texture_stats();
    let one = used.checked_div(entries).unwrap_or(0);
    !renderer.frame_texture_fits(one) && renderer.demotions_saturated()
}

#[frb(ignore)]
pub(super) fn held_in_a_tier(
    renderer: &lumit_render::headless::HeadlessRenderer,
    disk: &lumit_render::diskio::DiskIo,
    key: u128,
    bgra: bool,
) -> bool {
    renderer.has_frame_texture(key, bgra) || crate::framecache::contains(key) || disk.contains(key)
}

/// Whether a coming frame is worth a read off disk.
///
/// Only one of the four answers leads to a read: the frame is on disk, and no
/// tier above holds it, and nobody has asked for it yet. A read in any other
/// case is IO for a frame that is already there, or a second copy of a read that
/// is already running.
#[frb(ignore)]
pub(super) fn wants_disk_lead(
    on_card: bool,
    in_memory: bool,
    on_disk: bool,
    already_asked: bool,
) -> bool {
    on_disk && !on_card && !in_memory && !already_asked
}

/// The quality one **still** frame is made and named under — a scrub, a drag
/// preview, or the republish after a lens bake.
///
/// It is the scale the caller asked for, and deliberately **not** scaled by
/// the adaptive tier. The tier is playback's own instrument: it buys a
/// cheaper composite so a run keeps time, and [`playback_quality`] applies it
/// where that trade is being made. Nothing still is being paced.
///
/// The idle fill and the display path must derive this the same way or the
/// fill banks frames the scrub cannot find, so they both come here.
#[frb(ignore)]
pub(super) fn still_quality(scale: f32) -> lumit_render::plan::Quality {
    quality_for(scale)
}

#[frb(ignore)]
pub(super) fn playback_quality(
    scale: f32,
    mode: BridgePlaybackMode,
    tier: u32,
) -> lumit_render::plan::Quality {
    let effective = if matches!(mode, BridgePlaybackMode::Adaptive) {
        scale * crate::realtime::tier_scale(tier)
    } else {
        scale
    };
    quality_for(effective)
}

/// Get one frame ready to show, taking the cheapest route the tiers allow
/// (docs/06 §5.1: VRAM first, then promote from the tiers below, and only then
/// composite).
///
/// The order is the ladder itself:
///
/// 1. **Already on the card** — [`HeadlessRenderer::render_prepared`] answers
///    from its own cache without compositing.
/// 2. **Held in memory** — uploaded straight back into a texture, which is a
///    fraction of a composite and the reason the RAM tier exists at all. During
///    playback this has usually happened already, in advance
///    ([`line_up_frame`]); what is left here is the frame nobody looked ahead
///    for — a scrub, or the first frame of a pass.
/// 3. **Parked on disk** — *asked for*, never waited on. A disk read plus
///    decompression is not something to hold the preview open for, so the frame
///    is composited now and the copy off disk lands a turn or two later, in time
///    for the next visit. This is what makes reopening a project warm up as you
///    scrub rather than only where the fill has reached. Playback does not wait
///    for that second visit: it asks for the coming frames in advance
///    ([`line_up_frame`]), thus a parked span plays from the card.
/// 4. **Composited**, and banked on the way past.
#[frb(ignore)]
pub(super) fn prepare_frame(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
    bgra: bool,
    cacheable: bool,
) -> Result<lumit_render::headless::PreparedFrame, String> {
    let name = (cacheable && crate::framecache::caching::on())
        .then(|| state.renderer.frame_key(document, comp, frame, quality))
        .flatten();
    prepare_named(state, document, comp, frame, quality, bgra, name)
}

#[frb(ignore)]
pub(super) fn prepare_named(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
    bgra: bool,
    name: Option<u128>,
) -> Result<lumit_render::headless::PreparedFrame, String> {
    // A held frame is served even while the render-time column is measuring. A
    // frame promoted from memory cost a copy, not a composite, so it has no
    // per-layer numbers to give; the worker notes that below and composites it
    // again for the numbers when it is next idle, rather than making the user
    // wait for a picture the bar already shows as held.
    let measuring = state.renderer.measuring();
    if let Some(key) = name.filter(|key| !state.renderer.has_frame_texture(*key, bgra)) {
        let provenance = lumit_render::headless::FrameProvenance {
            comp,
            frame,
            scale_q: lumit_render::headless::preview_scale_q(quality),
            quality,
        };
        match crate::framecache::held(key) {
            // Only the order it came down in can go back up: a frame read in the
            // other channel order would show with red and blue swapped, so it is
            // left for the composite below.
            Some(held) if held.bgra == bgra => {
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
            Some(_) => {}
            None => {
                if state.disk.contains(key) && !state.disk_wanted.contains_key(&key) {
                    state.disk_wanted.insert(
                        key,
                        DiskWant {
                            provenance,
                            asked: web_time::Instant::now(),
                        },
                    );
                    _ = state
                        .disk
                        .tx
                        .send(lumit_render::diskio::Cmd::Load { hash: key, bgra });
                }
            }
        }
    }
    // Named once, above: hashing the composition again here would be the same
    // walk twice per frame.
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
    // Answered from the card: no numbers were made, so note the frame for the
    // idle measure.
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
