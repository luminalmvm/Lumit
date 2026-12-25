use crate::GpuContext;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

const MOST_SHARED: u64 = if cfg!(target_os = "macos") {
    1 << 16
} else {
    1 << 15
};
const MOST_DISCRETE: u64 = 1 << 18;
const TARGET: f32 = 0.05;
const LONGEST: f32 = 0.4;
const GROWTH: u64 = 4;
const THICKEST: f32 = 64.0;
const UNEVEN: f32 = 8.0;
const FADES: f32 = 0.8;
const TRIAL: u32 = 8;
const TRIAL_SECONDS: [f64; 2] = [0.05, 30.0];
const SLACK: f64 = 2e-4;

static TRUST: Mutex<Trust> = Mutex::new(Trust::NEW);

#[derive(Clone, Copy, Default)]
struct Known {
    each: f32,
    peak: f32,
    least: f32,
    room: u64,
}

impl Known {
    fn most(&self, patchy: bool) -> u64 {
        let likely = if patchy && self.peak < UNEVEN * self.least {
            THICKEST * self.least
        } else {
            self.peak
        };
        if likely <= 0.0 {
            return u64::MAX;
        }
        ((LONGEST / likely) as u64).max(1)
    }
}

pub(crate) struct Pace {
    known: Mutex<Known>,
    first: u64,
    patchy: bool,
}

impl Pace {
    pub(crate) fn starting_at(first: u64) -> Self {
        Self {
            known: Mutex::default(),
            first,
            patchy: false,
        }
    }

    pub(crate) fn patchy(first: u64) -> Self {
        Self {
            patchy: true,
            ..Self::starting_at(first)
        }
    }

    fn known(&self) -> Known {
        *self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn units(&self) -> u64 {
        let known = self.known();
        if known.each > 0.0 {
            ((TARGET / known.each) as u64)
                .clamp(1, known.most(self.patchy))
                .min(known.room)
        } else {
            self.first
        }
    }

    pub(crate) fn each(&self, shared: bool, marches: u64) -> u64 {
        (self.units().min(most_at_once(shared)) / marches.max(1)).max(256)
    }

    pub(crate) fn run(&self) -> Run<'_> {
        let known = self.known();
        Run {
            pace: self,
            next: self.units(),
            known: Known {
                each: 0.0,
                peak: known.peak * FADES,
                least: known.least,
                room: 0,
            },
            fresh: known.each <= 0.0,
            clock: OnceCell::new(),
        }
    }
}

pub(crate) struct Run<'a> {
    pace: &'a Pace,
    next: u64,
    known: Known,
    fresh: bool,
    clock: OnceCell<Option<Clock>>,
}

impl Run<'_> {
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    pub(crate) fn timed(&mut self, ctx: &GpuContext, units: u64, draw: impl FnOnce()) {
        ctx.flush();
        let _ = ctx.device.poll(wgpu::Maintain::Wait);
        let clock = self.clock.get_or_init(|| Clock::new(ctx)).as_ref();
        let began = now();
        if let Some(clock) = clock {
            clock.begin(ctx);
        }
        draw();
        if let Some(clock) = clock {
            clock.end(ctx);
        }
        ctx.flush();
        if let Some(clock) = clock {
            clock.ask();
        }
        let _ = ctx.device.poll(wgpu::Maintain::Wait);
        let back = now();
        let drawn = clock.and_then(|clock| trust().weigh(clock.read(), [began, back]));
        self.took(units, drawn, (back - began) as f32);
    }

    fn took(&mut self, units: u64, drawn: Option<f32>, waited: f32) {
        let units = units.max(1);
        let seconds = drawn
            .filter(|drawn| *drawn > 0.0 && *drawn <= waited)
            .unwrap_or(waited);
        let room = ((units as f32 * LONGEST / waited.max(1e-6)) as u64).max(1);
        self.known.room = self.known.room.max(room);
        let each = seconds.max(1e-6) / units as f32;
        self.known.each = self.known.each.max(each);
        if !std::mem::take(&mut self.fresh) {
            self.known.peak = self.known.peak.max(each);
        }
        self.known.least = if self.known.least > 0.0 {
            self.known.least.min(each)
        } else {
            each
        };
        self.next = ((TARGET / each) as u64)
            .clamp(1, units.saturating_mul(GROWTH))
            .min(self.known.most(self.pace.patchy))
            .min(room);
        *self
            .pace
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = self.known;
    }
}

struct Clock {
    set: RefCell<wgpu::QuerySet>,
    slot: Cell<u32>,
    ended: Cell<u64>,
    marks: wgpu::Buffer,
    seen: wgpu::Buffer,
    ready: Arc<AtomicBool>,
    tick: f64,
}

impl Clock {
    const BYTES: u64 = 16;
    const SLOTS: u32 = 256;

