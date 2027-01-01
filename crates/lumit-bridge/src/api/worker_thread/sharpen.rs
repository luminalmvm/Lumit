use super::{frame_watch::watched, publish_frame, WorkerState};
use crate::api::composition::{BridgePlaybackMode, CompositionReference};
use crate::api::state::WorkerResponseStream;
use flutter_rust_bridge::frb;
use std::sync::Arc;
use web_time::{Duration, Instant};

pub(super) const REST: Duration = Duration::from_millis(100);

const DEAR_REST: Duration = Duration::from_millis(400);

const YIELD_RETRY: Duration = Duration::from_millis(250);

const POLL: Duration = Duration::from_millis(5);

type Document = Arc<lumit_core::model::Document>;

thread_local! {
    static BEGAN: std::cell::Cell<Option<(Instant, u64)>> = const { std::cell::Cell::new(None) };
    static ENDED: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

#[frb(ignore)]
pub(crate) struct Sharpen {
    due: Instant,
    view: u32,
    comp: CompositionReference,
    frame: u64,
    steps: Vec<(f32, Document, bool, Duration)>,
    stage: Option<(u64, u64)>,
    scrub: bool,
    reduced: bool,
    retried: bool,
    least: f32,
}

fn queue(state: &mut WorkerState, s: Sharpen) {
    if s.view == state.active_view() {
        state.sharpen = Some(s);
    } else {
        state.sharpen_beside.retain(|other| other.view != s.view);
        state.sharpen_beside.push(s);
    }
}

fn next(state: &WorkerState) -> Option<&Sharpen> {
    state.sharpen.as_ref().or(state.sharpen_beside.first())
}

#[frb(ignore)]
pub(super) fn none(state: &WorkerState) -> bool {
    next(state).is_none()
}

#[frb(ignore)]
pub(super) fn clear(state: &mut WorkerState) {
    state.sharpen = None;
    state.sharpen_beside.clear();
}

#[frb(ignore)]
pub(super) fn forget(state: &mut WorkerState, view: u32) {
    state.sharpen.take_if(|s| s.view == view);
    state.sharpen_beside.retain(|s| s.view != view);
}

#[frb(ignore)]
#[allow(clippy::too_many_arguments)]
pub(super) fn after_coarse(
    state: &mut WorkerState,
    comp: &CompositionReference,
    frame: u64,
    scale: f32,
    divisor: u32,
    coarse: Document,
    settled: Document,
    cacheable: bool,
) {
    let view = state.view_id();
    let dear = crate::preview_size::full_cost(comp.id, view, scale)
        .is_some_and(|c| c > crate::preview_size::MIDDLE);
    let mut steps = Vec::with_capacity(2);
    if dear && divisor >= 3 {
        steps.push((scale / (divisor / 2) as f32, coarse, false, Duration::ZERO));
    }
    let wait = if dear { DEAR_REST } else { Duration::ZERO };
    steps.push((scale, settled, cacheable, wait));
    queue(
        state,
        Sharpen {
            due: Instant::now() + REST,
            view,
            comp: comp.clone(),
            frame,
            steps,
            stage: None,
            scrub: false,
            reduced: false,
            retried: false,
            least: 0.0,
        },
    );
}

#[frb(ignore)]
pub(super) fn wait(state: &WorkerState) -> Option<Duration> {
    let s = next(state)?;
    let left = s.due.saturating_duration_since(Instant::now());
    Some(if s.scrub { left.min(POLL) } else { left }.max(Duration::from_millis(1)))
}

#[frb(ignore)]
pub(super) fn run(state: &mut WorkerState, stream: &mut WorkerResponseStream) -> bool {
    if state.playback.is_some() {
        clear(state);
        return false;
    }
    if next(state).is_none_or(|s| Instant::now() < s.due && !(s.scrub && !dragged())) {
        return false;
    }
    let beside = |state: &mut WorkerState| {
        (!state.sharpen_beside.is_empty()).then(|| state.sharpen_beside.remove(0))
    };
    let Some(mut s) = state.sharpen.take().or_else(|| beside(state)) else {
        return false;
    };
    if s.scrub && !dragged() && s.steps.len() > 1 {
        s.steps.remove(0);
    }
    if s.steps.is_empty() || s.stage.is_some_and(|at| !still_staged(state, at)) {
        return false;
    }
    let step = s.steps.remove(0);
    let (scale, document, cacheable, _) = step.clone();
    let _stop = lumit_render::cancel::Scope::new(state.epochs.any.token());
    state.set_view_id(s.view);
    super::look_at(state, s.view);
    let shown = state.refusals.shown;
    let yields = state.renderer.frames_yielded();
    let before = super::over_budget::mark(state);
    let measure = s.stage.is_none() && !s.reduced && s.steps.is_empty() && !dragged();
    if measure {
        state.pending_measure = None;
    }
    watched(state, stream, s.frame, measure, |state, stream| {
        publish_frame(
            state,
            s.comp.id,
            s.frame,
            scale,
            &document,
            stream,
            BridgePlaybackMode::EveryFrame,
            cacheable,
        );
    });
    let stopped = state.refusals.shown == shown && lumit_render::cancel::requested();
    let yielded = state.renderer.frames_yielded() != yields;
    if yielded {
        state.fill_exhausted = true;
        if s.retried {
            return true;
        }
        s.retried = true;
    }
    if stopped || yielded {
        s.scrub = false;
        s.steps.insert(0, step);
    }
    if let Some(by) = super::over_budget::smaller(state, before).filter(|_| !s.reduced) {
        let smaller = scale / by as f32;
        s.steps.clear();
        if smaller > s.least {
            s.steps.push((smaller, document, false, Duration::ZERO));
        }
        s.reduced = true;
        s.scrub = false;
    } else {
        let (revision, can_undo) = revision(state);
        super::over_budget::tell(state, stream, before, revision, s.comp.id, can_undo);
    }
    if state.sharpen.is_none() {
        if let Some(next) = s.steps.first() {
            s.due = Instant::now()
                + match (yielded, stopped) {
                    (true, _) => YIELD_RETRY,
                    (_, true) => REST,
                    _ => next.3,
                };
            queue(state, s);
        }
    }
    true
}

#[frb(ignore)]
pub(super) fn take<T>(
    receiver: &std::sync::mpsc::Receiver<T>,
    wait: std::time::Duration,
) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
    let asked = Instant::now();
    let taken = crate::turns::take_request(receiver, wait);
    let idle = asked.elapsed();
    ENDED.set(ENDED.get().map(|ended| ended + idle));
    taken
}

