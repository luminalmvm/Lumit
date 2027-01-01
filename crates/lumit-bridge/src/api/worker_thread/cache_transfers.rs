use super::*;

#[frb(ignore)]
impl WorkerState {
    pub(super) fn caches_idle(&self) -> bool {
        (self.fill_exhausted || self.fill_rests())
            && self.ahead_done
            && (self.backup_exhausted || self.last_request.elapsed() < idle::BACKUP_LULL)
            && self.disk_wanted.is_empty()
    }

    pub(super) fn fill_rests(&self) -> bool {
        self.card_cache.pause_fill()
            || self.keeps_nothing()
            || crate::turns::power_saver()
            || crate::api::export::forecast::sampling()
            || (cfg!(target_arch = "wasm32") && crate::export::export_running())
    }

    pub(super) fn keeps_nothing(&self) -> bool {
        let ledger = self.renderer.ledger();
        let (on_card, in_memory) = (
            self.renderer.frame_texture_stats().2,
            crate::framecache::stats().2,
        );
        on_card.max(in_memory) <= 1
            && [lumit_budget::Tier::Ram, lumit_budget::Tier::Vram]
                .iter()
                .all(|tier| ledger.spare(*tier) == 0)
    }
}

#[frb(ignore)]
pub(super) fn drain_demotions(state: &mut WorkerState) {
    if !crate::framecache::preview_enabled() {
        state.unparked.clear();
        drop(state.renderer.poll_demotions());
        return;
    }
    let ram = state.renderer.ram_preview();
    let view = state.view_id();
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
        let bytes = std::sync::Arc::new(std::mem::take(&mut demoted.bytes));
        let waiting = Unparked {
            key: demoted.key,
            width: demoted.width,
            height: demoted.height,
            bgra: demoted.bgra,
            bytes: bytes.clone(),
            cost_ms: demoted.cost_ms,
            scale_q: demoted.provenance.scale_q,
        };
        let replaced = state.names.replaced(view, &demoted.provenance, demoted.key);
        let parked = !replaced
            && !state.disk.contains(waiting.key)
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
        if !filed && !replaced {
            if state.unparked.len() >= MAX_UNPARKED {
                state.unparked.pop_front();
            }
            state.unparked.push_back(waiting);
        }
        let on_disk = filed && state.disk_sent.location.1.is_some();
        if ram || !(demoted.still_on_card && on_disk) {
            crate::framecache::put_demoted(demoted.key, &demoted, bytes);
        }
    }
}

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

const MAX_UNPARKED: usize = 32;

#[frb(ignore)]
pub(super) fn collect_disk_loads(state: &mut WorkerState) {
    if !crate::framecache::preview_enabled() {
        state.disk_wanted.clear();
        while state.disk.poll().is_some() {}
        return;
    }
    let present_due = state.playback.as_ref().is_some_and(|playback| {
        matches!(playback.mode, BridgePlaybackMode::Adaptive)
            && playback.pre_rolled
            && playback.ring.front().is_some_and(|(frame, _)| {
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
    for _ in 0..most {
        let Some((key, result)) = state.disk.poll() else {
            break;
        };
        let Some(want) = state.disk_wanted.remove(&key) else {
            continue;
        };
        if let Some(playback) = &mut state.playback {
            playback.pressure.arrived = Some(key);
        }
        let Some(frame) = result else {
            continue;
        };
        if state.renderer.has_frame_texture(key, frame.bgra) {
            continue;
        }
        if frame_trace::enabled() {
            frame_trace::mark(
                "disk_arrival",
                frame.bytes.len() as u64,
                want.asked.elapsed().as_micros() as u64,
                want.provenance.frame,
            );
        }
        let bytes = std::sync::Arc::new(frame.bytes);
        let file = || {
            crate::framecache::put_loaded(
                key,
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
            .stage_frame_texture(lumit_render::headless::Promotion {
                key,
                bgra: frame.bgra,
                width: frame.width,
                height: frame.height,
                bytes: &bytes,
                cost_ms: DISK_PROMOTION_COST_MS,
                provenance: want.provenance,
                kept_below,
            });
        if !promoted && !kept_below {
            file();
        }
        if promoted || crate::framecache::contains(key) {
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

const DISK_PROMOTION_COST_MS: u32 = 16;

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
        return false;
    }
    if let Some(held) = crate::framecache::held(key) {
        if held.bgra == bgra {
            if card_backed_up(renderer) {
                return false;
            }
            return renderer.stage_frame_texture(lumit_render::headless::Promotion {
                key,
                bgra,
                width: held.width,
                height: held.height,
                bytes: &held.bytes,
                cost_ms: held.cost_ms,
                provenance,
                kept_below: true,
            });
        }
    }
    request_disk(disk, disk_wanted, key, provenance, bgra);
    false
}

#[frb(ignore)]
pub(super) fn request_disk(
    disk: &lumit_render::diskio::DiskIo,
    pending: &mut std::collections::HashMap<u128, DiskWant>,
    key: u128,
    provenance: lumit_render::headless::FrameProvenance,
    bgra: bool,
) {
    if pending.len() < lumit_render::diskio::MAX_PENDING_READS
        && !pending.contains_key(&key)
        && !crate::framecache::contains(key)
        && disk.request(key, bgra)
    {
        pending.insert(
            key,
            DiskWant {
                provenance,
                asked: web_time::Instant::now(),
            },
        );
    }
}

#[frb(ignore)]
pub(super) fn card_backed_up(renderer: &lumit_render::headless::HeadlessRenderer) -> bool {
    let (used, _, entries) = renderer.frame_texture_stats();
    let one = used.checked_div(entries).unwrap_or(0);
    !renderer.frame_texture_fits(one) && renderer.demotions_saturated()
}