    fn slots(ctx: &GpuContext) -> wgpu::QuerySet {
        ctx.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pace"),
            ty: wgpu::QueryType::Timestamp,
            count: Self::SLOTS,
        })
    }

    fn new(ctx: &GpuContext) -> Option<Self> {
        let wanted = wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if trust().broken || !ctx.device.features().contains(wanted) {
            return None;
        }
        let buffer = |usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("pace"),
                size: Self::BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            set: RefCell::new(Self::slots(ctx)),
            slot: Cell::new(0),
            ended: Cell::new(0),
            marks: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            seen: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
            ready: Arc::default(),
            tick: f64::from(ctx.queue.get_timestamp_period()) * 1e-9,
        })
    }

    fn begin(&self, ctx: &GpuContext) {
        if self.slot.get() >= Self::SLOTS {
            self.set.replace(Self::slots(ctx));
            self.slot.set(0);
        }
        let mut encoder = ctx.encoder("pace");
        encoder.write_timestamp(&self.set.borrow(), self.slot.get());
    }

    fn end(&self, ctx: &GpuContext) {
        let (set, first) = (self.set.borrow(), self.slot.get());
        let mut encoder = ctx.encoder("pace");
        encoder.write_timestamp(&set, first + 1);
        encoder.resolve_query_set(&set, first..first + 2, &self.marks, 0);
        encoder.copy_buffer_to_buffer(&self.marks, 0, &self.seen, 0, Self::BYTES);
        self.slot.set(first + 2);
    }

    fn ask(&self) {
        let ready = Arc::clone(&self.ready);
        self.seen
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |got| {
                ready.store(got.is_ok(), Ordering::Release);
            });
    }

    fn read(&self) -> Option<[f64; 2]> {
        if !self.ready.swap(false, Ordering::AcqRel) {
            return None;
        }
        let marks: [u64; 2] = {
            let seen = self.seen.slice(..).get_mapped_range();
            bytemuck::pod_read_unaligned(&seen)
        };
        self.seen.unmap();
        let last = self.ended.replace(self.ended.get().max(marks[1]));
        in_order(marks, last).then(|| marks.map(|mark| mark as f64 * self.tick))
    }
}

struct Trust {
    broken: bool,
    earned: bool,
    tried: u32,
    first: Option<[f64; 2]>,
}

impl Trust {
    const NEW: Self = Self {
        broken: false,
        earned: false,
        tried: 0,
        first: None,
    };

    fn weigh(&mut self, card: Option<[f64; 2]>, wait: [f64; 2]) -> Option<f32> {
        let drawn = card.map(|[began, ended]| ended - began);
        let waited = wait[1] - wait[0];
        self.broken |= drawn.is_none_or(|drawn| drawn > waited * 1.02 + SLACK);
        let (false, Some([began, ended])) = (self.broken, card) else {
            return None;
        };
        if self.earned {
            return drawn.map(|drawn| drawn as f32);
        }
        let first = *self.first.get_or_insert([began, wait[0]]);
        let (on_card, here) = (ended - first[0], wait[1] - first[1]);
        self.tried += 1;
        if self.tried >= TRIAL && here >= TRIAL_SECONDS[0] {
            let too_fast = on_card > here * 1.02 + SLACK;
            self.earned = !too_fast && on_card >= here * 0.75;
            self.broken = too_fast || (!self.earned && here > TRIAL_SECONDS[1]);
        }
        None
    }
}

