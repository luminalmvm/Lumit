use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_budget::Tier;
use lumit_core::fx::effects::particulate::stays;
use lumit_core::fx::phys::emit_plan::{self, Plan, Pose, Splits, Walk};
use lumit_core::fx::phys::living::Living;
use lumit_core::fx::phys::prepared::Prepared;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::timeline::Timing;
use lumit_core::fx::points::trails::Trails;
use lumit_core::model::Document;
use lumit_gpu::fx::phys_map::PhysMap;
use lumit_gpu::fx::phys_pipes::{
    PhysPipes, STEP_BEHAVIOURS, STEP_CONVERGE, STEP_EVENTS, STEP_FLIGHT, STEP_FORCES,
};
use lumit_gpu::fx::phys_scratch::ScratchPool;
use lumit_gpu::fx::phys_sim::words::SolidWords;
use lumit_gpu::fx::phys_sim::{kid_cap, PhysFrame, PhysGrid, PhysLaunch, PhysWork};
use lumit_gpu::fx::phys_trace::Traced;
use lumit_gpu::GpuContext;
use uuid::Uuid;

use super::maps::{self, Map};
use super::phys_kept::{keep, Kept};
use super::reads;
use super::start::{bursts, start_from};
use super::{bake, with_store, Source, KEEP_EVERY, KEPT_BYTES, SAY_WALKING_AFTER_MS};
use crate::track::{AnalysisError, Progress};

const STEPS_PER_SUBMIT: u64 = 16_000_000;
const MOST_MAPS: usize = 4;

pub(super) struct Live {
    pub(super) name: [u8; 32],
    pub(super) work: Arc<PhysWork>,
    pub(super) walk: Option<Walk>,
    pub(super) whole: i64,
    pub(super) living: Living,
    pub(super) seen: Option<(u32, u64)>,
    pub(super) held: std::collections::VecDeque<super::phys_kept::Held>,
    back: web_time::Instant,
}

pub(crate) struct Walked {
    pub(crate) work: Arc<PhysWork>,
    walk: Walk,
    living: Living,
    pub(super) name: [u8; 32],
    air: [u8; 32],
    pub(super) map: Option<Map>,
}

impl Walked {
    pub(crate) fn time(&self) -> f64 {
        self.walk.clock.time
    }

    pub(crate) fn most_alive(&self) -> (u32, bool) {
        (
            self.walk.bound.min(self.work.cap),
            self.living.counted(&self.walk),
        )
    }

    pub(crate) fn seconds(&self, src: &Source<'_>) -> Option<f64> {
        let timing = emit_plan::timing(src.comp.frame_rate, &settings_at(src, 0)?);
        let speed = settings_at(src, self.walk.clock.frame)?.sim_speed;
        let mut clock = self.walk.clock;
        let span = clock.step(&timing, speed);
        Some(span.end - span.begin)
    }
}

pub(super) struct Store {
    pub(super) kept: lumit_cache::ByteLru<u128, Kept>,
    pub(super) unspilled: std::collections::VecDeque<([u8; 32], i64)>,
    pub(super) ahead: Vec<super::ahead::Note>,
    live: Vec<Live>,
    turns: super::turns::Turns,
    scratch: Arc<ScratchPool>,
    pipes: Option<Arc<PhysPipes>>,
    soon: Option<super::soon::Soon<PhysPipes>>,
    map_pipes: Vec<Arc<PhysMap>>,
    maps: std::collections::VecDeque<(u128, Map)>,
}

