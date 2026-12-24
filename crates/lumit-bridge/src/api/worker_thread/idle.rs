use super::*;

pub(super) const REDRAWS: u32 = 3;
const REDRAW_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// Composite the frame a tier served while the column was measuring, measured
/// this time, and throw the picture away (serve the hit, measure afterwards).
///
/// The picture on screen is already right — it came from a tier, and a tier
/// holds exactly what a composite would make — so nothing is published here.
/// Only the numbers are wanted, and the profile sink carries those as they
/// are made. Rendered unnamed, so it neither displaces the held frame nor
/// banks a second copy of it. Nothing is measured unless the column still
/// wants numbers, and a frame whose composition has gone is simply dropped.
#[frb(ignore)]
pub(super) fn measure_pending(state: &mut WorkerState) {
    let Some((comp, frame, quality)) = state.pending_measure.take() else {
        return;
    };
    if !crate::profiling::wanted() {
        return;
    }
    let Some(document) = measure_document(&state.project) else {
        return;
    };
    let _stop = lumit_render::cancel::Scope::new(state.epochs.any.token());
    if measure_frame(&mut state.renderer, &document, comp, frame, quality) {
        state.pending_measure.get_or_insert((comp, frame, quality));
    }
}

#[frb(ignore)]
pub(super) fn decode_next(state: &mut WorkerState) {
    let Some((_, comp, frame, scale)) = state.last_shown.clone() else {
        return;
    };
    let next = Some((comp.id, frame + 1, scale.to_bits()));
    if state.decoded_next == next {
        return;
    }
    state.decoded_next = next;
    let Some(document) = measure_document(&state.project) else {
        return;
    };
    let quality = still_quality(scale);
    let wants = state
        .renderer
        .prefetch_wants(&document, comp.id, frame + 1, quality);
    state.prefetcher.request(wants);
}

/// The document the idle measure renders against — **and the only place that
/// measure touches the project lock**, so the guard is gone by the time the
/// card is asked for anything (docs/14 §"no locks across GPU").
///
/// # In plain terms
///
/// Measuring a frame is the slowest thing the engine does: it gives up
/// batching and waits for the graphics card at every layer and every effect
/// (`lumit_render::profile`), which on a heavy composition is seconds. The
/// project's document sits behind a read/write lock, and this used to hold the
/// *read* half across the whole of that — the snapshot was bound over the
/// guard, which shadows it rather than ending it, so the guard lived to the end
/// of the function.
///
/// That is what froze the application. Letting go of a value drag commits on
/// Dart's own thread and wants the *write* half; it queued behind the measure,
/// and a Rust `RwLock` with a writer waiting turns every later reader away too
/// — so every `#[frb(sync)]` question the interface asks while it rebuilds
/// queued behind that. One idle measure, and nothing moved until the fenced
/// composite finished. Taking the snapshot and getting out is what
/// [`idle_fill`] and [`republish_after_bake`] either side of this already do.
#[frb(ignore)]
pub(super) fn measure_document(
    project: &crate::api::project::ProjectReference,
) -> Option<std::sync::Arc<lumit_core::model::Document>> {
    let state = project.state().ok()?;
    let held = state.read().ok()?;
    Some(held.store.snapshot())
}

/// The measured composite itself — apart from the worker's state so a test
/// can drive it with a renderer alone.
#[frb(ignore)]
fn measure_frame(
    renderer: &mut HeadlessRenderer,
    document: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
) -> bool {
    renderer.measure_frames(true);
    renderer.aside(true);
    // The result is the numbers, which the profile sink has already carried
    // off; the texture is dropped. A fault here is a fault the scrub will
    // report in its own right.
    let made = renderer.render_prepared_named(
        document,
        comp,
        frame,
        quality,
        zero_copy_wants_bgra(),
        None,
    );
    renderer.measure_frames(false);
    renderer.aside(false);
    matches!(made, Err(e) if e == lumit_render::cancel::CANCELLED)
}

