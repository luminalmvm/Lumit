use super::*;

/// How often the drive the disk cache is on is asked for its free space.
pub(super) const DISK_ROOM_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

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
    // The card's cache never takes more than half of what the governor may
    // spend on the card. The other half is for the frame being drawn: a heavy
    // frame wants several gigabytes, and a cache that has taken the lot leaves
    // it to spill into system memory or lose the device. The meter reads the
    // figure that applies, not the one asked for.
    // Only where that budget is one the machine can be held to.
    let ceiling = if state.renderer.refuses_frames_over_budget() {
        usize::try_from(state.renderer.governor().vram.budget / 2).unwrap_or(usize::MAX)
    } else {
        usize::MAX
    };
    let budget = crate::framecache::vram::budget().min(ceiling);
    if budget != state.applied_vram_budget {
        state.applied_vram_budget = budget;
        // One VRAM budget, shared: a quarter holds the per-effect and nested
        // intermediates, the rest holds finished frames. Without
        // the split the intermediates sat outside the number the user set.
        let intermediates = budget / 4;
        state.renderer.set_effect_cache_budget(intermediates);
        state
            .renderer
            .set_frame_texture_budget(budget - intermediates);
        state.fill_exhausted = false;
    }
    // What the cache is holding to, read back from the cache itself rather than
    // from the wish above — so the meter cannot claim a budget the renderer
    // never took. Both stores count: the frames and the intermediates.
    crate::framecache::vram::publish_applied(
        state.renderer.frame_texture_stats().1 + state.renderer.effect_cache_stats().0 .1,
    );
    let clears = crate::framecache::vram::clears();
    if clears != state.seen_vram_clears {
        state.seen_vram_clears = clears;
        if !crate::framecache::caching::on() {
            crate::framecache::clear();
        }
        state.renderer.clear_frame_textures();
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

    // The driver's own accounting. The byte figures are Vulkan and D3D12 only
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
fn sync_disk(state: &mut WorkerState) {
    let (epoch, location) = crate::framecache::disk::location();
    let kept = &mut state.disk_sent.root;
    let root = disk_root(&state.project, kept, epoch, &location);
    let moved = state.disk_sent.follow(
        &mut state.disk,
        crate::framecache::disk::budget(),
        (epoch, root),
        crate::framecache::disk::room,
    );
    if moved {
        let root = state.disk_sent.location.1.as_deref();
        crate::framecache::disk::publish_root(root.map(|r| r.to_string_lossy().into_owned()));
        // A different folder holds different frames, so there may be something
        // to promote again — and everything held is unparked as far as the new
        // folder is concerned, thus there is a backup to make.
        state.fill_exhausted = false;
        state.backup_exhausted = false;
    }
    let clears = crate::framecache::disk::clears();
    if clears != state.seen_disk_clears {
        state.seen_disk_clears = clears;
        _ = state.disk.tx.send(lumit_render::diskio::Cmd::Clear);
        lumit_render::sim::spill::clear();
    }
    let (disk_used, disk_entries) = state.disk.stats();
    crate::framecache::disk::publish(disk_used, disk_entries);
}

#[frb(ignore)]
pub(super) struct DiskSent {
    pub(super) budget: u64,
    pub(super) room: Option<u64>,
    pub(super) location: (u64, Option<std::path::PathBuf>),
    room_asked: web_time::Instant,
    root: crate::project_cache::KeptRoot,
}

impl DiskSent {
    pub(super) fn new() -> Self {
        Self {
            budget: 0,
            room: None,
            location: (u64::MAX, None),
            room_asked: crate::turns::long_ago(DISK_ROOM_EVERY),
            root: crate::project_cache::KeptRoot::default(),
        }
    }

    pub(super) fn follow(
        &mut self,
        disk: &mut lumit_render::diskio::DiskIo,
        budget: u64,
        location: (u64, Option<std::path::PathBuf>),
        room: impl Fn(&std::path::Path, u64) -> u64,
    ) -> bool {
        let moved = location != self.location;
        if budget != self.budget {
            if moved {
                disk.set_root(None);
            }
            self.budget = budget;
            _ = disk.tx.send(lumit_render::diskio::Cmd::SetCap(budget));
        }
        if moved {
            disk.set_root(location.1.clone());
            self.location = location;
            self.room = None;
            self.room_asked = crate::turns::long_ago(DISK_ROOM_EVERY);
        }
        // The drive is asked now and then rather than every turn, and the answer
        // only sent on when it has moved by more than a frame or two.
        if self.room_asked.elapsed() >= DISK_ROOM_EVERY {
            if let Some(used) = disk.used_once_open() {
                self.room_asked = web_time::Instant::now();
                let root = self.location.1.as_deref();
                let room = root.map_or(u64::MAX, |r| room(r, used));
                let changed = |sent| room.abs_diff(sent) > 256 << 20;
                if self.room.is_none_or(changed) {
                    self.room = Some(room);
                    _ = disk.tx.send(lumit_render::diskio::Cmd::SetRoom(room));
                }
            }
        }
        moved
    }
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
    project: &ProjectReference,
    kept: &mut crate::project_cache::KeptRoot,
    epoch: u64,
    location: &crate::framecache::disk::Location,
) -> Option<std::path::PathBuf> {
    let project = project.state().ok()?;
    let project = project.read().ok()?;
    kept.root(&project, epoch, location)
}

/// Collect the frames the graphics card has finished handing back, and put them
/// where they belong: in memory, and parked on disk (docs/06 §5.3's ladder).
///
/// Both are handed over rather than chained — a frame goes to disk on the way
/// down, not when memory later forgets it, so an editor that crashes has still
/// banked what it rendered.
#[frb(ignore)]
pub(super) fn drain_demotions(state: &mut WorkerState) {
    if !crate::framecache::caching::on() {
        state.unparked.clear();
        drop(state.renderer.poll_demotions());
        return;
    }
    // The copies the disk had no room in its queue for last time, oldest
    // first. One refused was never offered again: it lived in memory until
    // memory let it go, and was then composited from the beginning.
    while let Some(waiting) = state.unparked.front() {
        let key = waiting.key;
        let settled = state.disk.contains(key) || state.disk.is_pending(key) || {
            state.disk.park(
                key,
                waiting.width,
                waiting.height,
                waiting.bgra,
                waiting.bytes.clone(),
                waiting.cost_ms,
                waiting.scale_q,
            )
        };
        if !settled {
            break;
        }
        state.unparked.pop_front();
    }
    for mut demoted in state.renderer.poll_demotions() {
        // One allocation for both tiers. The frame goes to memory and to disk at
        // the same time, and it is 8 MB at 1080p, thus a copy for each tier was
        // the most costly part of a demotion.
        let bytes = std::sync::Arc::new(std::mem::take(&mut demoted.rgba));
        // `park` rather than a bare send: it refuses a frame already on its way
        // down and refuses everything once the queue is full, which is what
        // keeps a write-behind queue from becoming a memory leak. One it
        // refuses waits here and is offered again next turn.
        //
        // What it cost and what size it was made at go with it, so the disk
        // tier's cap can weigh it against its neighbours rather than taking
        // whatever was written first (docs/06 §5.3).
        let waiting = Unparked {
            key: demoted.key,
            width: demoted.width,
            height: demoted.height,
            bgra: demoted.bgra,
            bytes: bytes.clone(),
            cost_ms: demoted.cost_ms,
            scale_q: demoted.provenance.scale_q,
        };
        let parked = !state.disk.contains(waiting.key)
            && state.disk.park(
                waiting.key,
                waiting.width,
                waiting.height,
                waiting.bgra,
                bytes.clone(),
                waiting.cost_ms,
                waiting.scale_q,
            );
        let filed =
            parked || state.disk.contains(waiting.key) || state.disk.is_pending(waiting.key);
        if !filed {
            // Bounded, as the queue it stands behind is: past this the oldest
            // goes without, which costs a composite if it is wanted again.
            if state.unparked.len() >= MAX_UNPARKED {
                state.unparked.pop_front();
            }
            state.unparked.push_back(waiting);
        }
        let on_disk = filed && state.disk_sent.location.1.is_some();
        if !(demoted.still_on_card && on_disk) {
            crate::framecache::put_demoted(demoted.key, &demoted, bytes);
        }
    }
}

/// A frame waiting for room in the disk tier's queue.
#[frb(ignore)]
pub(super) struct Unparked {
    key: u128,
    width: u32,
    height: u32,
    bgra: bool,
    bytes: std::sync::Arc<Vec<u8>>,
    cost_ms: u32,
    scale_q: u16,
}

/// The most frames kept waiting for the disk. Each holds its pixels, 8 MB at
/// 1080p, so this is a quarter of a gigabyte at worst.
const MAX_UNPARKED: usize = 32;

/// Put frames that have come back off disk onto the graphics card, so a promoted
/// frame is shown without compositing anything (docs/06 §5.1: "promotes
/// disk→RAM→VRAM ahead of the playhead").
#[frb(ignore)]
pub(super) fn collect_disk_loads(state: &mut WorkerState) {
    if !crate::framecache::caching::on() {
        state.disk_wanted.clear();
        state.disk.loaded.try_iter().for_each(drop);
        return;
    }
    let present_due = state.playback.as_ref().is_some_and(|playback| {
        matches!(playback.mode, BridgePlaybackMode::Adaptive)
            && playback.pre_rolled
            && playback.ring.front().is_some_and(|(frame, ..)| {
                let room = std::time::Duration::from_secs_f64(0.75 / playback.fps);
                playback
                    .wait_until_present(&[*frame])
                    .is_none_or(|wait| wait < room)
            })
    });
    let most = if present_due || card_backed_up(&state.renderer) {
        0
    } else if let Some(playback) = &state.playback {
        usize::from(playback.hold_for_present().is_none())
    } else {
        usize::MAX
    };
    let loaded: Vec<_> = state.disk.loaded.try_iter().take(most).collect();
    for frame in loaded {
        let Some(want) = state.disk_wanted.remove(&frame.hash) else {
            // Nobody is waiting for it any more (a comp switch, a clear); the
            // frame is still on disk and will be asked for again if wanted.
            continue;
        };
        // A share stays in memory too, unless the card draws from that memory:
        // when the comp is bigger than the VRAM budget, the next pass over this
        // frame otherwise read the same file again, every pass, for ever, and
        // the IO thread's rate became the playback rate.
        let bytes = std::sync::Arc::new(frame.bytes);
        let file = || {
            crate::framecache::put_loaded(
                frame.hash,
                frame.width,
                frame.height,
                frame.bgra,
                DISK_PROMOTION_COST_MS,
                want.provenance,
                bytes.clone(),
            );
        };
        let kept_below = !state.renderer.unified_memory();
        if kept_below {
            file();
        }
        let promoted = state
            .renderer
            .upload_frame_texture(lumit_render::headless::Promotion {
                key: frame.hash,
                bgra: frame.bgra,
                width: frame.width,
                height: frame.height,
                bytes: &bytes,
                // Dear enough to hold on to: a frame that reached disk was worth
                // reading back, and re-rendering it is what this saved.
                cost_ms: DISK_PROMOTION_COST_MS,
                provenance: want.provenance,
                kept_below,
            });
        if promoted.is_none() && !kept_below {
            file();
        }
        if promoted.is_some() {
            state.fill_exhausted = false;
            mark_banked(
                state.published_bar,
                &mut state.bar_strip,
                &mut state.bar_dirty,
                want.provenance.comp,
                want.provenance.frame,
                want.provenance.scale_q,
            );
        }
    }
}

/// The recompute cost a promoted frame is credited with. It is not measured —
/// the render that made it happened in another session, possibly on another day
/// — so it is stated: a frame that earned its way to disk is dear enough that
/// the store should not throw it out ahead of a trivial one.
const DISK_PROMOTION_COST_MS: u32 = 16;

/// How many coming frames' disk copies are asked for before the first render
/// turn of a run (`start_playback`). Sized past the deepest ring (16) with
/// room over for the IO thread to be mid-queue; each ask is one message, so
/// over-asking costs a few reads at worst, never a stall.
pub(super) const DISK_PRE_ASK: u64 = 32;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