impl Store {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let budget = ctx.ledger().budget(Tier::Vram) / 4;
        let mut kept = lumit_cache::ByteLru::new(KEPT_BYTES.min(budget) as usize);
        kept.account_against(Arc::clone(ctx.ledger()), Tier::Vram);
        Self {
            kept,
            unspilled: std::collections::VecDeque::new(),
            ahead: Vec::new(),
            live: Vec::new(),
            turns: super::turns::Turns::default(),
            scratch: Arc::default(),
            pipes: None,
            soon: None,
            map_pipes: Vec::new(),
            maps: std::collections::VecDeque::new(),
        }
    }

    pub(super) fn clear_kept(&mut self) {
        self.kept.clear();
        self.unspilled.clear();
        self.maps.clear();
    }

    pub(super) fn start_again(&mut self) {
        self.ahead.clear();
        self.live.clear();
        self.scratch = Arc::default();
    }

    fn map_named(&mut self, name: u128) -> Option<Map> {
        let at = self.maps.iter().position(|(n, _)| *n == name)?;
        let kept = self.maps.remove(at)?;
        self.maps.push_front(kept);
        self.maps.front().map(|(_, map)| map.clone())
    }

    fn keep_map(&mut self, name: u128, map: &Map) {
        self.maps.push_front((name, map.clone()));
        self.maps.truncate(MOST_MAPS);
    }

    pub(super) fn evict_cold_half(&mut self) -> bool {
        self.kept.evict_cold_half()
    }

    fn oldest_at(&self) -> Option<usize> {
        let idle = |l: &Live| Arc::strong_count(&l.work) == 1;
        self.live.iter().rposition(idle)
    }

    pub(super) fn oldest(&self) -> Option<web_time::Instant> {
        self.oldest_at().map(|at| self.live[at].back)
    }

    pub(super) fn drop_oldest(&mut self) -> bool {
        self.oldest_at().map(|at| self.live.remove(at)).is_some()
    }
}

fn walk_name(carried: &Trails) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("lumit physical walk 1");
    h.update(&carried.key);
    h.update(&carried.clone.0.to_le_bytes());
    h.update(&carried.clone.1.to_le_bytes());
    *h.finalize().as_bytes()
}

pub(crate) fn name_of(src: &Source<'_>) -> [u8; 32] {
    walk_name(&crate::trails::carriage(
        src.doc, src.comp, src.layer, src.inst, src.clone, [0.0; 2],
    ))
}

pub(super) fn bakes(src: &Source<'_>) -> bool {
    settings_at(src, 0).is_some_and(|s| !maps::wanted(&s)) && super::joint::of(src).is_none()
}

pub(super) fn settings_at(src: &Source<'_>, frame: i64) -> Option<Settings> {
    let lt = frame.max(0) as f64 * src.dt;
    let mut s = reads::settings(src, lt, || settings_of(src, lt))?;
    carry(src, lt, &mut s);
    Some(s)
}

const JUST_BEFORE: f64 = 1.0 - 1e-4;

pub(crate) fn carry(src: &Source<'_>, lt: f64, s: &mut Settings) {
    let owner = (src.doc, src.comp, src.layer, src.inst);
    if stays::stays(src.layer, src.inst) {
        let times = [lt, lt + src.dt * JUST_BEFORE];
        stays::carry(owner, times, maps::ppm_at(src, lt), s);
    }
    let [x, y, z, _] = Prepared::new(s).up;
    let bare = s.floor_on != 0 && s.mirror_on == 0;
    if bare && super::colliders::floor_below(src, lt, s.emitter(), [x, y, z], s.floor_height) {
        s.floor_on = 0;
    }
}

fn settings_of(src: &Source<'_>, lt: f64) -> Option<Settings> {
    let now = reads::inputs(src, lt)?;
    let mut s = now
        .rows
        .physical_settings_with(1.0, &super::forces::placed(src, lt));
    let p = now.rows.physical_particle;
    if p.ribbon_seconds {
        s.ribbon_points = (f64::from(p.ribbon_duration) / src.dt).round() as i32;
    }
    let ppm = now.rows.physical_time.pixels_per_metre.max(0.001);
    let [w, h] = now.frame();
    s.edge_box[1] -= h / ppm;
    s.edge_box[2] += w / ppm;
    s.solids = u32::from(super::colliders::has_solids(src));
    super::view::follow(src, lt, [w, h], ppm, &mut s);
    Some(s)
}

pub(crate) fn map_pipe(ctx: &GpuContext) -> Option<Arc<PhysMap>> {
    let kept = with_store(ctx, |s| s.phys.map_pipes.clone()).unwrap_or_default();
    kept.into_iter().find(|p| p.made_for(ctx)).or_else(|| {
        let made = Arc::new(PhysMap::new(ctx));
        with_store(ctx, |s| s.phys.map_pipes.push(Arc::clone(&made))).map(|()| made)
    })
}

pub(crate) fn reads_map(src: &Source<'_>, frame: i64) -> bool {
    settings_at(src, frame).is_none_or(|s| maps::wanted(&s))
}