/// Copy ONE held frame down to disk while the editor is idle — so a session
/// that never fills the card's cache still leaves something for tomorrow.
///
/// # Why this exists
///
/// A frame used to reach the disk tier by one route only: it was pushed out of
/// the card's cache, read back on the way down, and parked. That route needs the
/// cache to be **full**. Give it a budget bigger than a session ever fills —
/// 10 GB on a roomy card — and it is never full, nothing is ever pushed out, and
/// nothing is ever written to disk. The tier whose whole purpose is to make
/// tomorrow start warm stayed empty, and the *more* memory the user gave the
/// cache the more certainly it stayed empty. Exactly the wrong way round, and
/// invisible: the cache bar was green all session, and green again as nothing
/// after a restart.
///
/// So the ladder has a second way down, used only when there is time to spare.
/// The frame stays on the card and keeps serving the Viewer; a copy goes to
/// memory and to disk. One frame per turn, and never more than the read-backs
/// already in flight allow, so this can never compete with the picture.
///
/// It runs on the same lull as the fill but is *not* gated on the fill being
/// finished: on a long composition the fill has frames to make for as long as
/// the budget lasts, and waiting for it to run out would mean waiting for ever.
#[frb(ignore)]
pub(super) fn idle_backup(state: &mut WorkerState) {
    // Nowhere to put them: the disk tier is off (no project folder yet, or no
    // home directory). Nothing to do until that changes, which `sync_disk`
    // reports by clearing the flag.
    if state.seen_disk_location.1.is_none() {
        state.backup_exhausted = true;
        return;
    }
    // Two disjoint borrows of the worker's state: the renderer walks its held
    // frames, the disk mirror answers which of them are already parked.
    //
    // **Already parked OR already on its way**. A frame counts as
    // parked only once the write has finished, so asking `contains` alone made
    // every frame in the write queue look like one that had never been
    // offered: this loop wakes every couple of milliseconds, so it read the
    // same frames off the card and queued them again and again, each copy a
    // whole frame of memory behind a thread already behind. That is how the
    // application reached tens of gigabytes while sitting idle.
    let disk = &state.disk;
    if !state
        .renderer
        .start_backup(&|hash| disk.contains(hash) || disk.is_pending(hash))
    {
        state.backup_exhausted = true;
    }
}

/// Render ONE uncached frame near the playhead into the VRAM frame cache —
/// Make the shown frame again when a Lens flare's bake has landed.
///
/// While a bake is in flight the Viewer keeps showing the lens before it — that
/// is the whole point, a wait instead of a freeze — but nothing else would ever
/// ask for that frame again, so without this the picture would stay one lens
/// behind until the user moved something. Nothing happens on any other tick:
/// the generation only moves when a bake is queued or lands, so an idle editor
/// with no flare in it does not so much as compare two numbers twice.
#[frb(ignore)]
pub(super) fn republish_after_bake(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    let now = state.renderer.flare_bake_generation();
    if now == state.bakes_seen {
        return;
    }
    // Still baking: the number moved because one was *queued*. Wait for it —
    // republishing now would make another provisional frame.
    if state.renderer.flare_bake_pending() {
        return;
    }
    state.bakes_seen = now;
    // The fill was stopped while the frames were unnameable; there is
    // something to bank again. In the browser build a frame the page decoded
    // may have landed, and the stand-ins held for it go.
    state.fill_exhausted = false;
    #[cfg(target_arch = "wasm32")]
    state.renderer.clear_decoded();
    republish_last_frame(state, stream);
}

#[frb(ignore)]
pub(super) fn drawn(state: &mut WorkerState, starved: bool) {
    let again = state.black.map_or(1, |(times, _)| times + 1);
    state.black = starved.then(|| (again, web_time::Instant::now()));
}

#[frb(ignore)]
pub(super) fn republish_once_there_is_room(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) {
    let due = state
        .black
        .is_some_and(|(times, at)| times <= REDRAWS && at.elapsed() >= REDRAW_AFTER * times);
    if due {
        republish_last_frame(state, stream);
    }
}

