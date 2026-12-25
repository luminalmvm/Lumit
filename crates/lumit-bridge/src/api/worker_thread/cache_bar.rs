use super::*;

/// How often the drive the disk cache is on is asked for its free space.
pub(super) const DISK_ROOM_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// How often the cache bar's strip may be recomputed. Building it names every
/// frame of the composition, which is a hash apiece — cheap per frame, worth
/// bounding across a long one. A tenth of a second is far finer than the eye
/// needs on a progress stripe and leaves the worker's core to the fill.
pub(super) const BAR_MIN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(150);

/// The same, while playback is running.
///
/// This walk shares the thread that renders frames, and during playback that
/// thread has a deadline: every millisecond spent naming frames for the stripe
/// is a millisecond the next frame does not have. Half a second still fills the
/// bar visibly as playback lays frames down — a stripe is not something read at
/// frame precision — and it cuts the work to a third of what an idle editor,
/// which has the whole thread to itself, is happy to spend.
const BAR_MIN_INTERVAL_PLAYING: std::time::Duration = std::time::Duration::from_millis(500);

const BAR_SWEEP_BUDGET: std::time::Duration = std::time::Duration::from_millis(6);
pub(super) const CACHE_IDLE_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

/// What a published cache-bar strip was computed from. Recomputed only when one
/// of these moves, so an editor sitting still hashes nothing.
#[frb(ignore)]
#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) struct BarFingerprint {
    comp: Uuid,
    /// The view the strip is named for: the active one, through its own 3D
    /// view and the chip.
    view: u32,
    frames: u64,
    scale_q: u16,
    revision: u64,
    /// The VRAM cache's change counter — it moves on every insert, clear and
    /// resize, which is what catches a cache at its budget swapping one frame
    /// for another (both totals stay put while the holdings change).
    vram_version: u64,
    ram_entries: u64,
    disk_entries: u64,
    lookup_only: bool,
}