pub(super) fn map_of(
    ctx: &GpuContext,
    src: &Source<'_>,
    t: f64,
    picture: Option<maps::Picture<'_>>,
) -> Option<Map> {
    let picture = picture?;
    let s = settings_at(src, (t / src.dt + 1e-6).floor() as i64)?;
    if !maps::wanted(&s) || maps::emitter(src).is_none() {
        return None;
    }
    let name = maps::name_of(&picture, &s, src);
    let kept = name.and_then(|n| with_store(ctx, |st| st.phys.map_named(n)).flatten());
    if kept.is_some() {
        return kept;
    }
    let pipe = map_pipe(ctx)?;
    let read = || maps::read(ctx, &pipe, &picture, &s, src);
    let made = with_room(ctx, read, || maps::refusal(ctx, &picture, src))?;
    let easy = ctx.ledger().pressure(Tier::Ram) == lumit_budget::Pressure::Easy;
    if let Some(name) = name.filter(|_| easy) {
        let _ = with_store(ctx, |st| st.phys.keep_map(name, &made));
    }
    Some(made)
}

fn named(name: [u8; 32], map: Option<&Map>) -> [u8; 32] {
    let Some(map) = map else {
        return name;
    };
    let mut h = blake3::Hasher::new_derive_key("lumit physical walk on a map 1");
    h.update(&name);
    h.update(&map.name);
    *h.finalize().as_bytes()
}

fn roomy(s: &Settings, n: u64, most: u64) -> u64 {
    let kids = |n: u64| u64::from(kid_cap(u32::try_from(n).unwrap_or(u32::MAX)));
    if emit_plan::spawns(s, true) && kids(n) < n.min(kids(most)) {
        n.saturating_mul(8).min(most)
    } else {
        n
    }
}

pub(super) fn cap_of(src: &Source<'_>, s: &Settings) -> (u32, u32) {
    let hist = u32::try_from(s.ribbon_points).unwrap_or(0);
    let hist = if hist >= 2 { hist } else { 0 };
    let most = u64::try_from(s.most_alive.max(1)).unwrap_or(1);
    let cap = super::alive::most(src, s).map_or(most, |n| roomy(s, n.clamp(1, most), most));
    (u32::try_from(cap).unwrap_or(u32::MAX), hist)
}

pub(super) fn spend(ctx: &GpuContext, work: &mut u64, steps: u64) {
    *work += steps;
    if *work >= STEPS_PER_SUBMIT {
        *work = 0;
        ctx.flush_paced();
    }
}

pub(crate) fn refuse(ctx: &GpuContext, (wanted, most): (u64, u64)) {
    if !crate::cancel::requested() {
        ctx.refuse_frame(wanted, most);
    }
}

pub(crate) fn with_room<T>(
    ctx: &GpuContext,
    make: impl Fn() -> Option<T>,
    refusal: impl Fn() -> (u64, u64),
) -> Option<T> {
    let made = super::room::made(ctx, refusal().0, false, make);
    if made.is_none() {
        refuse(ctx, refusal());
    }
    made
}

pub(crate) fn pipes(ctx: &GpuContext) -> Option<Arc<PhysPipes>> {
    pipes_for(ctx, false, None)
}

pub(crate) fn parts(s: &Settings) -> u32 {
    let on = [
        (s.event_on != 0 || s.event2_on != 0, STEP_EVENTS),
        (s.homing != 0, STEP_CONVERGE),
        (s.drawn_as != 0 && s.flake_flight != 0, STEP_FLIGHT),
        (s.force_slots.iter().any(|f| f.what != 0), STEP_FORCES),
        (
            s.flock[0] > 0.0 || s.contact >= 2 || s.edge != 0 || s.solids != 0,
            STEP_BEHAVIOURS,
        ),
    ];
    on.iter()
        .filter(|(on, _)| *on)
        .fold(0, |all, (_, bit)| all | bit)
}

pub(crate) fn parts_at(src: &Source<'_>, walked: &Walked) -> Option<u32> {
    settings_at(src, walked.walk.clock.frame).map(|s| maps::parts_in(src, &s))
}

