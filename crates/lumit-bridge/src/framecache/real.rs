use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use lumit_budget::Tier;
use lumit_render::headless::HeadlessRenderer;
use web_time::Instant;

#[cfg(windows)]
mod others;

const EVERY: Duration = Duration::from_millis(20);
const HOLD: Duration = Duration::from_secs(10);
const GIVE_BACK_EVERY: Duration = Duration::from_secs(1);
const CARD_MARGIN: u64 = 160 << 20;

#[derive(Default)]
struct Held {
    value: u64,
    at: Option<Instant>,
}

impl Held {
    fn follow(&mut self, now_value: u64, now: Instant) -> u64 {
        if now_value >= self.value || self.at.is_none_or(|at| now.duration_since(at) > HOLD) {
            self.value = now_value;
            self.at = Some(now);
        }
        self.value
    }
}

struct Real {
    last: Option<Instant>,
    ram: Held,
    vram: Held,
    yields: u64,
}

pub(crate) static FLOOR: AtomicU64 = AtomicU64::new(0);

static REAL: Mutex<Real> = Mutex::new(Real {
    last: None,
    ram: Held { value: 0, at: None },
    vram: Held { value: 0, at: None },
    yields: 0,
});

pub(crate) fn note_floor() {
    let _ = FLOOR.compare_exchange(
        0,
        private_bytes().max(footprint()),
        Ordering::Relaxed,
        Ordering::Relaxed,
    );
}

pub(crate) fn follow(renderer: &mut HeadlessRenderer) {
    let now = Instant::now();
    let gave_way = {
        let mut real = REAL.lock().unwrap_or_else(|p| p.into_inner());
        let yields = renderer.frames_yielded();
        if real.yields == yields && real.last.is_some_and(|at| now.duration_since(at) < EVERY) {
            return;
        }
        real.last = Some(now);
        std::mem::replace(&mut real.yields, yields) != yields
    };
    let private = private_bytes();
    if private == 0 {
        let wanted = renderer.given_way();
        if wanted > 0 {
            shed_card(renderer, wanted);
        }
        give_back(renderer, now);
        return;
    }
    let card = card_usage().map(|(local, shared)| {
        if renderer.unified_memory() {
            (
                local.0.saturating_add(shared.0),
                local.1.saturating_add(shared.1),
            )
        } else {
            local
        }
    });
    let outside = {
        let mut real = REAL.lock().unwrap_or_else(|p| p.into_inner());
        let host = private
            .saturating_sub(card.map_or(0, |c| c.0))
            .saturating_sub(FLOOR.load(Ordering::Relaxed));
        let ledger = renderer.ledger();
        let ram = real.ram.follow(
            host.saturating_sub(ledger.used(Tier::Ram) + ledger.others(Tier::Ram)),
            now,
        );
        let vram = card.map(|(card, room)| {
            real.vram.follow(
                card.saturating_sub(ledger.used(Tier::Vram) + ledger.others(Tier::Vram))
                    + renderer.frame_excess(),
                now,
            ) + ledger.budget(Tier::Vram).saturating_sub(room)
        });
        let ours = match card {
            Some((card, _)) if renderer.unified_memory() => host.saturating_add(card),
            _ => host,
        };
        (ram, vram, ours)
    };
    let ledger = std::sync::Arc::clone(renderer.ledger());
    let settle = |tier: Tier, outside: u64| {
        let budget = ledger.budget(tier);
        let margin = match tier {
            Tier::Vram => (budget / 32).max(CARD_MARGIN),
            Tier::Ram => budget / 32,
        };
        ledger.set_outside(tier, outside.saturating_add(margin));
        let held = ledger.held(tier);
        (held > budget.saturating_mul(9) / 10)
            .then(|| held.saturating_sub(budget.saturating_mul(85) / 100))
    };
    let short = os_short(ledger.budget(Tier::Ram), outside.2);
    if let Some(mut owed) = settle(Tier::Ram, outside.0.saturating_add(short)) {
        owed = owed.saturating_sub(super::account::shed(owed));
        if owed > 0 {
            renderer.shed_ram();
        }
    }
    let owed = outside.1.and_then(|outside| settle(Tier::Vram, outside));
    let wanted = renderer.given_way();
    if let Some(owed) = owed.max((wanted > 0).then_some(wanted)) {
        shed_card(renderer, owed);
    }
    if gave_way {
        REAL.lock().unwrap_or_else(|p| p.into_inner()).vram.at = None;
    }
}