/// Apply cross-thread cache controls, move frames between the tiers, and keep
/// the meters fresh — run once per worker loop turn, cheap when nothing
/// changed (a handful of atomic loads).
#[frb(ignore)]
pub(super) fn sync_caches(state: &mut WorkerState) {
    // Nothing here clears a tier because the document changed. It used to: the
    // frames were named by position, so a committed edit did not rename any of
    // them and the only safe answer was to throw them all away. They are named
    // by content now (docs/06 §5.2), so an edit renames exactly the frames
    // it changed and leaves the rest addressable — which is what keeps the cache
    // bar green through a rename, and what makes an undo instantly valid.
    if state.card_cache.sync(
        &mut state.renderer,
        state.playback.as_ref().map(|playback| playback.mode),
        state.last_request.elapsed(),
    ) {
        state.fill_exhausted = false;
    }
    let clears = crate::framecache::vram::clears();
    if clears != state.seen_vram_clears {
        state.seen_vram_clears = clears;
        state.renderer.clear_frame_textures();
        if !crate::framecache::preview_enabled() {
            state.stand_ins.clear();
        }
        state.fill_exhausted = false;
    }
    crate::framecache::publish_comp_decodes(state.renderer.decoded_frames());
    // Decoded footage gets a quarter of the memory cache's budget, so the
    // figure in Settings holds both, and a new renderer picks it up on its
    // first turn. Cheap when nothing changed.
    let (_, ram_budget, _, _, _) = crate::framecache::stats();
    let decode_budget = (ram_budget / 4).max(lumit_render::decode::DEFAULT_DECODE_CACHE_BYTES);
    state.renderer.set_decode_budget(decode_budget);
    // The decoded-frame pool's share of the memory report. Published on
    // the same turn as the rest, so the numbers a report adds up were all read
    // at one moment rather than across a second of drift.
    // Short of memory: give back the colder half of the memory cache before
    // the machine starts paging (checked at most once a second).
    // The idle fill is not woken for it: refilling what was just given back
    // is the opposite of the point.
    let _ = crate::framecache::trim_if_memory_low();
    let (decoded_bytes, decoders) = state.renderer.decode_memory();
    crate::framecache::decode::publish(decoded_bytes as u64, decoders as u64);
    crate::framecache::disk::publish_pending_parks(state.disk.pending_parks() as u64);
    // Hand back what this turn dropped. A frame that has been evicted,
    // a read-back that has been taken, an intermediate the compositor finished
    // with: all of them are only *marked* destroyed when they are dropped, and
    // the driver reclaims them on the device's next maintain. Rendering into a
    // cache on a worker thread never asks for one, so without this line they
    // sat un-freed until something else happened to poll — which is how the
    // editor reached tens of gigabytes while idle.
    //
    // Non-blocking, and once a turn: it drains what has already finished.
    state.renderer.reclaim_gpu();
    crate::framecache::real::follow(&mut state.renderer);

    // The driver's own accounting. The byte figures are available on Vulkan
    // — Metal keeps none — so the live-object counts ride with them: those
    // every backend keeps, and they are what says whether a dropped frame was
    // actually destroyed.
    let (allocated, reserved) = state.renderer.gpu_allocator_bytes().unwrap_or((0, 0));
    let (textures, buffers) = state.renderer.gpu_live_objects();
    crate::framecache::gpu::publish(allocated, reserved, textures, buffers);
    crate::framecache::gpu::publish_unified(state.renderer.unified_memory());
    // The governor's own account of all of it (docs/13 §3), published beside
    // the driver's so a report can be read against the thing it is meant to
    // describe: the ladder stepping is only visible if somebody says so.
    crate::framecache::governor::publish(
        state.renderer.governor(),
        state.renderer.vram_overdrawn(),
    );
    let (used, _, entries) = state.renderer.frame_texture_stats();
    if (used as u64, entries as u64) != state.published_vram {
        state.published_vram = (used as u64, entries as u64);
        crate::framecache::vram::publish(used as u64, entries as u64);
        // What the card holds has changed, thus there may be something new to
        // copy down. Cheaper than asking the backup itself, which would walk
        // every held frame to find out.
        state.backup_exhausted = false;
    }

    sync_disk(state);
    drain_demotions(state);
    collect_disk_loads(state);
}