fn pipes_for(ctx: &GpuContext, blurred: bool, first: Option<u32>) -> Option<Arc<PhysPipes>> {
    if let Some(pipes) = with_store(ctx, |s| s.phys.pipes.clone()).flatten() {
        return Some(pipes);
    }
    let soon = with_store(ctx, |s| s.phys.soon.take())
        .flatten()
        .unwrap_or_else(|| {
            let handle = ctx.clone_handle();
            super::soon::Soon::start(move || {
                PhysPipes::with_trace(&handle, &emit_plan::kernel_words(), first, blurred)
            })
        });
    crate::profile::report_walk(0.0);
    match soon.wait() {
        Ok(made) => {
            let made = Arc::new(made?);
            with_store(ctx, |s| Arc::clone(s.phys.pipes.get_or_insert(made)))
        }
        Err(soon) => {
            let _ = with_store(ctx, |s| s.phys.soon = Some(soon));
            crate::cancel::cut_short();
            None
        }
    }
}

fn fresh(ctx: &GpuContext, name: [u8; 32], (cap, hist): (u32, u32)) -> Option<Live> {
    let pool = with_store(ctx, |s| Arc::clone(&s.phys.scratch))?;
    let make = || PhysWork::new(ctx, cap, hist, &pool);
    let (wanted, _) = PhysWork::refusal(ctx, cap, hist);
    let work = super::room::made(ctx, wanted, true, make).or_else(|| {
        let _ = with_store(ctx, |s| s.phys.live.clear());
        ctx.made(make)
    });
    let Some(work) = work else {
        refuse(ctx, PhysWork::refusal(ctx, cap, hist));
        return None;
    };
    work.clear(ctx);
    Some(Live {
        name,
        work: Arc::new(work),
        walk: None,
        whole: i64::MIN,
        living: Living::default(),
        seen: None,
        held: std::collections::VecDeque::new(),
        back: web_time::Instant::now(),
    })
}

pub(super) fn take_live(ctx: &GpuContext, name: &[u8; 32], size: (u32, u32)) -> Option<Live> {
    let found = with_store(ctx, |s| {
        s.phys
            .live
            .iter()
            .position(|l| l.name == *name && (l.work.cap, l.work.hist) == size)
            .map(|at| s.phys.live.remove(at))
    })?;
    found.or_else(|| fresh(ctx, *name, size))
}

pub(super) fn give_back(ctx: &GpuContext, mut live: Live) {
    live.back = web_time::Instant::now();
    let _ = with_store(ctx, |s| {
        s.phys.turns.used(live.name, live.back);
        s.phys.live.insert(0, live);
    });
    let_go(ctx);
}

pub(super) fn let_go(ctx: &GpuContext) {
    let easy = matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy);
    thin(ctx, easy);
}

pub(super) fn thin(ctx: &GpuContext, easy: bool) {
    let most = ctx.ledger().budget(Tier::Vram) / 2;
    let exporting = crate::model::stop_flag().is_some();
    let _ = with_store(ctx, |s| {
        let mut first = true;
        s.phys.live.retain(|l| {
            let fresh = exporting || l.back.elapsed() < super::room::UNUSED;
            std::mem::take(&mut first) || fresh
        });
        if easy {
            return;
        }
        loop {
            let live = s.phys.live.iter().map(|l| (l.work.bytes(), l.back));
            let live: Vec<_> = live.collect();
            let Some(out) = s.phys.turns.surplus(&live, most) else {
                break;
            };
            drop(s.phys.live.remove(out));
        }
    });
}

fn poses(poses: [Pose; 2]) -> [[[f32; 4]; 4]; 2] {
    let four = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
    poses.map(|p: Pose| [four(p.pos), four(p.dir), four(p.axis), four(p.end)])
}