fn give_back(renderer: &mut HeadlessRenderer, now: Instant) {
    static CHECKED: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut checked = CHECKED.lock().unwrap_or_else(|p| p.into_inner());
        if checked.is_some_and(|at| now.duration_since(at) < GIVE_BACK_EVERY) {
            return;
        }
        *checked = Some(now);
    }
    let held = footprint();
    if held > 0 {
        keep_within(renderer, held, crate::api::system::memory_critical(), now);
    }
}

fn keep_within(renderer: &mut HeadlessRenderer, held: u64, critical: bool, now: Instant) {
    let ledger = std::sync::Arc::clone(renderer.ledger());
    let tiers: &[Tier] = if renderer.unified_memory() {
        &[Tier::Ram, Tier::Vram]
    } else {
        &[Tier::Ram]
    };
    let limit = tiers
        .iter()
        .fold(FLOOR.load(Ordering::Relaxed), |sum, tier| {
            sum.saturating_add(ledger.budget(*tier))
        });
    let most = {
        let mut real = REAL.lock().unwrap_or_else(|p| p.into_inner());
        real.ram.follow(held, now)
    };
    let over = held.saturating_sub(limit);
    let mut owed = over.saturating_sub(super::account::shed(over));
    if owed > 0 {
        owed = owed.saturating_sub(renderer.shed_ram());
    }
    if tiers.contains(&Tier::Vram) {
        let frames = renderer.frame_texture_stats().0 as u64;
        let owed = if critical { owed.max(frames / 2) } else { owed };
        if owed > 0 && frames > 0 {
            shed_card(renderer, owed.min(frames));
        }
    }
    let room = if critical {
        0
    } else {
        limit.saturating_sub(most)
    };
    for tier in tiers {
        ledger.leave_caches(*tier, room);
    }
}

fn footprint() -> u64 {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: a zeroed struct of the flavour asked for, for this process;
        // the result is checked before it is read.
        unsafe {
            let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
            let asked = libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V4,
                std::ptr::from_mut(&mut usage).cast(),
            );
            if asked == 0 {
                return usage.ri_phys_footprint;
            }
        }
        0
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

fn shed_card(renderer: &mut HeadlessRenderer, owed: u64) {
    let owed = owed.saturating_sub(crate::render::make_room());
    if owed > 0 {
        renderer.shed_vram(owed);
    }
}

fn os_short(budget: u64, host: u64) -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
            ..Default::default()
        };
        // SAFETY: a correctly sized, zeroed MEMORYSTATUSEX with its length
        // set, which is the whole of the call's contract.
        if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() {
            return 0;
        }
        let floor = (status.ullTotalPageFile / 16).max(1 << 30);
        let room = host.saturating_add(status.ullAvailPhys);
        floor
            .saturating_sub(status.ullAvailPageFile)
            .max(budget.saturating_sub(room))
    }
    #[cfg(not(windows))]
    {
        let _ = (budget, host);
        0
    }
}

pub(crate) fn private_bytes() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap_or(0),
            ..Default::default()
        };
        // SAFETY: `counters` is a correctly sized, zeroed struct with its `cb`
        // set, read through the smaller struct's pointer as the call takes it,
        // and the pseudo-handle needs no closing. The result is checked first.
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            )
        };
        if ok.is_ok() {
            return counters.PrivateUsage as u64;
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(windows)]
struct VideoMemoryAdapter {
    adapter: windows::Win32::Graphics::Dxgi::IDXGIAdapter3,
    luid: (i32, u32),
    dedicated: u64,
}

#[cfg(windows)]
impl VideoMemoryAdapter {
    fn open() -> Option<Self> {
        use windows::core::Interface;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

        let ids = lumit_gpu::adapter_ids()?;
        // SAFETY: plain COM creation and enumeration; every result is
        // checked before it is read, and enumeration stops at the first
        // index DXGI refuses.
        unsafe {
            let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
            let mut index = 0;
            while let Ok(adapter) = factory.EnumAdapters1(index) {
                index += 1;
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if (desc.VendorId, desc.DeviceId) == ids {
                    return Some(Self {
                        adapter: adapter.cast().ok()?,
                        luid: (desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart),
                        dedicated: desc.DedicatedVideoMemory as u64,
                    });
                }
            }
        }
        None
    }

