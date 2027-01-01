use super::{RenderCompRequest, WorkerState, PREVIEW_LANE};
use crate::api::state::WorkerResponseStream;
use flutter_rust_bridge::frb;
use lumit_render::headless::PrefetchWant;
use std::cell::RefCell;
use std::sync::Arc;
use uuid::Uuid;
use web_time::{Duration, Instant};

const PACE: Duration = Duration::from_millis(20);
const LONGEST: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(4);
const AHEAD: i64 = 10;
const BEHIND: i64 = 8;
const NEAR: u64 = 30;
const SCRUBBING: Duration = Duration::from_millis(150);
const DEAR: f64 = 0.066;

type Document = Arc<lumit_core::model::Document>;

struct Last {
    view: u32,
    comp: Uuid,
    frame: u64,
    at: Vec<(Uuid, usize)>,
    when: Instant,
}

thread_local! {
    static LAST: RefCell<Option<Last>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<(u64, Instant)>> = const { RefCell::new(None) };
    static COST: RefCell<Vec<(Uuid, f64)>> = const { RefCell::new(Vec::new()) };
    static FILL_ASKED: RefCell<Option<(Uuid, u64, Instant)>> = const { RefCell::new(None) };
}

#[frb(ignore)]
pub(super) fn ready(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    req: &RenderCompRequest,
    document: &Document,
    (scale, divisor): (f32, u32),
    cacheable: bool,
) -> bool {
    if state.playback.is_some()
        || cfg!(target_arch = "wasm32")
        || (!cacheable && !super::sharpen::dragged())
    {
        return true;
    }
    let mut watch = vec![state.epochs.lane(req.view).token()];
    if req.view == state.active_view() {
        watch.push(state.epochs.lane(PREVIEW_LANE).token());
    }
    let since = shown_since(state);
    let quality = super::still_quality(scale / divisor as f32);
    let comp = req.comp.id;
    let wants = wanted(state, document, comp, req.frame, quality);
    let (steps, scrubbing) = steps(req, comp, &wants);
    if wants.is_empty() {
        return true;
    }
    let missing = missing(state, &wants);
    let queued = ask(state, &wants, &steps);
    let dear = scrubbing && dear(comp, req.view, scale / divisor as f32);
    if !scrubbing || (missing.is_empty() && !dear) || !queued {
        return true;
    }
    if cacheable && divisor == 1 && in_a_tier(state, document, comp, req.frame, quality) {
        return true;
    }
    let mut have = missing.is_empty();
    if !have && since < PACE {
        match arrive(state, &missing, &watch, Instant::now() + (PACE - since)) {
            Some(true) => have = true,
            Some(false) => return stopped(state, req, document, cacheable),
            None => {}
        }
    }
    if have && !dear {
        return true;
    }
    if !have || shown_since(state) >= PACE {
        stand_in(state, stream, comp, req.frame, quality, document);
    }
    if dear {
        return stopped(state, req, document, cacheable);
    }
    match arrive(state, &missing, &watch, Instant::now() + LONGEST) {
        Some(false) => stopped(state, req, document, cacheable),
        _ => true,
    }
}

#[frb(ignore)]
pub(super) fn finished() {
    LAST.with(|last| {
        if let Some(last) = last.borrow_mut().as_mut() {
            last.when = Instant::now();
        }
    });
}

#[frb(ignore)]
pub(super) fn ready_to_fill(
    state: &mut WorkerState,
    document: &Document,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
) -> bool {
    let wants = wanted(state, document, comp, frame, quality);
    if missing(state, &wants).is_empty() {
        FILL_ASKED.with(|asked| *asked.borrow_mut() = None);
        return true;
    }
    let since = FILL_ASKED.with(|asked| {
        let mut asked = asked.borrow_mut();
        let now = Instant::now();
        match *asked {
            Some((c, f, at)) if c == comp && f == frame => now.saturating_duration_since(at),
            _ => {
                *asked = Some((comp, frame, now));
                Duration::ZERO
            }
        }
    });
    if since >= LONGEST {
        return true;
    }
    let steps: Vec<(Uuid, i64)> = wants.iter().map(|w| (w.item, 1)).collect();
    let r = !ask(state, &wants, &steps);
    r
}