fn launches(plan: &Plan) -> Vec<PhysLaunch> {
    plan.launches
        .iter()
        .map(|l| PhysLaunch {
            count: l.count,
            base: l.base as u32,
            offset: l.offset as f32,
            span: l.span as f32,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn frame_on(
    ctx: &GpuContext,
    pipes: &PhysPipes,
    src: &Source<'_>,
    timing: &Timing,
    live: &mut Live,
    map: Option<&Map>,
    work: &mut u64,
    stop: &dyn Fn() -> bool,
    air: (&[u8; 32], bool),
) -> Option<Walk> {
    #[cfg(feature = "test-fixtures")]
    super::WALKED.with(|w| w.set(w.get() + 1));
    let _reads = reads::scope();
    super::phys_kept::landed(ctx, live);
    let was = live.walk?;
    let (next, s, splits) = stepped(ctx, pipes, src, timing, live, map, work, stop, air, None)?;
    Some(live.living.step(&was, next, &s, splits))
}

pub(crate) fn trace(
    ctx: &GpuContext,
    src: &Source<'_>,
    walked: &Walked,
    traced: &Traced<'_>,
    flush: &mut dyn FnMut(),
) -> bool {
    let _reads = reads::scope();
    let (Some(pipes), Some(first)) = (pipes(ctx), settings_at(src, 0)) else {
        return false;
    };
    let timing = emit_plan::timing(src.comp.frame_rate, &first);
    let live = Live {
        name: walked.name,
        work: Arc::clone(&walked.work),
        walk: Some(walked.walk),
        whole: i64::MIN,
        living: walked.living.clone(),
        seen: None,
        held: std::collections::VecDeque::new(),
        back: web_time::Instant::now(),
    };
    let stop = &crate::cancel::requested;
    let mut work = 0u64;
    let air = (&walked.air, false);
    let map = walked.map.as_ref();
    let trace = Some((traced, flush));
    stepped(
        ctx, &pipes, src, &timing, &live, map, &mut work, stop, air, trace,
    )
    .is_some()
}

#[allow(clippy::too_many_arguments)]
fn stepped(
    ctx: &GpuContext,
    pipes: &PhysPipes,
    src: &Source<'_>,
    timing: &Timing,
    live: &Live,
    map: Option<&Map>,
    work: &mut u64,
    stop: &dyn Fn() -> bool,
    (air, alone): (&[u8; 32], bool),
    trace: Option<(&Traced<'_>, &mut dyn FnMut())>,
) -> Option<(Walk, Settings, Option<Splits>)> {
    let (traced, mut flush) = trace.unzip();
    let walk = live.walk?;
    let s = settings_at(src, walk.clock.frame)?;
    let (mut next, plan) = walk.next(timing, s, &bursts(src, walk.clock), live.work.cap);
    let step = pipes.step(maps::parts_in(src, &plan.settings), stop)?;
    let mut launches = launches(&plan);
    let from = walk.clock.frame.max(0) as f64 * src.dt;
    let span = plan.span.end - plan.span.begin;
    let hit = reads::cards(src, [from, from + src.dt, span]);
    let (cards, masks) = (&hit.0, &hit.1);
    let solids = super::colliders::solids(ctx, src, from, from + src.dt);
    let mut path_words = Vec::new();
    let hits = !cards.is_empty() || !solids.list.is_empty();
    let spawn = emit_plan::spawns(&plan.settings, hits);
    let splits = Splits::of(&plan.settings, hits);
    let born = next.births.serial.wrapping_sub(walk.births.serial);
    let slots = splits.and_then(|s| u32::try_from(live.living.slots(&walk, born, s)).ok());
    next.bound = slots.map_or(live.work.cap, |n| n.min(live.work.cap));
    let likely = live.seen.map_or(next.bound, |(alive, serial)| {
        let since = next.births.serial.wrapping_sub(serial);
        let most = u64::from(alive).saturating_add(since).saturating_mul(2);
        u32::try_from(most).map_or(next.bound, |n| n.min(next.bound))
    });
    let ppm = maps::ppm_at(src, from);
    let trace = if plan.settings.shape == 7 {
        maps::path_trace(src, from, ppm)
    } else {
        crate::gpufx_phys::arcs::sparks(ctx.ledger(), &plan, stop)?
    };
    if maps::missing_path(src, plan.settings.shape, &trace) {
        launches.clear();
    }
    let map_words = maps::words(
        map.filter(|_| !launches.is_empty()),
        [
            maps::quad(src, map.map(|m| m.size), from, ppm, plan.births[0].pos),
            maps::quad(
                src,
                map.map(|m| m.size),
                from + src.dt,
                ppm,
                plan.births[1].pos,
            ),
        ],
        maps::bursts(&plan),
        &trace,
    );
    let flock = plan.settings.flock[0] > 0.0;
    let line = plan.settings.carried_line(&trace);
    let line = line.as_deref().unwrap_or(&trace);
    let frame = PhysFrame {
        settings: plan.settings_bytes(),
        derived: plan.derived_bytes(),
        air: plan.air_bytes(),
        t0: plan.span.begin as f32,
        dt: (plan.span.end - plan.span.begin) as f32,
        h0: plan.derived.base_step,
        coarse: emit_plan::coarse(&plan.settings, &plan.derived),
        steps: emit_plan::steps(
            &plan.settings,
            &plan.derived,
            plan.span.end - plan.span.begin,
        ),
        seed: plan.derived.seed_hash,
        poses: poses(plan.poses),
        births: poses(plan.births),
        launches: &launches,
        bound: next.bound,
        likely,
        generations: splits.map_or(u32::MAX, Splits::generations),
        colliders: cards,
        masks,
        map: &map_words,
        spawn,
        flock,
        solids: &solids.list,
        follow: maps::follow(src, plan.settings.shape, line, &mut path_words),
        solid_words: SolidWords {
            head: &solids.head,
            far: solids.far.as_ref(),
            tail: &path_words,
        },
        ppm: ppm as f32,
        grid: None,
        step: &step,
    };
    let at = walk.clock.frame;
    if !live.work.ready(ctx, flock) {
        let ready = || live.work.ready(ctx, flock).then_some(());
        with_room(ctx, ready, || live.work.missing(ctx, flock))?;
    }
    let done = super::phys_air::with_grid(ctx, air, at, &plan, |grid| {
        if grid.is_none() && plan.settings.atmos_model != 0 {
            refuse(ctx, super::phys_air::refusal(ctx, src));
            return false;
        }
        let mut between = |steps| {
            if let Some(flush) = flush.as_mut() {
                flush();
            }
            spend(ctx, work, steps);
            !stop()
        };
        let Some(traced) = traced else {
            let frame = PhysFrame { grid, ..frame };
            return pipes.frame(ctx, &live.work, &frame, STEPS_PER_SUBMIT, &mut between);
        };
        let still = grid.map(|g| PhysGrid {
            push: 0.0,
            heat: 0.0,
            ..g
        });
        let frame = PhysFrame {
            grid: still,
            ..frame
        };
        pipes.trace(
            ctx,
            &live.work,
            &frame,
            STEPS_PER_SUBMIT,
            &mut between,
            traced,
        )
    });
    if traced.is_some() {
        return done.then_some((next, plan.settings, splits));
    }
    if !done {
        super::phys_air::spoilt(ctx, air);
    }
    if done && alone {
        let grid = super::phys_air::step(
            ctx,
            src,
            air,
            walk.clock.frame,
            next.clock.frame,
            &plan,
            &[(&live.work.state, live.work.cap)],
        );
        spend(ctx, work, grid);
    }
    done.then_some((next, plan.settings, splits))
}

fn walked(
    ctx: &GpuContext,
    src: &Source<'_>,
    name: &[u8; 32],
    target: i64,
    map: Option<&Map>,
) -> Option<(Arc<PhysWork>, Walk, Living)> {
    let first = settings_at(src, 0)?;
    let timing = emit_plan::timing(src.comp.frame_rate, &first);
    let target = target.max(Walk::start(&timing).clock.frame);
    let blur = src.comp.motion_blur;
    let blurred = blur.enabled && src.layer.switches.motion_blur && first.drawn_as == 0;
    let at = maps::parts_in(src, &settings_at(src, target).unwrap_or(first));
    let pipes = pipes_for(ctx, blurred, Some(at))?;
    let mut live = take_live(ctx, name, cap_of(src, &first))?;
    start_from(ctx, src, &mut live, target, &timing);
    let mut work = 0u64;
    let began = web_time::Instant::now();
    let from = live.walk.map_or(target, |w| w.clock.frame);
    loop {
        let Some(walk) = live.walk else {
            give_back(ctx, live);
            return None;
        };
        if walk.clock.frame >= target {
            break;
        }
        if began.elapsed().as_millis() >= SAY_WALKING_AFTER_MS {
            let done = (walk.clock.frame - from) as f32;
            crate::profile::report_walk(done / (target - from).max(1) as f32);
        }
        let next = (!crate::cancel::requested())
            .then(|| {
                frame_on(
                    ctx,
                    &pipes,
                    src,
                    &timing,
                    &mut live,
                    map,
                    &mut work,
                    &crate::cancel::requested,
                    (name, true),
                )
            })
            .flatten();
        let Some(next) = next else {
            if crate::cancel::requested() {
                crate::cancel::cut_short();
            }
            give_back(ctx, live);
            return None;
        };
        live.walk = Some(next);
        if next.clock.frame % KEEP_EVERY == 0 {
            keep(ctx, &mut live);
        }
    }
    let shown = target + super::phys_box::offset_frames(src);
    super::alive::note(
        ctx,
        (src.inst.id, shown),
        &live.work.state,
        began,
        target - from,
    );
    let work = Arc::clone(&live.work);
    let walk = live.walk;
    let living = live.living.clone();
    if let Some(w) = walk {
        let air = super::phys_air::reach(ctx, name, w.clock.frame);
        let place = super::alive::Place {
            time: w.clock.time,
            air,
        };
        super::alive::placed(src.inst.id, shown, place);
    }
    give_back(ctx, live);
    Some((work, walk?, living))
}

pub(crate) fn walked_at(
    ctx: &GpuContext,
    src: &Source<'_>,
    t: f64,
    picture: Option<maps::Picture<'_>>,
) -> Option<Walked> {
    if t.is_nan() || t < 0.0 {
        return None;
    }
    let _reads = reads::scope();
    let map = map_of(ctx, src, t, picture);
    let frame = (t / src.dt + 1e-6).floor() as i64;
    let walked = walk_with(ctx, src, frame, map)?;
    super::ahead::note(ctx, src, &walked, frame);
    Some(walked)
}

pub(super) fn walk_with(
    ctx: &GpuContext,
    src: &Source<'_>,
    frame: i64,
    map: Option<Map>,
) -> Option<Walked> {
    let _reads = reads::scope();
    let before = ctx.frames_undrawable();
    let walked = walk_on(ctx, src, frame, map);
    if walked.is_none() && ctx.frames_undrawable() == before {
        if let Some(first) = settings_at(src, 0) {
            let (cap, hist) = cap_of(src, &first);
            refuse(ctx, PhysWork::refusal(ctx, cap, hist));
        }
    }
    walked
}

fn walk_on(ctx: &GpuContext, src: &Source<'_>, frame: i64, map: Option<Map>) -> Option<Walked> {
    if map.is_none() {
        if let Some(joint) = super::joint::of(src) {
            let (work, walk, living) = super::joint::walked(ctx, &joint, frame)?;
            let (name, air) = joint.me();
            return Some(Walked {
                work,
                walk,
                living,
                name,
                air,
                map,
            });
        }
    }
    let name = named(name_of(src), map.as_ref());
    let (work, walk, living) = walked(ctx, src, &name, frame, map.as_ref())?;
    Some(Walked {
        work,
        walk,
        living,
        name,
        air: name,
        map,
    })
}

pub fn walk_to(
    ctx: &GpuContext,
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    frame: i64,
) -> Option<Arc<PhysWork>> {
    let _reads = reads::scope();
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    if let Some(joint) = super::joint::of(&src) {
        return super::joint::walked(ctx, &joint, frame).map(|(work, ..)| work);
    }
    walked(ctx, &src, &name_of(&src), frame, None).map(|(work, ..)| work)
}

pub fn bake_walk(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(), AnalysisError> {
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)
        .ok_or(AnalysisError::Unreadable)?;
    let (first, end) = bake::frames_shown(&src);
    if end <= first {
        return Err(AnalysisError::NoFrames);
    }
    let total = (end - first) as usize;
    report(Progress::Tracking { done: 0, total });
    let _kept = super::DropAfterCard;
    let ctx = GpuContext::headless().map_err(|_| AnalysisError::Unreadable)?;
    let name = name_of(&src);
    let s = settings_at(&src, 0).ok_or(AnalysisError::Unreadable)?;
    let timing = emit_plan::timing(src.comp.frame_rate, &s);
    let pipes = PhysPipes::new(&ctx, &emit_plan::kernel_words());
    let mut live = fresh(&ctx, name, cap_of(&src, &s)).ok_or(AnalysisError::TooBig)?;
    let dir = bake::start_dir(effect, &name).ok_or(AnalysisError::Unreadable)?;
    let mut walk = Walk::start(&timing);
    live.walk = Some(walk);
    if !super::phys_air::at(&ctx, &src, &name, walk.clock.frame, walk.clock.frame) {
        return Err(AnalysisError::TooBig);
    }
    let stop = || cancel.load(Ordering::Relaxed);
    let mut writer = bake::Writer::default();
    let mut work = 0u64;
    while walk.clock.frame < end {
        if stop() {
            return Err(AnalysisError::Cancelled);
        }
        report(Progress::Tracking {
            done: (walk.clock.frame - first).max(0) as usize,
            total,
        });
        walk = frame_on(
            &ctx,
            &pipes,
            &src,
            &timing,
            &mut live,
            None,
            &mut work,
            &stop,
            (&name, true),
        )
        .ok_or_else(|| {
            if stop() {
                AnalysisError::Cancelled
            } else {
                AnalysisError::Unreadable
            }
        })?;
        live.walk = Some(walk);
        let frame = walk.clock.frame;
        if frame % KEEP_EVERY == 0 && frame + KEEP_EVERY > first {
            let bytes = live.work.read(&ctx).ok_or(AnalysisError::Unreadable)?;
            super::phys_air::bake(&ctx, &dir, &name, frame);
            if writer.write_phys(&dir, &walk, &bytes)? {
                break;
            }
        }
    }
    report(Progress::Tracking { done: total, total });
    Ok(())
}

pub(crate) fn emitter_picture(aux: crate::gpufx::AuxSlot<'_>) -> Option<maps::Picture<'_>> {
    use lumit_core::fx::effects::particulate::Particulate as P;
    use lumit_core::fx::registry::EffectMetadata;
    let at = <P as EffectMetadata>::SCHEMA
        .layer_inputs()
        .position(|row| row == "physical_emitter_layer");
    let picture = at.and_then(|at| aux.layer_inputs().get(at)?.as_ref())?;
    let size = picture
        .size
        .unwrap_or([picture.tex.width() as f32, picture.tex.height() as f32]);
    Some(maps::Picture {
        tex: &picture.tex,
        size,
        name: picture.name,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_layer(
    ctx: &GpuContext,
    src: &Source<'_>,
    aux: crate::gpufx::AuxSlot<'_>,
    base: &wgpu::Texture,
    s: &Settings,
    (t, at): (f64, f64),
    eye: &lumit_gpu::fx::phys_draw::Pose,
    (f_px, centre): (f32, [f32; 2]),
) -> Option<(wgpu::Texture, [[f64; 3]; 4])> {
    if s.layer_shown == 0 || !maps::wanted(s) {
        return None;
    }
    let picture = emitter_picture(aux)?;
    let q = maps::quad(src, Some(picture.size), t, maps::ppm_at(src, t), [0.0; 3]);
    if q[3] <= 0.0 || q[7] <= 0.0 {
        return None;
    }
    let corner = |u: f32, v: f32| {
        let p: [f32; 3] =
            std::array::from_fn(|k| q[k] + q[4 + k] * (q[3] * u) + q[8 + k] * (q[7] * v));
        let d: [f32; 3] = std::array::from_fn(|k| p[k] - eye.pos[k]);
        let dot = |a: [f32; 3]| a[0] * d[0] + a[1] * d[1] + a[2] * d[2];
        let z = dot(eye.fwd);
        (z > 1e-6).then(|| {
            [
                f64::from(f_px * dot(eye.right) / z + centre[0]),
                f64::from(centre[1] - f_px * dot(eye.up) / z),
                f64::from(z),
            ]
        })
    };
    let corners = [
        corner(0.0, 0.0)?,
        corner(1.0, 0.0)?,
        corner(1.0, 1.0)?,
        corner(0.0, 1.0)?,
    ];
    let inv = maps::unsquare(corners.map(|[x, y, _]| [x, y]))?;
    let start = s.births_from.max(-10_000.0);
    let wearing = s.layer_shown == 2 && s.births_until < 100_000.0 && s.births_until > start;
    let progress = if wearing {
        ((at as f32 - start) / (s.births_until - start)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sweep = u32::try_from(s.sweep_from).unwrap_or(0);
    let bbox = if wearing && sweep >= 1 {
        map_of(ctx, src, t, Some(picture)).map_or([0.0, 1.0, 0.0, 1.0], |m| m.bbox())
    } else {
        [0.0, 1.0, 0.0, 1.0]
    };
    let d = lumit_gpu::fx::phys_map::LayerDraw {
        inv,
        wear: [
            if wearing { 2.0 } else { 1.0 },
            progress,
            s.wear_softness.clamp(0.01, 1.0),
            s.sweep_width.max(0.001),
        ],
        bbox,
        seed: [
            (s.seed as u32)
                .wrapping_mul(0x9E37_79B1)
                .wrapping_add(0x0051_ED27),
            sweep,
            0,
            0,
        ],
        ..Default::default()
    };
    let drawn = map_pipe(ctx)?.draw(ctx, base, picture.tex, &d)?;
    Some((drawn, corners))
}