/// Make the frame the Viewer is showing again and send it.
///
/// Two callers, both of which have changed something about *how* the picture is
/// made without the frontend asking for anything: a lens finishing its bake,
/// and a renderer rebuilt after a device loss. Neither will be asked for a
/// frame — from the frontend's side nothing happened — so the worker has to
/// offer one, or the picture on screen stays as it was until the user happens
/// to move something.
///
/// Nothing at all when the Viewer has never shown anything, or the project has
/// closed under us.
#[frb(ignore)]
pub(super) fn republish_last_frame(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    // The views beside first, so the one being worked in ends up holding the
    // renderer's look. Not while playing, which has the worker to itself.
    if state.playback.is_none() {
        for shown in state.beside_shown.clone() {
            republish(state, stream, shown);
        }
    }
    if let Some(shown) = state.last_shown.clone() {
        republish(state, stream, shown);
    }
}

/// Make one view's last picture again, looking its way.
#[frb(ignore)]
fn republish(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    (view, comp_ref, frame, scale): (u32, CompositionReference, u64, f32),
) {
    state.set_view_id(view);
    look_at(state, view);
    let Ok(project) = state.project.state() else {
        return;
    };
    let Ok(document) = project.read().map(|held| held.store.snapshot()) else {
        return;
    };
    drop(project);
    // The chip is part of what the Viewer is showing, so the republish shows it
    // too — otherwise a finished bake quietly put the full stack back.
    let document = viewed_through(state.prefix, state.camera_view(), document);
    publish_frame(
        state,
        comp_ref.id,
        frame,
        scale,
        &document,
        stream,
        BridgePlaybackMode::EveryFrame,
        // A 3D viewport's draft is never banked.
        !state.camera_view().is_some_and(|v| v.draft),
    );
}