fn wanted(
    state: &mut WorkerState,
    document: &Document,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
) -> Vec<PrefetchWant> {
    state.renderer.read_ahead_with(&mut state.prefetcher);
    take_decoded(state);
    state
        .renderer
        .prefetch_wants(document, comp, frame, quality)
        .into_iter()
        .filter(|w| !lumit_media::reads_own(&w.source))
        .collect()
}

fn missing(state: &WorkerState, wants: &[PrefetchWant]) -> Vec<(Uuid, usize, Option<u32>)> {
    wants
        .iter()
        .filter(|w| !held(state, w.item, w.frame, w.target_width))
        .map(|w| (w.item, w.frame, w.target_width))
        .collect()
}

fn ask(state: &mut WorkerState, wants: &[PrefetchWant], steps: &[(Uuid, i64)]) -> bool {
    let reach = if steps.iter().any(|(_, s)| *s < 0) {
        BEHIND
    } else {
        AHEAD
    };
    let mut lanes: Vec<(Uuid, Vec<PrefetchWant>)> = Vec::with_capacity(wants.len());
    for w in wants {
        let step = steps
            .iter()
            .find(|(item, _)| *item == w.item)
            .map_or(1, |(_, s)| *s);
        let lane = (0..=reach)
            .filter_map(|k| usize::try_from(w.frame as i64 + step * k).ok())
            .filter(|frame| !held(state, w.item, *frame, w.target_width))
            .map(|frame| PrefetchWant { frame, ..copy(w) })
            .collect();
        lanes.push((w.item, lane));
    }
    lanes.is_empty() || state.prefetcher.scrub(lanes)
}

fn shown_since(state: &WorkerState) -> Duration {
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let now = Instant::now();
        match *shown {
            Some((count, at)) if count == state.refusals.shown => now.saturating_duration_since(at),
            _ => {
                *shown = Some((state.refusals.shown, now));
                Duration::ZERO
            }
        }
    })
}

fn stood_in(state: &WorkerState) {
    SHOWN.with(|shown| *shown.borrow_mut() = Some((state.refusals.shown, Instant::now())));
}

fn copy(w: &PrefetchWant) -> PrefetchWant {
    PrefetchWant {
        item: w.item,
        source: w.source.clone(),
        frame: w.frame,
        target_width: w.target_width,
        planes: w.planes,
    }
}

fn dear(comp: Uuid, view: u32, scale: f32) -> bool {
    let Some(full) = crate::preview_size::full_cost(comp, view, scale) else {
        return false;
    };
    full > DEAR
        && COST.with(|c| {
            c.borrow()
                .iter()
                .find(|(id, _)| *id == comp)
                .is_none_or(|(_, cost)| *cost < full / 2.0)
        })
}

fn steps(req: &RenderCompRequest, comp: Uuid, wants: &[PrefetchWant]) -> (Vec<(Uuid, i64)>, bool) {
    let at: Vec<(Uuid, usize)> = wants.iter().map(|w| (w.item, w.frame)).collect();
    let now = Instant::now();
    LAST.with(|last| {
        let mut last = last.borrow_mut();
        let dragged =
            crate::preview_size::PLAYHEAD_DRAGGED.load(std::sync::atomic::Ordering::Relaxed);
        let scrubbing = dragged
            && last.as_ref().is_some_and(|l| {
                l.view == req.view
                    && l.comp == comp
                    && l.frame != req.frame
                    && now.saturating_duration_since(l.when) < SCRUBBING
            });
        let moved = last.as_ref().and_then(|l| {
            let near = l.view == req.view && l.comp == comp && l.frame.abs_diff(req.frame) <= NEAR;
            near.then_some((req.frame as i64 - l.frame as i64, l))
        });
        let steps = at
            .iter()
            .map(|(item, frame)| {
                let step = moved
                    .and_then(|(by, l)| {
                        let was = l.at.iter().find(|(i, _)| i == item)?.1 as i64;
                        let source = *frame as i64 - was;
                        (by != 0 && source != 0).then(|| {
                            let s = (source as f64 / by as f64).round() as i64;
                            if s == 0 {
                                source.signum()
                            } else {
                                s
                            }
                        })
                    })
                    .unwrap_or(1);
                (*item, step)
            })
            .collect();
        *last = Some(Last {
            view: req.view,
            comp,
            frame: req.frame,
            at,
            when: now,
        });
        (steps, scrubbing)
    })
}