/// Keep the disk tier pointed at the right folder and inside its budget, and
/// mirror what it holds (docs/06 §5.4).
#[frb(ignore)]
pub(super) fn sync_disk(state: &mut WorkerState) {
    let (epoch, location) = crate::framecache::disk::location();
    let root = if crate::framecache::preview_enabled() {
        disk_root(state, &location)
    } else {
        None
    };
    if (epoch, root.clone()) != state.seen_disk_location && state.disk.set_root(root.clone()) {
        state.seen_disk_location = (epoch, root.clone());
        crate::framecache::disk::publish_root(
            root.as_ref().map(|r| r.to_string_lossy().into_owned()),
        );
        state.disk_wanted.clear();
        state.unparked.clear();
        // A different folder holds different frames, so there may be something
        // to promote again — and everything held is unparked as far as the new
        // folder is concerned, thus there is a backup to make.
        state.fill_exhausted = false;
        state.backup_exhausted = false;
    }
    let budget = crate::framecache::disk::budget();
    if budget != state.applied_disk_budget && state.disk.set_cap(budget) {
        state.applied_disk_budget = budget;
    }
    // The drive is asked now and then rather than every turn, and the answer
    // only sent on when it has moved by more than a frame or two.
    if state.disk_room_asked.elapsed() >= DISK_ROOM_EVERY {
        state.disk_room_asked = web_time::Instant::now();
        let room = root.as_deref().map_or(u64::MAX, |r| {
            crate::framecache::disk::room(
                r,
                state
                    .disk
                    .used_bytes
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
        });
        if room.abs_diff(state.applied_disk_room) > 256 << 20 && state.disk.set_room(room) {
            state.applied_disk_room = room;
        }
    }
    let clears = crate::framecache::disk::clears();
    if clears != state.seen_disk_clears && state.disk.clear() {
        state.seen_disk_clears = clears;
        state.disk_wanted.clear();
        state.unparked.clear();
    }
    let (disk_used, disk_entries) = state.disk.stats();
    crate::framecache::disk::publish(disk_used, disk_entries);
}

/// Where this project's parked frames belong, for the location the user chose.
///
/// `None` means the tier stays off — only possible on a platform with no home
/// directory at all, since an unsaved project falls back to the application's
/// own cache folder rather than losing the tier (a project caches from the
/// moment it is created; the document's id is in the `.lum` and survives every
/// save, so its frames are still there tomorrow).
#[frb(ignore)]
fn disk_root(
    state: &WorkerState,
    location: &crate::framecache::disk::Location,
) -> Option<std::path::PathBuf> {
    let project = state.project.state().ok()?;
    let project = project.read().ok()?;
    crate::project_cache::root(&project, location)
}

pub(super) const DISK_PRE_ASK: u64 = lumit_render::diskio::MAX_PENDING_READS as u64;

/// Paint one just-banked frame straight into the worker's strip, when the
/// strip being shown is of that composition at that scale.
///
/// This is what turns frames green WHILE playback lays them down. The sweep
/// walks forward from the playhead and wraps, so the frames playback just
/// banked — always just *behind* the playhead — are the last it reaches, and
/// the stripe sat visibly unchanged until a pause let the sweep catch up. The
/// bank itself knows exactly which frame it filed; telling the strip directly
/// costs one array write against the sweep's comp hash per frame.
///
/// Takes the fields rather than the whole worker state, because two of its
/// callers run while the playback state is borrowed and the borrow checker is
/// right to insist the paths stay disjoint.
#[frb(ignore)]
pub(super) fn mark_banked(
    published: Option<BarFingerprint>,
    strip: &mut [u8],
    dirty: &mut bool,
    comp: Uuid,
    frame: u64,
    scale_q: u16,
) {
    let Some(fingerprint) = published else {
        return;
    };
    if fingerprint.comp != comp || fingerprint.scale_q != scale_q {
        return;
    }
    let Ok(slot) = usize::try_from(frame) else {
        return;
    };
    // Held here, at full size. A bare 2 left the size half empty, which the bar
    // draws as its shortest step until the next sweep put it right.
    let held = crate::framecache::bar::pack(2, lumit_eval::schedule::FINEST_TIER as u8);
    if let Some(value) = strip.get_mut(slot) {
        if *value != held {
            *value = held;
            *dirty = true;
        }
    }
}

/// Compute and publish the cache bar's per-frame strip (docs/06 §5.6).
///
/// The bar leaves a note saying which composition, how many frames and what
/// preview scale it is drawing; this names each of those frames and asks the
/// three tiers whether they hold it. The interface never touches a cache itself
/// — it could not, since naming a frame needs the renderer's probe results, and
/// hashing hundreds of frames is not work for the thread that paints.
///
#[frb(ignore)]
pub(super) fn publish_cache_bar(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    quiet: &lumit_eval::epoch::EpochToken,
) {
    if quiet.cancelled() {
        return;
    }
    if !crate::framecache::preview_enabled() {
        return;
    }
    let Some((comp_id, frames, scale_q)) = crate::framecache::bar::wanted() else {
        return;
    };
    if frames == 0 {
        return;
    }
    let interval = if state.playback.is_some() {
        BAR_MIN_INTERVAL_PLAYING
    } else {
        BAR_MIN_INTERVAL
    };
    if state.bar_published_at.elapsed() < interval {
        return;
    }
    let (document, revision) = {
        let Ok(project) = state.project.state() else {
            return;
        };
        let Ok(project) = project.read() else {
            return;
        };
        project.store.snapshot_and_revision()
    };
    // The bar shows what the active view will be served, so its frames are
    // named the way that view's are, under its look.
    let view = state.serve_active();
    let camera = state.camera_views.get(&view).copied();
    let document = viewed_kept(
        &mut state.viewed,
        state.prefix.clone(),
        camera,
        revision,
        document,
    );
    let (ram_entries, disk_entries) = (crate::framecache::stats().2 as u64, state.disk.stats().1);
    let fingerprint = BarFingerprint {
        comp: comp_id,
        view,
        frames,
        scale_q,
        revision,
        vram_version: state.renderer.frame_texture_version(),
        ram_entries,
        disk_entries,
        lookup_only: state.playback.is_some() || state.last_request.elapsed() < CACHE_IDLE_DELAY,
    };
    let was = state.published_bar;
    let changed = was != Some(fingerprint);
    // Nothing has moved and the strip is already true per frame: nothing to do.
    // Note the second half — an unchanged world is exactly when the refinement
    // pass gets to make progress, so this cannot simply return on `!changed`.
    if !changed && state.bar_refined_to >= frames {
        return;
    }
    if document.comp(comp_id).is_none() {
        return;
    }
    // Whether every frame's *name* may have changed, as against merely which of
    // them are held. A different composition, length, scale or document revision
    // renames frames, so the strip means nothing and is rebuilt; a frame merely
    // arriving in a tier leaves the names alone, so the strip stands and only its
    // values need refreshing.
    let renamed = was.is_none_or(|old| {
        (old.comp, old.view, old.frames, old.scale_q, old.revision)
            != (comp_id, view, frames, scale_q, revision)
    });
    let published_at = state.bar_published_at;
    state.published_bar = Some(fingerprint);
    state.bar_published_at = web_time::Instant::now();

    let bgra = zero_copy_wants_bgra();
    let scale = f32::from(scale_q) / 1000.0;
    let quality = quality_for(scale);
    // The config the document names, before a single frame is named under
    // it: the colour choice folds into every frame's key (§5.5), so a
    // name worked out against a stale config would be one the render is
    // about to disagree with. Cheap when nothing changed — one file read
    // and a hash comparison — and the reason a config edited on disk
    // retires the frames it made.
    state.renderer.sync_colour(&document);

    // Naming one frame needs the renderer, the document and the three tiers; the
    // walk over frames needs none of them. Split so the walk can be tested
    // without a graphics card (see `bar_strip_tests`).
    //
    // The strip is taken out of the worker for the duration: naming a frame wants
    // the whole of `state`, and holding a borrow of one of its fields across that
    // is what the borrow checker is for.
    let mut strip = std::mem::take(&mut state.bar_strip);
    // What the strip held going in, so the publish below knows whether this
    // turn's sweep changed anything the frontend should redraw for. Direct
    // paints since the last publish are already in `strip`; `bar_dirty` is
    // what remembers those.
    let before = strip.clone();
    // A sweep in progress finishes before any restart. During playback the
    // holdings move constantly — every promoted frame is an insert — and
    // restarting the sweep on each movement meant it started from zero at
    // every publish and never converged: the whole strip was renamed from
    // scratch, on the render thread, for as long as playback promoted frames.
    // Only a COMPLETED sweep restarts to pick up moved holdings; renamed
    // frames rebuild outright below regardless.
    let rebuild = renamed || strip.len() != frames as usize;
    let can_name_again = was.is_some_and(|old| old.lookup_only && !fingerprint.lookup_only);
    let restart = rebuild || can_name_again || (changed && state.bar_refined_to >= frames);
    if rebuild {
        strip.clear();
        strip.resize(frames as usize, 0);
    }
    if restart {
        state.bar_anchor = match &state.last_shown {
            Some((_, comp, frame, _)) if comp.id == comp_id => *frame % frames,
            _ => 0,
        };
        state.bar_refined_to = 0;
    }
    let started = web_time::Instant::now();
    let (anchor, refined_to) = (state.bar_anchor, state.bar_refined_to);
    let mut yielded = false;
    let refined_to = refine_bar_strip(
        &mut strip,
        anchor,
        refined_to,
        frames,
        &mut |frame, previous| {
            if quiet.cancelled() {
                yielded = true;
                return None;
            }
            (started.elapsed() < BAR_SWEEP_BUDGET).then(|| {
                if fingerprint.lookup_only
                    && state
                        .names
                        .get(revision, view, comp_id, frame, crate::names::tag(quality))
                        .is_none()
                {
                    return previous;
                }
                frame_tier(
                    state,
                    &document,
                    revision,
                    comp_id,
                    frame,
                    quality,
                    scale,
                    bgra,
                    fingerprint.lookup_only,
                )
            })
        },
    );
    if yielded {
        state.bar_strip = before;
        state.published_bar = was;
        state.bar_published_at = published_at;
        return;
    }
    state.bar_strip = strip;
    state.bar_refined_to = refined_to;
    let pixels_changed = state.bar_dirty || state.bar_strip != before;
    state.bar_dirty = false;
    crate::framecache::bar::publish(comp_id, scale_q, state.bar_strip.clone());
    // Nudge the frontend when the strip's PIXELS moved. The bar widget redraws
    // only when it hears this (`cacheChanged` in Dart) — and until now nothing
    // said it during playback, so the stripe stayed exactly as it was at the
    // press of play and only caught up at the pause, when the idle fill's own
    // nudges resumed.
    if pixels_changed {
        _ = stream.add(WorkerResponse::CacheFilled);
    }
}

#[frb(ignore)]
pub(super) fn sweep_anchor(
    kept: &mut u64,
    playhead: u64,
    refined_to: u64,
    rebuild: bool,
    frames: u64,
) -> u64 {
    if rebuild || refined_to == 0 || refined_to >= frames {
        *kept = playhead;
    }
    *kept % frames.max(1)
}

/// What the bar should draw for one frame, as the two-nibble strip byte
/// [`crate::framecache::bar`] documents: the storage state (`0` nothing, `1`
/// held coarser, `2` held at this scale, `3` on disk coarser, `4` on disk at
/// this scale) and the preview divisor the found picture was made at (`1`
/// full … `4` quarter, relative to the scale asked about). Playable beats
/// promotable — a frame both held and parked reads as held.
///
/// **Which coarser scales are probed, and why only those.** The adaptive tiers
/// the realtime controller actually drops to ([`crate::realtime::tier_scale`]:
/// Half, Third, Quarter). Under content keying the scale is inside the name,
/// so "held at *some* coarser scale" cannot be read off a hash; these are the
/// scales frames genuinely get cached at, which is what both the dimmed state
/// and the reported divisor exist to report. A frame held at any other scale
/// is not found, and reads as nothing held.
///
/// Names go through the memo ([`frame_name`]); the caller has presynced the
/// document. `fast` is set while playback runs: the walk then shares the
/// render thread's deadline, so a frame parked at this scale is reported as
/// such without paying the three coarser probes (a comp hash apiece on a memo
/// miss) — the one answer that changes is the rare frame both parked at scale
/// and held coarser, which reads blue for a publish instead of dimmed green.
#[allow(clippy::too_many_arguments)]
#[frb(ignore)]
fn frame_tier(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    revision: u64,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
    scale: f32,
    bgra: bool,
    fast: bool,
) -> u8 {
    use lumit_eval::schedule::FINEST_TIER;

    // Naming and probing one frame needs the renderer, the document and the
    // three tiers; deciding what the answers add up to needs none of them.
    // Split for the same reason the strip walk is (see `publish_cache_bar`):
    // the rule below is then a plain function a test can drive without a
    // graphics card.
    bar_byte(fast, |divisor| {
        let quality = if divisor == FINEST_TIER {
            quality
        } else {
            quality_for(scale * crate::realtime::tier_scale(divisor))
        };
        // A frame that cannot be named yet is not held anywhere under any
        // name, so it is neither.
        let key = if fast {
            state.names.get(
                revision,
                state.view_id(),
                comp,
                frame,
                crate::names::tag(quality),
            )
        } else {
            frame_name(state, document, revision, comp, frame, quality)
        };
        let Some(key) = key else {
            return (false, false);
        };
        let held = state.renderer.has_frame_texture(key, bgra) || crate::framecache::contains(key);
        // Playable outranks promotable, so a held frame's parking never needs
        // asking about.
        (held, !held && state.disk.contains(key))
    })
}

/// The bar's rule, given a `probe` that says whether the picture of one frame
/// at one preview divisor is held and whether it is parked. Returns the strip
/// byte [`crate::framecache::bar`] documents.
///
/// `probe` is called finest first and only as far as it must be, so the common
/// answer — held at the scale asked about — costs one probe.
#[frb(ignore)]
pub(super) fn bar_byte(fast: bool, mut probe: impl FnMut(u32) -> (bool, bool)) -> u8 {
    use crate::framecache::bar::pack;
    use lumit_eval::schedule::{COARSEST_TIER, FINEST_TIER};

    let full = FINEST_TIER as u8;
    let (held, parked_at_scale) = probe(FINEST_TIER);
    if held {
        return pack(2, full);
    }
    if fast && parked_at_scale {
        return pack(4, full);
    }
    // Finest first, so the first tier that answers is the best picture there
    // is of this frame — which is both the honest tier to report and a stable
    // one, since the walk does not depend on the order the tiers filled.
    let mut parked_coarser: Option<u8> = None;
    for divisor in (FINEST_TIER + 1)..=COARSEST_TIER {
        let (held, parked) = probe(divisor);
        if held {
            return pack(1, divisor as u8);
        }
        if parked && parked_coarser.is_none() {
            parked_coarser = Some(divisor as u8);
        }
    }
    if parked_at_scale {
        pack(4, full)
    } else if let Some(divisor) = parked_coarser {
        pack(3, divisor)
    } else {
        0
    }
}

/// One turn of the refinement pass: name up to `per_turn` more frames, starting
/// `refined_to` steps on from `anchor` and wrapping, and write each answer into
/// its own slot. Returns how far the sweep has now got.
///
/// Wrapping from the anchor rather than walking from frame zero is what puts the
/// part of the bar under the playhead first in the queue — on a long composition
/// the difference is whether the region you are looking at firms up now or in a
/// few seconds.
#[frb(ignore)]
pub(super) fn refine_bar_strip(
    tiers: &mut [u8],
    anchor: u64,
    refined_to: u64,
    per_turn: u64,
    tier_of: &mut dyn FnMut(u64, u8) -> Option<u8>,
) -> u64 {
    let frames = tiers.len() as u64;
    if frames == 0 {
        return 0;
    }
    let end = refined_to.saturating_add(per_turn).min(frames);
    for step in refined_to..end {
        let frame = (anchor + step) % frames;
        if let Some(slot) = tiers.get_mut(frame as usize) {
            let Some(tier) = tier_of(frame, *slot) else {
                return step;
            };
            *slot = tier;
        }
    }
    end
}

/// Whether this build's zero-copy transport wants BGRA (Windows and macOS) or
/// RGBA (Linux, and any build without one). The channel order is part of a
/// cached texture's identity, so every consumer has to ask the same question.
#[frb(ignore)]
pub(super) fn zero_copy_wants_bgra() -> bool {
    cfg!(any(
        all(
            any(windows, target_os = "linux"),
            feature = "desktop-vulkan"
        ),
        all(target_os = "macos", feature = "shared-texture-macos")
    ))
}

/// Whether any tier holds the frame named `key`: the card, memory or disk.
#[frb(ignore)]
pub(super) fn held_in_a_tier(
    renderer: &lumit_render::headless::HeadlessRenderer,
    disk: &lumit_render::diskio::DiskIo,
    key: u128,
    bgra: bool,
) -> bool {
    renderer.has_frame_texture(key, bgra) || crate::framecache::contains(key) || disk.contains(key)
}