/// the idle-time background fill (docs/06 §5.5, forward-biased per
/// [`crate::playback::fill_order`]). One frame per call so a request arriving
/// mid-fill waits at most one render; sets `fill_exhausted` when there is
/// nothing (or no room) left, so an idle editor stops spending the GPU.
#[frb(ignore)]
pub(super) fn idle_fill(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    // Any request stops the fill's frame, which is made again next turn.
    let _stop = lumit_render::cancel::Scope::new(state.epochs.any.token());
    // The fill banks for the view the user is working in, under its look.
    state.serve_active();
    // A 3D viewport is a draft that moves all the time: filling through it
    // would only push the Viewer's own frames out.
    if state.camera_view().is_some_and(|v| v.draft) {
        state.fill_exhausted = true;
        return;
    }
    // A non-neutral Viewer view makes every frame unnameable, so the
    // fill would render frame after frame and bank none of them, never reach
    // the end of its list, and never stop — GPU work for nothing, for as long
    // as the exposure is off zero. There is nothing to fill while the picture
    // is not the composite, so the fill is simply finished.
    if !state.renderer.display_view().is_neutral() {
        state.fill_exhausted = true;
        return;
    }
    // Same shape while a Lens flare's bake is being made: every frame
    // is unnameable until it lands, so filling would render and bank nothing.
    // `republish_after_bake` sets the fill going again when it does.
    if state.renderer.flare_bake_pending() {
        state.fill_exhausted = true;
        return;
    }
    let shown = || state.last_shown.clone().map(|(_, c, f, s)| (c, f, s));
    let Some((comp_ref, anchor, scale)) = state.fill_at.clone().or_else(shown) else {
        state.fill_exhausted = true;
        return;
    };
    let (document, revision) = {
        let Ok(document) = state.project.state() else {
            state.fill_exhausted = true;
            return;
        };
        let Ok(document) = document.read() else {
            state.fill_exhausted = true;
            return;
        };
        document.store.snapshot_and_revision()
    };
    // The fill banks what the Viewer will ask for, and while the chip is on
    // that is the cut picture — a fill under the other name would be work
    // nothing ever reads back.
    let view = state.camera_view();
    let document = viewed_kept(&mut state.viewed, state.prefix, view, revision, document);
    let Some(comp) = document.comp(comp_ref.id) else {
        state.fill_exhausted = true;
        return;
    };
    let frames = comp
        .frame_rate
        .frame_at(lumit_core::time::CompTime(comp.duration.0))
        .max(1) as u64;
    // The work area bounds the fill when one is set (§5.5); else the comp.
    // Both ends are taken through `max(0)` before they are cast: a work area
    // from an older project file may sit outside the comp, and a negative frame
    // number cast unsigned is not a small number, it is an enormous one.
    let (first, last) = match comp.work_area {
        Some((a, b)) => (
            comp.frame_rate.frame_at(a).max(0) as u64,
            (comp.frame_rate.frame_at(b).max(0) as u64).min(frames - 1),
        ),
        None => (0, frames - 1),
    };
    // The same derivation the display path uses, so a frame the fill banks is
    // one a scrub can find.
    let quality = still_quality(scale);
    let bgra = zero_copy_wants_bgra();
    let (_, budget, _) = state.renderer.frame_texture_stats();
    let (cw, ch) = (comp.width, comp.height);
    let s = scale.clamp(0.05, 1.0);
    let frame_bytes = ((cw as f32 * s) as usize).max(1) * ((ch as f32 * s) as usize).max(1) * 4;
    // A budget that cannot hold one frame is a budget the fill cannot use: the
    // frame would evict itself the moment it landed.
    if budget < frame_bytes {
        state.fill_exhausted = true;
        return;
    }
    // **The fill does not stop at the card.** It used to keep a window around
    // the playhead, as many frames as the card's budget holds, and stop there
    // — which meant playback looping a work area longer than the window
    // re-rendered its far side every pass, while the worker sat idle. Now the
    // walk carries on: a frame rendered once the card is full pushes the
    // card's stalest frame out, and an eviction is a read-back into the RAM
    // tier (and on to disk). The eviction decision stays with the LRU, which
    // drops the stalest and cheapest first. What the walk leaves behind is the
    // card full and the rest of the work area held below it, so a loop that
    // fits in VRAM plus RAM plays warm from end to end. The reach is bounded
    // by both budgets, so the walk never cycles frames through disk.
    //
    // A frame held below is **climbed only while the card has room**. Once it
    // is full, promoting one would push another down — and the next turn
    // would promote that one, for ever. A frame in memory is warm enough; it
    // goes up when playback asks for it.
    // **The walk spends only the room there is.** Each frame it passes costs a
    // frame of room, except one already held in memory, whose bytes are
    // already out of the free figure. The room is the card's budget plus the
    // memory tier's *free* bytes, not its whole budget: the tier holds every
    // other comp's and every other scale's frames too, and counting those
    // bytes as room sent the walk past what the tier could keep, so frames it
    // made were evicted before playback asked for them and the next turn made
    // them again. The fill never ran out, and an idle editor kept the graphics
    // card busy.
    let mut room = (budget + crate::framecache::account::free()) / frame_bytes;
    // Frames the disk holds are asked for as the walk passes them, and the walk
    // carries on. A load is a message to another thread, thus queueing several
    // costs nothing here — and by the time the fill comes round again they have
    // arrived and gone onto the card, which is what makes a re-opened project
    // warm up by *reading* rather than by rendering everything a second time.
    // The walk's names are all of this one snapshot, and each is computed at
    // most once per edit (see `frame_name`).
    // The config the document names, before a single frame is named under
    // it: the colour choice folds into every frame's key (§5.5), so a
    // name worked out against a stale config would be one the render is
    // about to disagree with. Cheap when nothing changed — one file read
    // and a hash comparison — and the reason a config edited on disk
    // retires the frames it made.
    state.renderer.sync_colour(&document);
    for frame in crate::playback::fill_order(anchor, first, last) {
        if room == 0 {
            break;
        }
        if lumit_render::cancel::requested() {
            return;
        }
        // Naming the frame is what tells the fill whether there is anything to
        // do — and under content keying the name is the same one every tier files
        // it under, so a frame already held anywhere is skipped without a render.
        if let Some(key) = frame_name(state, &document, revision, comp_ref.id, frame, quality) {
            if state.renderer.has_frame_texture(key, bgra) {
                room -= 1;
                continue;
            }
            // **Held below: climb it, do not make it again.** The fill has no
            // deadline — that is what makes it the fill — thus a frame that
            // already exists in memory or in a file must never be composited
            // afresh. `prepare_frame` below would do that for a parked frame:
            // it asks for the copy and composites anyway, which is right when a
            // frame is due *now* and wrong here. After a re-opened project this
            // is the difference between reading a session's cache back and
            // rendering the whole of it a second time.
            let in_memory = crate::framecache::contains(key);
            if in_memory || state.disk.contains(key) {
                if !in_memory {
                    room -= 1;
                }
                let fits = state.renderer.frame_texture_fits(frame_bytes);
                // A full card climbs nothing, from memory or from disk: a
                // promotion would push another frame down, and the next turn
                // would promote that one, round and round through the disk
                // for ever. Frames below stay where they are until playback
                // or a scrub asks for them.
                if !fits {
                    continue;
                }
                let provenance = lumit_render::headless::FrameProvenance {
                    comp: comp_ref.id,
                    frame,
                    scale_q: lumit_render::headless::preview_scale_q(quality),
                    quality,
                };
                let uploaded = line_up_frame(
                    &mut state.renderer,
                    &state.disk,
                    &mut state.disk_wanted,
                    key,
                    provenance,
                );
                // An upload is this turn's work, exactly as a render would be:
                // a request arriving mid-fill then waits for one frame, not for
                // a window's worth. Asking the disk costs this thread nothing,
                // so the walk carries on queueing those.
                if uploaded {
                    mark_banked(
                        state.published_bar,
                        &mut state.bar_strip,
                        &mut state.bar_dirty,
                        comp_ref.id,
                        frame,
                        provenance.scale_q,
                    );
                    _ = stream.add(WorkerResponse::CacheFilled);
                    state.fill_exhausted = false;
                    return;
                }
                continue;
            }
        }
        // A render onto a full card pushes a frame out, and with every
        // read-back slot taken that frame is dropped rather than read back.
        // The next turn then finds it missing and makes it again, which on a
        // device with slow read-backs is a fill that never ends. So the fill
        // waits for a slot instead: not exhausted, nothing made this turn, and
        // the worker comes back in a couple of milliseconds.
        let (used, budget, _) = state.renderer.frame_texture_stats();
        if used + frame_bytes > budget && state.renderer.demotions_saturated() {
            return;
        }
        if !scrub::ready_to_fill(state, &document, comp_ref.id, frame, quality) {
            return;
        }
        let unkept = |state: &WorkerState| {
            lumit_gpu::device::read_stand_ins()
                + lumit_media::stand_ins()
                + state.renderer.frames_starved()
                + lumit_render::gpufx::ofx::missed()
                + lumit_render::decode::model_turns()
        };
        let stood_in = unkept(state);
        let started = web_time::Instant::now();
        state.renderer.aside(true);
        let outcome = prepare_frame(state, &document, comp_ref.id, frame, quality, bgra, true);
        state.renderer.aside(false);
        if !matches!(&outcome, Err(e) if *e != lumit_render::cancel::CANCELLED) {
            let cost = started.elapsed().as_secs_f64();
            crate::preview_size::observe_fill(comp_ref.id, state.view_id(), scale, revision, cost);
        }
        match outcome {
            // Tell the frontend, or the fill is invisible: the cache bar only
            // redraws when it hears something, and a fill shows no frame.
            Ok(_) => _ = stream.add(WorkerResponse::CacheFilled),
            Err(e) if e == lumit_render::cancel::CANCELLED => {}
            // A comp that will not render must not be retried in a loop.
            Err(_) => state.fill_exhausted = true,
        }
        // A frame drawn from an earlier frame's read-back, in place of footage still
        // on its way or without room on the card is never kept: wait.
        if unkept(state) != stood_in {
            state.fill_exhausted = true;
        }
        return;
    }
    // Nothing left for the fill to *make*. Copies may still be on their way up
    // from disk, and the fill does not wait for them by spinning: walking the
    // window again means naming every frame in it again, which is real work to
    // do while the answer is on another thread. What wakes it instead is the
    // copy landing — `collect_disk_loads` clears this the moment one reaches
    // the card, and the fill then finds it held and moves on to the next.
    state.fill_exhausted = true;
}