fn held(state: &WorkerState, item: Uuid, frame: usize, width: Option<u32>) -> bool {
    state.renderer.holds_decoded(item, frame, width)
}

fn take_decoded(state: &mut WorkerState) {
    for done in state.prefetcher.drain() {
        state.renderer.preload_decoded(done);
    }
}

fn in_a_tier(
    state: &mut WorkerState,
    document: &Document,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
) -> bool {
    let bgra = super::zero_copy_wants_bgra();
    state
        .renderer
        .frame_key(document, comp, frame, quality)
        .is_some_and(|key| {
            state.renderer.has_frame_texture(key, bgra) || crate::framecache::contains(key)
        })
}

fn arrive(
    state: &mut WorkerState,
    missing: &[(Uuid, usize, Option<u32>)],
    watch: &[lumit_eval::epoch::EpochToken],
    until: Instant,
) -> Option<bool> {
    loop {
        if missing.iter().all(|m| held(state, m.0, m.1, m.2)) {
            return Some(true);
        }
        if lumit_render::cancel::requested()
            || watch.iter().any(lumit_eval::epoch::EpochToken::cancelled)
        {
            return Some(false);
        }
        let now = Instant::now();
        if now >= until {
            return None;
        }
        if let Some(done) = state.prefetcher.wait(POLL.min(until - now)) {
            state.renderer.preload_decoded(done);
        }
        take_decoded(state);
    }
}

fn stopped(
    state: &mut WorkerState,
    req: &RenderCompRequest,
    document: &Document,
    cacheable: bool,
) -> bool {
    super::sharpen::after_coarse(
        state,
        &req.comp,
        req.frame,
        req.scale,
        1,
        document.clone(),
        document.clone(),
        cacheable,
    );
    false
}

fn stand_in(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
    document: &Document,
) {
    let _near = lumit_render::nearest::Scope::new();
    let bgra = super::zero_copy_wants_bgra();
    state.renderer.keep_effect_outputs(false);
    let started = Instant::now();
    if let Ok(prepared) = state
        .renderer
        .render_prepared_named(document, comp, frame, quality, bgra, None)
    {
        let cost = started.elapsed().as_secs_f64();
        COST.with(|c| {
            let mut c = c.borrow_mut();
            match c.iter_mut().find(|(id, _)| *id == comp) {
                Some((_, held)) => *held = 0.5 * *held + 0.5 * cost,
                None => {
                    if c.len() >= 16 {
                        c.remove(0);
                    }
                    c.push((comp, cost));
                }
            }
        });
        show(state, frame, &prepared, stream);
        stood_in(state);
    }
}

#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
fn show(
    state: &mut WorkerState,
    frame: u64,
    prepared: &lumit_render::headless::PreparedFrame,
    stream: &mut WorkerResponseStream,
) {
    super::presentation::send_shared(state, frame, prepared, stream);
}

#[cfg(all(
    target_os = "linux",
    feature = "shared-texture-linux",
    not(feature = "desktop-vulkan")
))]
fn show(
    state: &mut WorkerState,
    frame: u64,
    prepared: &lumit_render::headless::PreparedFrame,
    stream: &mut WorkerResponseStream,
) {
    super::presentation::send_dmabuf(state, frame, prepared, stream);
}

#[cfg(not(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    all(target_os = "linux", feature = "shared-texture-linux"),
    target_arch = "wasm32"
)))]
fn show(
    _state: &mut WorkerState,
    _frame: u64,
    _prepared: &lumit_render::headless::PreparedFrame,
    _stream: &mut WorkerResponseStream,
) {
}