pub(super) fn dragged() -> bool {
    crate::preview_size::PLAYHEAD_DRAGGED.load(std::sync::atomic::Ordering::Relaxed)
}

#[frb(ignore)]
pub(super) fn has_flare(document: &lumit_core::model::Document) -> bool {
    document.items.iter().any(|item| match item {
        lumit_core::model::ProjectItem::Composition(c) => {
            c.effects().any(|fx| fx.effect.match_name == "lens_flare")
        }
        _ => false,
    })
}

fn revision(state: &WorkerState) -> (u64, bool) {
    let Ok(project) = state.project.state() else {
        return (0, false);
    };
    let Ok(project) = project.read() else {
        return (0, false);
    };
    let revision = project.store.revision();
    (revision, project.store.undo_takes_back(revision))
}

fn still_staged(state: &WorkerState, (opened, revision): (u64, u64)) -> bool {
    let Ok(project) = state.project.state() else {
        return false;
    };
    let Ok(project) = project.read() else {
        return false;
    };
    project.store.staging() == Some(opened) && project.store.revision() == revision
}

impl Sharpen {
    pub(super) fn staged_by(&mut self, opened: u64, revision: u64) {
        self.stage = Some((opened, revision));
    }
}

#[frb(ignore)]
pub(super) struct StillSize {
    pub(super) scale: f32,
    pub(super) divisor: u32,
    pub(super) measure: bool,
    pub(super) edited: bool,
    pub(super) scrubbing: bool,
}

