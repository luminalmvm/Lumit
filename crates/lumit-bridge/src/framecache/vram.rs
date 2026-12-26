use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

static BUDGET: AtomicUsize = AtomicUsize::new(lumit_render::headless::DEFAULT_VRAM_CACHE_BYTES);

static CLEARS: AtomicU64 = AtomicU64::new(0);
static USED: AtomicU64 = AtomicU64::new(0);
static ENTRIES: AtomicU64 = AtomicU64::new(0);

static APPLIED: AtomicUsize = AtomicUsize::new(lumit_render::headless::DEFAULT_VRAM_CACHE_BYTES);

pub(crate) fn publish_applied(bytes: usize) {
    APPLIED.store(bytes, Ordering::Relaxed);
}

pub(crate) fn applied() -> usize {
    APPLIED.load(Ordering::Relaxed)
}

pub(crate) fn set_budget(bytes: usize) {
    CHOSEN.store(true, Ordering::Relaxed);
    BUDGET.store(bytes, Ordering::Relaxed);
}

static CHOSEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn size_to_machine(bytes: usize) {
    if !CHOSEN.load(Ordering::Relaxed) {
        let budget = if bytes == 0 {
            lumit_render::headless::DEFAULT_VRAM_CACHE_BYTES
        } else {
            bytes
        };
        BUDGET.store(budget, Ordering::Relaxed);
    }
}

pub(crate) fn budget() -> usize {
    BUDGET.load(Ordering::Relaxed)
}

pub(crate) fn request_clear() {
    CLEARS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn clears() -> u64 {
    CLEARS.load(Ordering::Relaxed)
}

pub(crate) fn publish(used: u64, entries: u64) {
    USED.store(used, Ordering::Relaxed);
    ENTRIES.store(entries, Ordering::Relaxed);
}

pub(crate) fn stats() -> (u64, u64) {
    (
        USED.load(Ordering::Relaxed),
        ENTRIES.load(Ordering::Relaxed),
    )
}

use lumit_render::{headless::HeadlessRenderer, profile::viewer as frame_trace};
#[cfg(all(windows, feature = "desktop-vulkan"))]
mod windows_usage;

#[derive(Default)]
pub(crate) struct CardCache {
    pub(crate) applied: Option<(usize, usize)>,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pressure: CardPressure,
}

impl CardCache {
    pub(crate) fn sync(
        &mut self,
        renderer: &mut HeadlessRenderer,
        playback: Option<crate::api::composition::BridgePlaybackMode>,
        since_request: std::time::Duration,
        disk_enabled: bool,
    ) -> bool {
        use crate::api::composition::BridgePlaybackMode;
        let playing = playback.is_some();
        let ceiling = if renderer.refuses_frames_over_budget() {
            usize::try_from(renderer.governor().vram.budget / 2).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        let request = if crate::framecache::preview_enabled() {
            budget().min(ceiling)
        } else {
            0
        };
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let budget = {
            let active = playing || since_request < CardPressure::SETTLE;
            self.pressure.limit(renderer, request, active)
        };
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        let budget = {
            let _ = (playing, since_request);
            request
        };
        let frames = budget - budget / 4;
        // Effects and nested comps keep their share while playing, unless the
        // card is short.
        let every_frame = playback == Some(BridgePlaybackMode::EveryFrame);
        let intermediates = if every_frame && self.short_of_card() {
            0
        } else {
            budget / 4
        };
        let ram = !disk_enabled
            && !cfg!(target_arch = "wasm32")
            && !renderer.unified_memory()
            && request > 0
            && super::stats().1 > 0;
        if self.applied == Some((frames, intermediates)) && renderer.ram_preview() == ram {
            return false;
        }
        renderer.set_preview_slots(ram.then_some(usize::MAX));
        renderer.set_effect_cache_budget(intermediates);
        renderer.set_frame_texture_budget(frames);
        self.applied = Some((frames, intermediates));
        let applied = renderer.frame_texture_stats().1 + renderer.effect_cache_stats().0 .1;
        publish_applied(applied);
        frame_trace::mark(
            "cache_limit",
            request as u64,
            applied as u64,
            renderer.frame_texture_stats().0 as u64,
        );
        true
    }

    fn short_of_card(&self) -> bool {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        return self.pressure.cap.is_some();
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        false
    }

    pub(crate) fn pause_fill(&self) -> bool {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        return self.pressure.paused;
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        false
    }
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
#[derive(Default)]
struct CardPressure {
    #[cfg(windows)]
    usage: Option<windows_usage::Usage>,
    sampled: Option<web_time::Instant>,
    clear: Option<web_time::Instant>,
    cap: Option<usize>,
    paused: bool,
    reserve: u64,
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
impl CardPressure {
    const SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

    fn reserve(&mut self, renderer: &HeadlessRenderer, bytes: u64) {
        if self.reserve != bytes {
            renderer.set_transient_reserve(bytes);
            self.reserve = bytes;
            frame_trace::mark("transient_reserve", bytes, 0, 0);
        }
    }

    fn limit(&mut self, renderer: &HeadlessRenderer, requested: usize, active: bool) -> usize {
        use std::time::Duration;
        if !active {
            self.reserve(renderer, 0);
        }
        if !active && requested == 0 {
            self.paused = false;
            self.sampled = None;
            return 0;
        }
        let now = web_time::Instant::now();
        if self
            .sampled
            .is_some_and(|at| now.duration_since(at) < Duration::from_millis(100))
        {
            return requested.min(self.cap.unwrap_or(usize::MAX));
        }
        self.sampled = Some(now);
        let Some(card) = renderer.card_memory() else {
            self.reserve(renderer, 0);
            return requested;
        };
        #[cfg(windows)]
        let free = card.adapter.map_or(card.free, |adapter| {
            let used = self
                .usage
                .get_or_insert_with(|| windows_usage::Usage::start(adapter))
                .bytes();
            card.free.min(card.capacity.saturating_sub(used))
        });
        #[cfg(target_os = "linux")]
        let free = card.free;
        let held = renderer.frame_texture_stats().0 + renderer.effect_cache_stats().0 .0;
        frame_trace::mark("card_memory", card.capacity, free, held as u64);
        if active {
            let vram = renderer.governor().vram;
            frame_trace::mark("card_budget", vram.budget, vram.used, vram.denials);
            let allowance = (card.capacity / 12).min(vram.budget / 4).min(1 << 30);
            if free < card.capacity / 8 || vram.pressure.should_trim() || self.reserve > allowance {
                self.reserve(renderer, 0);
            } else if free >= card.capacity / 8 + allowance
                && vram.budget.saturating_sub(vram.used) >= allowance
            {
                self.reserve(renderer, allowance);
            }
        }
        if requested == 0 {
            self.paused = false;
            return 0;
        }
        let available = lumit_budget::preview_cache_limit(card.capacity, free, held as u64);
        let limit = usize::try_from(available).unwrap_or(usize::MAX);
        let current = self.cap.unwrap_or(usize::MAX);
        if limit < current.min(requested) {
            self.cap = Some(limit);
            self.clear = None;
        }
        if free < card.capacity / 10 {
            self.paused = true;
            self.clear = None;
        } else if self.cap.is_some() || self.paused {
            let since = *self.clear.get_or_insert(now);
            if now.duration_since(since) >= Self::SETTLE {
                self.cap = (limit < requested).then_some(limit);
                self.clear = None;
                self.paused = false;
            }
        }
        requested.min(self.cap.unwrap_or(usize::MAX))
    }
}