fn now() -> f64 {
    static START: OnceLock<web_time::Instant> = OnceLock::new();
    START
        .get_or_init(web_time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

fn trust() -> std::sync::MutexGuard<'static, Trust> {
    TRUST.lock().unwrap_or_else(PoisonError::into_inner)
}

fn in_order([began, ended]: [u64; 2], last: u64) -> bool {
    began >= last && ended >= began
}

fn most_at_once(shared: bool) -> u64 {
    if shared {
        MOST_SHARED
    } else {
        MOST_DISCRETE
    }
}

pub(crate) fn sent(size: (u32, u32), shared: bool, marches: u64) -> Vec<[u32; 4]> {
    tiles(size, (most_at_once(shared) / marches.max(1)).max(256))
}

pub(crate) fn tiles((w, h): (u32, u32), each: u64) -> Vec<[u32; 4]> {
    if u64::from(w) * u64::from(h) <= each {
        return vec![[0, 0, w, h]];
    }
    let side = ((each as f64).sqrt() as u32).max(16);
    let wide = (each / u64::from(side.min(h))).max(16).min(u64::from(w)) as u32;
    (0..h)
        .step_by(side as usize)
        .flat_map(|y| {
            (0..w)
                .step_by(wide as usize)
                .map(move |x| [x, y, wide.min(w - x), side.min(h - y)])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_card_gets_small_jobs_and_a_quick_one_never_jumps() {
        let pace = Pace::starting_at(100);
        let mut run = pace.run();
        assert_eq!(run.next(), 100);
        run.took(100, None, 0.001);
        assert_eq!(run.next(), 400);
        run.took(400, None, 1.0);
        assert!(run.next() <= 20);
        assert!(pace.units() <= 20);
    }

    #[test]
    fn waiting_for_a_busy_processor_keeps_jobs_big() {
        let after = |clock: bool| {
            let pace = Pace::patchy(1 << 12);
            let mut run = pace.run();
            for k in 0..40 {
                let drawn = run.next() as f32 * if k % 2 == 0 { 1e-7 } else { 1e-6 };
                run.took(run.next(), clock.then_some(drawn), drawn + 0.13);
            }
            run.next()
        };
        assert!(after(true) >= 1 << 15, "{}", after(true));
        assert!(after(false) < 1 << 8, "{}", after(false));
    }

    #[test]
    fn a_card_with_a_broken_clock_never_gets_an_endless_job() {
        for broken in [0.0, 1e-9, f32::NAN, f32::MAX] {
            let pace = Pace::starting_at(16);
            for _ in 0..5 {
                let mut run = pace.run();
                for _ in 0..60 {
                    let waited = run.next() as f32 * 1e-6;
                    assert!(waited < 0.5, "{broken} {waited}");
                    run.took(run.next(), Some(broken), waited);
                }
            }
        }
    }

    #[test]
    fn a_reading_left_from_the_job_before_is_not_used() {
        assert!(in_order([100, 150], 0));
        assert!(in_order([160, 400], 150));
        assert!(!in_order([100, 150], 150));
        assert!(!in_order([9, 3], 0));
    }

    fn weighed(jobs: u32, waiting: f64, rate: f64, lag: usize) -> (Trust, Option<f32>) {
        let (mut trust, mut at, mut got, mut past) = (Trust::NEW, 5.0, None, Vec::new());
        for k in 0..jobs {
            let drawn = [0.004, 0.03, 0.01][k as usize % 3];
            let began = at + waiting / 2.0;
            past.push([900.0 + began * rate, 900.0 + (began + drawn) * rate]);
            let card = past[past.len().saturating_sub(1 + lag)];
            got = trust.weigh(Some(card), [at, at + drawn + waiting]);
            at += drawn + waiting;
        }
        (trust, got)
    }

    #[test]
    fn a_card_clock_is_used_once_it_keeps_time_with_ours() {
        assert_eq!(weighed(TRIAL - 1, 0.001, 1.0, 0).1, None);
        for waiting in [0.0, 0.001, 0.13, 2.0] {
            let (trust, got) = weighed(20, waiting, 1.0, 0);
            assert!(trust.earned && !trust.broken, "{waiting}");
            assert!((got.unwrap_or_default() - 0.03).abs() < 1e-4);
        }
    }

    #[test]
    fn a_card_clock_that_is_wrong_is_never_used() {
        for (waiting, rate, lag) in [
            (0.001, 1.0, 1),
            (0.001, 4.0, 0),
            (0.13, 0.25, 0),
            (0.13, 0.0, 0),
        ] {
            let (trust, got) = weighed(400, waiting, rate, lag);
            assert!(trust.broken && got.is_none(), "{waiting} {rate} {lag}");
        }
        let mut unread = Trust::NEW;
        assert_eq!(unread.weigh(None, [0.0, 0.02]), None);
        assert!(unread.broken);
    }

    #[test]
    fn a_stretch_of_sky_never_leads_to_one_huge_job() {
        let (sky, thick) = (1e-7, 8e-6);
        let pace = Pace::patchy(1 << 12);
        for _ in 0..30 {
            let mut run = pace.run();
            for _ in 0..40 {
                run.took(run.next(), None, run.next() as f32 * sky);
            }
            assert!(run.next() as f32 * thick < 1.0);
            assert!(pace.units() as f32 * thick < 1.0);
        }
        let mut run = pace.run();
        run.took(run.next(), None, run.next() as f32 * thick);
        for _ in 0..40 {
            run.took(run.next(), None, run.next() as f32 * sky);
        }
        assert!(run.next() as f32 * thick <= 0.41);
    }

    #[test]
    fn a_run_of_nearly_free_jobs_never_leads_to_one_huge_one() {
        let pace = Pace::patchy(1 << 12);
        let mut run = pace.run();
        for _ in 0..40 {
            run.took(run.next(), None, run.next() as f32 * 1e-12);
        }
        assert!(run.next() > 1920 * 1080);
        for (shared, cap) in [(true, MOST_SHARED), (false, MOST_DISCRETE)] {
            for marches in [1, 4, 16] {
                let jobs = sent((1920, 1080), shared, marches);
                let most = jobs.iter().map(|t| u64::from(t[2]) * u64::from(t[3]));
                assert!(most.max().unwrap_or(0) * marches <= cap);
                assert!(pace.each(shared, marches) * marches <= cap);
            }
        }
    }

    #[test]
    fn tiles_cover_the_picture_once() {
        for (size, each) in [((1920, 1080), 5000), ((7, 900), 64), ((640, 360), 1 << 20)] {
            let got = tiles(size, each);
            let area: u64 = got.iter().map(|t| u64::from(t[2]) * u64::from(t[3])).sum();
            assert_eq!(area, u64::from(size.0) * u64::from(size.1));
            assert!(got
                .iter()
                .all(|t| t[0] + t[2] <= size.0 && t[1] + t[3] <= size.1));
        }
    }
}