#[frb(ignore)]
pub(super) fn still_size(
    state: &mut WorkerState,
    req: &super::RenderCompRequest,
    document: &Arc<lumit_core::model::Document>,
    cacheable: bool,
    draft: bool,
    revision: u64,
) -> StillSize {
    let now = Instant::now();
    let (comp, view, scale) = (req.comp.id, req.view, req.scale);
    BEGAN.set(Some((now, state.refusals.shown)));
    let (scrubbing, recent, edited) =
        crate::preview_size::still_asked(comp, view, scale, req.frame, revision, now);
    let edited = edited && req.active && cacheable;
    state.pending_measure = None;
    let moving = dragged() && !draft;
    let sharper = !draft && !edited && req.play_scale < scale;
    let scale = if sharper
        && (moving
            || crate::preview_size::slow(comp, view, scale)
                && !held(state, req, document, scale, cacheable))
    {
        req.play_scale
    } else {
        scale
    };
    let quality = super::still_quality(scale);
    let measure = !moving && (!recent || state.renderer.batched_frame_timings());
    if !measure
        && crate::profiling::wanted()
        && (crate::preview_size::measured_later(comp, view, scale) || crate::profiling::owed())
    {
        state.pending_measure = Some((comp, req.frame, quality));
    }
    let limit = crate::realtime::drag_limit();
    let divisor = if moving && !crate::realtime::full_res_drags() {
        crate::preview_size::scrub_divisor(comp, view, scale, limit, now)
    } else if edited && !crate::realtime::full_res_drags() {
        crate::preview_size::edit_divisor(comp, view, scale, limit)
    } else {
        1
    };
    let recomposites = |state: &mut WorkerState| {
        edited
            && state
                .renderer
                .recomposites(document, comp, req.frame, quality)
    };
    StillSize {
        scale,
        divisor: if divisor > 1
            && (recomposites(state) || held(state, req, document, scale, cacheable))
        {
            1
        } else {
            divisor
        },
        measure,
        edited,
        scrubbing: scrubbing || moving,
    }
}

fn held(
    state: &mut WorkerState,
    req: &super::RenderCompRequest,
    document: &Document,
    scale: f32,
    cacheable: bool,
) -> bool {
    if !cacheable
        || (state.renderer.frame_texture_stats().2 == 0 && crate::framecache::stats().2 == 0)
    {
        return false;
    }
    let bgra = super::zero_copy_wants_bgra();
    state
        .renderer
        .frame_key(
            document,
            req.comp.id,
            req.frame,
            super::still_quality(scale),
        )
        .is_some_and(|key| {
            state.renderer.has_frame_texture(key, bgra) || crate::framecache::contains(key)
        })
}

fn at_rest(
    state: &mut WorkerState,
    req: &super::RenderCompRequest,
    size: &StillSize,
    document: Document,
    cacheable: bool,
) {
    let wait = if size.scrubbing { REST } else { Duration::ZERO };
    let coarse = state.sharpen.take_if(|s| s.view == req.view).or_else(|| {
        let at = state
            .sharpen_beside
            .iter()
            .position(|s| s.view == req.view)?;
        Some(state.sharpen_beside.remove(at))
    });
    let mut s = coarse.unwrap_or_else(|| Sharpen {
        due: Instant::now() + wait,
        view: req.view,
        comp: req.comp.clone(),
        frame: req.frame,
        steps: Vec::with_capacity(1),
        stage: None,
        scrub: false,
        reduced: false,
        retried: false,
        least: 0.0,
    });
    s.least = size.scale;
    if s.steps.last().is_none_or(|step| step.0 < req.scale) {
        s.steps.push((req.scale, document, cacheable, wait));
    }
    queue(state, s);
}