    fn usage(&self) -> Option<((u64, u64), (u64, u64))> {
        use windows::Win32::Graphics::Dxgi::{
            DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
            DXGI_QUERY_VIDEO_MEMORY_INFO,
        };
        let adapter = &self.adapter;
        let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut shared = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: the adapter is a live interface this thread holds, and
        // each out value is a zeroed struct of the type the call writes.
        unsafe {
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
                .ok()?;
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut shared)
                .ok()?;
        }
        let others = others::card_used_by_all(self.luid)
            .map_or(0, |all| all.saturating_sub(local.CurrentUsage));
        let dedicated = self.dedicated;
        let room = if super::gpu::unified() {
            dedicated.max(local.Budget)
        } else {
            dedicated
        }
        .saturating_sub(others);
        Some((
            (local.CurrentUsage, local.Budget.min(room)),
            (shared.CurrentUsage, shared.Budget),
        ))
    }
}

pub(crate) fn card_usage() -> Option<((u64, u64), (u64, u64))> {
    #[cfg(windows)]
    {
        use std::sync::Arc;
        static CARD: Mutex<Option<Arc<VideoMemoryAdapter>>> = Mutex::new(None);
        let held = || CARD.lock().unwrap_or_else(|p| p.into_inner());
        let current = held().clone();
        let card = match current {
            Some(card) => card,
            None => {
                let opened = Arc::new(VideoMemoryAdapter::open()?);
                let mut cache = held();
                cache.get_or_insert_with(|| opened.clone()).clone()
            }
        };
        let usage = card.usage();
        if usage.is_none() {
            let mut cache = held();
            if cache.as_ref().is_some_and(|old| Arc::ptr_eq(old, &card)) {
                *cache = None;
            }
        }
        usage
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn the_process_and_card_figures_read() {
        let _cache = crate::framecache::test_guard();
        assert!(super::private_bytes() > 0);
        let _ = super::card_usage();
        let _ = super::os_short(1 << 30, 0);
    }
}

#[cfg(all(test, target_os = "macos"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod mac_tests {
    use super::*;
    use lumit_render::headless::{FrameProvenance, Promotion};

    const PICTURE: u64 = 64 * 32 * 4;

    fn show(renderer: &mut HeadlessRenderer, frame: u64) {
        let shown = renderer.upload_frame_texture(Promotion {
            key: u128::from(frame),
            bgra: false,
            width: 64,
            height: 32,
            bytes: &[7; PICTURE as usize],
            cost_ms: 1,
            provenance: FrameProvenance {
                comp: uuid::Uuid::nil(),
                frame,
                scale_q: 0,
                quality: lumit_render::plan::Quality::default(),
            },
            kept_below: true,
        });
        assert!(shown.is_some());
    }

    #[test]
    fn a_mac_at_its_share_of_memory_stops_keeping_more_pictures() {
        const EIGHT_GB: u64 = 8 << 30;
        let _cache = crate::framecache::test_guard();
        assert!(footprint() > 0);
        let Ok(mut renderer) = HeadlessRenderer::new() else {
            return;
        };
        if !renderer.unified_memory() {
            return;
        }
        crate::framecache::clear();
        let (vram, ram) = lumit_budget::budgets_for(0, EIGHT_GB, true);
        renderer.set_memory_budgets(vram, ram);
        renderer.ledger().join_process();
        let limit = vram + ram + FLOOR.load(Ordering::Relaxed);
        let kept = |renderer: &HeadlessRenderer| renderer.frame_texture_stats().2;
        let mut now = Instant::now() + 2 * HOLD;

        for frame in 0..16 {
            show(&mut renderer, frame);
        }
        keep_within(&mut renderer, limit / 2, false, now);
        assert_eq!(kept(&renderer), 16);

        keep_within(&mut renderer, limit + 2 * PICTURE, false, now);
        let left = kept(&renderer);
        assert!((1..16).contains(&left), "{left} pictures left");
        let held = renderer.ledger().used(Tier::Vram);
        for second in 0..8 {
            now += GIVE_BACK_EVERY;
            show(&mut renderer, 100 + second);
            keep_within(&mut renderer, limit, false, now);
            let more = renderer.ledger().used(Tier::Vram).saturating_sub(held);
            assert!(more < 2 * PICTURE, "{more} bytes more after {second} s");
        }

        now += 2 * HOLD;
        keep_within(&mut renderer, limit / 2, false, now);
        let left = kept(&renderer);
        for frame in 200..204 {
            show(&mut renderer, frame);
        }
        assert_eq!(kept(&renderer), left + 4);

        keep_within(&mut renderer, limit / 2, true, now);
        assert!(kept(&renderer) <= left.div_ceil(2) + 2);
        for tier in [Tier::Ram, Tier::Vram] {
            renderer.ledger().leave_caches(tier, u64::MAX);
        }
    }
}