#[frb(ignore)]
pub(super) fn after_still(
    state: &mut WorkerState,
    req: &super::RenderCompRequest,
    size: StillSize,
    (coarse, document): (Document, Document),
    cacheable: bool,
) {
    let divisor = size.divisor;
    let now = Instant::now();
    crate::preview_size::still_done(req.comp.id, req.view, req.scale, now);
    if let Some((at, shown)) = BEGAN.get() {
        let from = ENDED.get().filter(|e| at.duration_since(*e) < REST);
        ENDED.set(Some(now));
        let cost = now.duration_since(from.unwrap_or(at));
        if state.refusals.shown != shown || cost > REST / 4 {
            crate::preview_size::observe_scrub(
                req.comp.id,
                req.view,
                size.scale,
                divisor,
                cost.as_secs_f64(),
                crate::realtime::drag_limit(),
            );
        }
    }
    let full = document.clone();
    if divisor > 1 {
        after_coarse(
            state, &req.comp, req.frame, size.scale, divisor, coarse, document, cacheable,
        );
    }
    if size.scale < req.scale {
        at_rest(state, req, &size, full, cacheable);
    }
    let mut waiting = state.sharpen.iter_mut().chain(&mut state.sharpen_beside);
    if let Some(s) = waiting.find(|s| s.view == req.view) {
        if size.edited && s.steps.len() > 1 {
            s.steps.remove(0);
        }
        s.scrub = size.scrubbing && divisor > 1 || dragged();
    }
}

#[frb(ignore)]
pub(super) fn after_yield(
    state: &mut WorkerState,
    req: &super::RenderCompRequest,
    document: Document,
    cacheable: bool,
    before: (u64, u64),
) {
    state.fill_exhausted = true;
    let smaller = super::over_budget::smaller(state, before);
    let steps = match smaller {
        Some(by) => vec![(req.scale / by as f32, document, false, Duration::ZERO)],
        None => vec![
            (req.scale / 4.0, document.clone(), false, Duration::ZERO),
            (req.scale, document, cacheable, YIELD_RETRY),
        ],
    };
    queue(
        state,
        Sharpen {
            due: Instant::now(),
            view: req.view,
            comp: req.comp.clone(),
            frame: req.frame,
            steps,
            stage: None,
            scrub: false,
            reduced: smaller.is_some(),
            retried: false,
            least: 0.0,
        },
    );
}

#[frb(ignore)]
pub(super) fn measure(state: &mut WorkerState) {
    if dragged() || !none(state) {
        return;
    }
    let Some((comp, _, quality)) = state.pending_measure else {
        return;
    };
    let (view, scale) = (state.view_id(), quality.display_scale);
    let revision = revision(state).0;
    match crate::preview_size::measure_lull(comp, view, scale, revision) {
        _ if crate::profiling::owed() => {}
        None => {
            state.pending_measure = None;
            return;
        }
        Some(lull) if state.last_request.elapsed() < lull => return,
        Some(_) => {}
    }
    let started = Instant::now();
    super::measure_pending(state);
    if state.pending_measure.is_some() {
        return;
    }
    let cost = started.elapsed().as_secs_f64();
    crate::preview_size::observe_measure(comp, view, scale, revision, cost);
}

#[frb(ignore)]
pub(super) fn fill_lull(state: &WorkerState) -> Duration {
    match state.plays_from() {
        Some((comp, _, scale)) => {
            crate::preview_size::fill_lull(comp.id, state.active_view(), scale, revision(state).0)
        }
        None => Duration::from_millis(200),
    }
}

#[frb(ignore)]
pub(super) fn drafted(document: &Document) -> Document {
    if crate::realtime::full_res_drags() || !has_flare(document) {
        return document.clone();
    }
    let mut d = (**document).clone();
    crate::realtime::draft_flares(&mut d);
    Arc::new(d)
}
