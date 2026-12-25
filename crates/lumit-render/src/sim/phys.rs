use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_budget::Tier;
use lumit_core::fx::phys::emit_plan::{self, Plan, Pose, Walk};
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::timeline::{Clock, Timing};
use lumit_core::fx::points::trails::Trails;
use lumit_core::fx::points::{burst_count, Burst};
use lumit_core::model::Document;
use lumit_gpu::fx::phys_map::PhysMap;
use lumit_gpu::fx::phys_pipes::{
    PhysPipes, STEP_BEHAVIOURS, STEP_CONVERGE, STEP_EVENTS, STEP_FLIGHT, STEP_FORCES,
};
use lumit_gpu::fx::phys_sim::{PhysFrame, PhysGrid, PhysLaunch, PhysWork};
use lumit_gpu::fx::phys_trace::Traced;
use lumit_gpu::GpuContext;
use uuid::Uuid;

use super::maps::{self, Map};
use super::{bake, state_name, with_store, Source, KEEP_EVERY, KEPT_BYTES, SAY_WALKING_AFTER_MS};
use crate::track::{AnalysisError, Progress};

const STEPS_PER_SUBMIT: u64 = 16_000_000;

pub(super) struct Kept {
    pub(super) buffer: Arc<lumit_gpu::fx::kept::Kept>,
    pub(super) walk: Walk,
}

impl lumit_cache::ByteSized for Kept {
    fn byte_size(&self) -> usize {
        self.buffer.size() as usize
    }
}

pub(super) struct Live {
    name: [u8; 32],
    pub(super) work: Arc<PhysWork>,
    pub(super) walk: Option<Walk>,
    back: web_time::Instant,
}

pub(crate) struct Walked {
    pub(crate) work: Arc<PhysWork>,
    walk: Walk,
    pub(super) name: [u8; 32],
    air: [u8; 32],
    pub(super) map: Option<Map>,
}

impl Walked {
    pub(crate) fn time(&self) -> f64 {
        self.walk.clock.time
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
    kept: lumit_cache::ByteLru<u128, Kept>,
    unspilled: std::collections::VecDeque<([u8; 32], i64)>,
    pub(super) ahead: Vec<super::ahead::Note>,
    live: Vec<Live>,
    pipes: Option<Arc<PhysPipes>>,
    soon: Option<super::soon::Soon<PhysPipes>>,
    map_pipes: Vec<Arc<PhysMap>>,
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
            pipes: None,
            soon: None,
            map_pipes: Vec::new(),
        }
    }

    pub(super) fn clear_kept(&mut self) {
        self.kept.clear();
        self.unspilled.clear();
    }

    pub(super) fn evict_cold_half(&mut self) {
        let _ = self.kept.evict_cold_half();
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
    let now = src.inputs(lt)?;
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
    Some(s)
}

pub(crate) fn map_pipe(ctx: &GpuContext) -> Option<Arc<PhysMap>> {
    let kept = with_store(ctx, |s| s.phys.map_pipes.clone()).unwrap_or_default();
    kept.into_iter().find(|p| p.made_for(ctx)).or_else(|| {
        let made = Arc::new(PhysMap::new(ctx));
        with_store(ctx, |s| s.phys.map_pipes.push(Arc::clone(&made))).map(|()| made)
    })
}

fn map_of(
    ctx: &GpuContext,
    src: &Source<'_>,
    t: f64,
    picture: Option<(&wgpu::Texture, [f32; 2])>,
) -> Option<Map> {
    let (picture, size) = picture?;
    let s = settings_at(src, (t / src.dt + 1e-6).floor() as i64)?;
    if !maps::wanted(&s) || maps::emitter(src).is_none() {
        return None;
    }
    let pipe = map_pipe(ctx)?;
    maps::read(ctx, &pipe, picture, size, &s, src)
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

pub(super) fn cap_of(src: &Source<'_>, s: &Settings) -> (u32, u32) {
    let hist = u32::try_from(s.ribbon_points).unwrap_or(0);
    let hist = if hist >= 2 { hist } else { 0 };
    let most = u64::try_from(s.most_alive.max(1)).unwrap_or(1);
    let cap = super::alive::most(src, s).map_or(most, |n| n.clamp(1, most));
    (u32::try_from(cap).unwrap_or(u32::MAX), hist)
}

pub(super) fn spend(ctx: &GpuContext, work: &mut u64, steps: u64) {
    *work += steps;
    if *work >= STEPS_PER_SUBMIT {
        *work = 0;
        ctx.flush();
        ctx.device.poll(wgpu::Maintain::Wait);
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
    refusal: impl FnOnce() -> (u64, u64),
) -> Option<T> {
    let made = ctx.made(&make).or_else(|| {
        super::clear_kept_on(ctx);
        ctx.made(&make)
    });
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
    let make = || PhysWork::new(ctx, cap, hist);
    let work = ctx.made(make).or_else(|| {
        super::clear_kept_on(ctx);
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
    let _ = with_store(ctx, |s| s.phys.live.insert(0, live));
    let_go(ctx);
}

pub(super) fn let_go(ctx: &GpuContext) {
    let most = ctx.ledger().budget(Tier::Vram) / 2;
    let exporting = crate::model::stop_flag().is_some();
    let _ = with_store(ctx, |s| {
        let mut bytes = 0;
        let mut first = true;
        s.phys.live.retain(|l| {
            bytes += l.work.bytes();
            let fresh = exporting || l.back.elapsed() < LIVE_UNUSED;
            let stays = first || (bytes <= most && fresh);
            first = false;
            stays
        });
    });
}

const UNSPILLED: usize = 4096;

const LIVE_UNUSED: std::time::Duration = std::time::Duration::from_secs(10);

fn file_of(frame: i64) -> String {
    format!("{frame}.sim")
}

pub(super) fn keep(ctx: &GpuContext, live: &Live) {
    let Some(walk) = live.walk else {
        return;
    };
    if !matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy) {
        return;
    }
    let Some(buffer) = super::kept_in(ctx, |pool| live.work.keep(ctx, pool)) else {
        return;
    };
    let buffer = Arc::new(buffer);
    let at = state_name(&live.name, walk.clock.frame);
    let _ = with_store(ctx, |s| {
        s.phys.kept.insert(at, Kept { buffer, walk });
        s.phys.unspilled.push_back((live.name, walk.clock.frame));
        if s.phys.unspilled.len() > UNSPILLED {
            s.phys.unspilled.pop_front();
        }
    });
}

pub(super) fn spill_one(ctx: &GpuContext) -> bool {
    if !super::spill::on() {
        let _ = with_store(ctx, |s| s.phys.unspilled.clear());
        return false;
    }
    loop {
        if super::spill::full() {
            return with_store(ctx, |s| !s.phys.unspilled.is_empty()).unwrap_or(false);
        }
        let Some((name, frame)) = with_store(ctx, |s| s.phys.unspilled.pop_back()).flatten() else {
            return false;
        };
        let file = file_of(frame);
        if !super::spill::wanted(&name, &file) {
            continue;
        }
        let kept = with_store(ctx, |s| {
            let kept = s.phys.kept.peek(&state_name(&name, frame))?;
            Some((Arc::clone(&kept.buffer), kept.walk))
        });
        let Some((buffer, walk)) = kept.flatten() else {
            continue;
        };
        if let Some(bytes) = super::spill::read_back(ctx, &buffer) {
            super::spill::write(&name, file, move || bake::pack_phys(&walk, &bytes));
        }
        return true;
    }
}

pub(super) fn kept_frames(
    ctx: &GpuContext,
    name: &[u8; 32],
    (frame, from): (i64, i64),
    disk: bool,
) -> Vec<i64> {
    let top = frame.div_euclid(KEEP_EVERY) * KEEP_EVERY;
    let on_disk = if disk {
        super::spill::frames(name, ".sim")
    } else {
        Vec::new()
    };
    with_store(ctx, |s| {
        (0..)
            .map(|i| top - i * KEEP_EVERY)
            .take_while(|k| *k >= from)
            .filter(|k| {
                s.phys.kept.peek(&state_name(name, *k)).is_some()
                    || on_disk.binary_search(k).is_ok()
            })
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn kept_at(
    ctx: &GpuContext,
    name: &[u8; 32],
    frame: i64,
    work: &PhysWork,
) -> Option<Kept> {
    let at = state_name(name, frame);
    let held = with_store(ctx, |s| {
        s.phys.kept.get(&at).map(|kept| Kept {
            buffer: Arc::clone(&kept.buffer),
            walk: kept.walk,
        })
    })
    .flatten();
    if held.is_some() {
        return held;
    }
    let file = super::spill::read(name, &file_of(frame))?;
    let (walk, bytes) = bake::unpack_phys(&file, work.state.size())?;
    let each =
        lumit_gpu::fx::phys_sim::PART_BYTES + lumit_gpu::fx::phys_sim::hist_bytes(1, work.hist);
    let rows = (bytes.len() as u64).checked_sub(lumit_gpu::fx::phys_sim::HEAD_BYTES)?;
    if walk.clock.frame != frame || rows % each != 0 {
        return None;
    }
    let buffer = super::kept_in(ctx, |(pool, most)| pool.take(ctx, bytes.len() as u64, most))?;
    ctx.flush();
    ctx.queue.write_buffer(buffer.buffer(), buffer.at(), &bytes);
    let buffer = Arc::new(buffer);
    if matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy) {
        let kept = Kept {
            buffer: Arc::clone(&buffer),
            walk,
        };
        let _ = with_store(ctx, |s| s.phys.kept.insert(at, kept));
    }
    Some(Kept { buffer, walk })
}

fn start_from(ctx: &GpuContext, src: &Source<'_>, live: &mut Live, target: i64, start: Walk) {
    let first = start.clock.frame;
    let air_at = |k: i64| super::phys_air::at(ctx, src, &live.name, k, first);
    let here = live.walk.filter(|w| w.clock.frame <= target);
    let above = here.map_or(first - 1, |w| w.clock.frame);
    let kept = kept_frames(ctx, &live.name, (target, above + 1), false)
        .into_iter()
        .find_map(|k| kept_at(ctx, &live.name, k, &live.work).filter(|_| air_at(k)));
    let reached = if let Some(kept) = kept {
        live.work.restore(ctx, &kept.buffer);
        live.walk = Some(kept.walk);
        Some(kept.walk.clock.frame)
    } else {
        here.map(|w| w.clock.frame).filter(|r| air_at(*r))
    };
    if reached.is_none_or(|r| target - r > KEEP_EVERY) {
        let after = reached.map_or(first, |r| r + 1);
        let spilled = kept_frames(ctx, &live.name, (target, after), true)
            .into_iter()
            .find_map(|k| kept_at(ctx, &live.name, k, &live.work).filter(|_| air_at(k)));
        if let Some(kept) = spilled {
            live.work.restore(ctx, &kept.buffer);
            live.walk = Some(kept.walk);
            return;
        }
        let most = live.work.state.size();
        if let Some((walk, bytes)) =
            bake::nearest_phys(src.inst.id, &live.name, target, reached, most)
        {
            if air_at(walk.clock.frame) {
                if live.work.write(ctx, &bytes) {
                    live.walk = Some(walk);
                    return;
                }
                live.walk = None;
            }
        }
    }
    if live.walk.is_none() || reached.is_none() {
        live.work.clear(ctx);
        air_at(first);
        live.walk = Some(start);
    }
}

fn bursts(src: &Source<'_>, clock: Clock) -> Vec<emit_plan::Burst> {
    let rows = |f: i64| {
        src.inputs(f as f64 * src.dt)
            .map(|i| i.rows.physical_emitter)
    };
    let Some(e) = (clock.frame >= 0).then(|| rows(clock.frame)).flatten() else {
        return Vec::new();
    };
    let high = Burst::from_code(e.burst_mode) == Burst::Trigger
        && clock.frame > 0
        && rows(clock.frame - 1).is_some_and(|b| b.emit_trigger > 0.5);
    let count = burst_count(
        e.burst_mode,
        e.emit_burst_count,
        e.emit_burst_interval,
        clock.frame - (f64::from(e.begin_at.max(0.0)) / src.dt).ceil() as i64,
        e.emit_trigger > 0.5 && !high,
    );
    (count > 0)
        .then_some(emit_plan::Burst {
            at: clock.time,
            count,
            mode: 0,
        })
        .into_iter()
        .collect()
}

fn poses(plan: &Plan) -> [[[f32; 4]; 4]; 2] {
    let four = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
    plan.poses
        .map(|p: Pose| [four(p.pos), four(p.dir), four(p.axis), four(p.end)])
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
    live: &Live,
    map: Option<&Map>,
    work: &mut u64,
    stop: &dyn Fn() -> bool,
    air: (&[u8; 32], bool),
) -> Option<Walk> {
    #[cfg(feature = "test-fixtures")]
    super::WALKED.with(|w| w.set(w.get() + 1));
    stepped(ctx, pipes, src, timing, live, map, work, stop, air, None)
}

pub(crate) fn trace(
    ctx: &GpuContext,
    src: &Source<'_>,
    walked: &Walked,
    traced: &Traced<'_>,
    flush: &mut dyn FnMut(),
) -> bool {
    let (Some(pipes), Some(first)) = (pipes(ctx), settings_at(src, 0)) else {
        return false;
    };
    let timing = emit_plan::timing(src.comp.frame_rate, &first);
    let live = Live {
        name: walked.name,
        work: Arc::clone(&walked.work),
        walk: Some(walked.walk),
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
) -> Option<Walk> {
    let (traced, mut flush) = trace.unzip();
    let walk = live.walk?;
    let s = settings_at(src, walk.clock.frame)?;
    let (next, plan) = walk.next(timing, s, &bursts(src, walk.clock), live.work.cap);
    let step = pipes.step(maps::parts_in(src, &plan.settings), stop)?;
    let mut launches = launches(&plan);
    let from = walk.clock.frame.max(0) as f64 * src.dt;
    let span = plan.span.end - plan.span.begin;
    let (cards, masks) = super::colliders::cards(src, from, from + src.dt, span);
    let (solids, mut solid_words) = super::colliders::solids(ctx, src, from, from + src.dt);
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
            maps::quad(src, map.map(|m| m.size), from, ppm, plan.poses[0].pos),
            maps::quad(
                src,
                map.map(|m| m.size),
                from + src.dt,
                ppm,
                plan.poses[1].pos,
            ),
        ],
        maps::bursts(&plan),
        &trace,
    );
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
        poses: poses(&plan),
        launches: &launches,
        bound: plan.bound,
        colliders: &cards,
        masks: &masks,
        map: &map_words,
        spawn: emit_plan::spawns(&plan.settings, !cards.is_empty() || !solids.is_empty()),
        flock: plan.settings.flock[0] > 0.0,
        solids: &solids,
        follow: maps::follow(src, plan.settings.shape, &trace, &mut solid_words),
        solid_words: &solid_words,
        ppm: ppm as f32,
        grid: None,
        step: &step,
    };
    let at = walk.clock.frame;
    let done = super::phys_air::with_grid(ctx, air, at, &plan, |grid| {
        if grid.is_none() && plan.settings.atmos_model != 0 {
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
        return done.then_some(next);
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
    done.then_some(next)
}

fn walked(
    ctx: &GpuContext,
    src: &Source<'_>,
    name: &[u8; 32],
    target: i64,
    map: Option<&Map>,
) -> Option<(Arc<PhysWork>, Walk)> {
    let first = settings_at(src, 0)?;
    let timing = emit_plan::timing(src.comp.frame_rate, &first);
    let start = Walk::start(&timing);
    let target = target.max(start.clock.frame);
    let blur = src.comp.motion_blur;
    let blurred = blur.enabled && src.layer.switches.motion_blur && first.drawn_as == 0;
    let at = maps::parts_in(src, &settings_at(src, target).unwrap_or(first));
    let pipes = pipes_for(ctx, blurred, Some(at))?;
    let mut live = take_live(ctx, name, cap_of(src, &first))?;
    start_from(ctx, src, &mut live, target, start);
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
                    &live,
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
            keep(ctx, &live);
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
    if let Some(w) = walk {
        let air = super::phys_air::reach(ctx, name, w.clock.frame);
        let place = super::alive::Place {
            time: w.clock.time,
            air,
        };
        super::alive::placed(src.inst.id, shown, place);
    }
    give_back(ctx, live);
    Some((work, walk?))
}

pub(crate) fn walked_at(
    ctx: &GpuContext,
    src: &Source<'_>,
    t: f64,
    picture: Option<(&wgpu::Texture, [f32; 2])>,
) -> Option<Walked> {
    if t.is_nan() || t < 0.0 {
        return None;
    }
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
    if map.is_none() {
        if let Some(joint) = super::joint::of(src) {
            let (work, walk) = super::joint::walked(ctx, &joint, frame)?;
            let (name, air) = joint.me();
            return Some(Walked {
                work,
                walk,
                name,
                air,
                map,
            });
        }
    }
    let name = named(name_of(src), map.as_ref());
    let (work, walk) = walked(ctx, src, &name, frame, map.as_ref())?;
    Some(Walked {
        work,
        walk,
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
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    if let Some(joint) = super::joint::of(&src) {
        return super::joint::walked(ctx, &joint, frame).map(|(work, _)| work);
    }
    walked(ctx, &src, &name_of(&src), frame, None).map(|(work, _)| work)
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
    let ctx = GpuContext::headless().map_err(|_| AnalysisError::Unreadable)?;
    let name = name_of(&src);
    let s = settings_at(&src, 0).ok_or(AnalysisError::Unreadable)?;
    let timing = emit_plan::timing(src.comp.frame_rate, &s);
    let pipes = PhysPipes::new(&ctx, &emit_plan::kernel_words());
    let mut live = fresh(&ctx, name, cap_of(&src, &s)).ok_or(AnalysisError::TooBig)?;
    let dir = bake::start_dir(effect, &name).ok_or(AnalysisError::Unreadable)?;
    let mut walk = Walk::start(&timing);
    live.walk = Some(walk);
    super::phys_air::at(&ctx, &src, &name, walk.clock.frame, walk.clock.frame);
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
            &live,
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

pub(crate) fn emitter_picture<'a>(
    aux: crate::gpufx::AuxSlot<'a>,
) -> Option<(&'a wgpu::Texture, [f32; 2])> {
    use lumit_core::fx::effects::particulate::Particulate as P;
    use lumit_core::fx::registry::EffectMetadata;
    let at = <P as EffectMetadata>::SCHEMA
        .layer_inputs()
        .position(|row| row == "physical_emitter_layer");
    let picture = at.and_then(|at| aux.layer_inputs().get(at)?.as_ref())?;
    let size = picture
        .size
        .unwrap_or([picture.tex.width() as f32, picture.tex.height() as f32]);
    Some((&picture.tex, size))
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
) -> Option<wgpu::Texture> {
    if s.layer_shown == 0 || !maps::wanted(s) {
        return None;
    }
    let (picture, size) = emitter_picture(aux)?;
    let q = maps::quad(src, Some(size), t, maps::ppm_at(src, t), [0.0; 3]);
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
            ]
        })
    };
    let inv = maps::unsquare([
        corner(0.0, 0.0)?,
        corner(1.0, 0.0)?,
        corner(1.0, 1.0)?,
        corner(0.0, 1.0)?,
    ])?;
    let start = s.births_from.max(-10_000.0);
    let wearing = s.layer_shown == 2 && s.births_until < 100_000.0 && s.births_until > start;
    let progress = if wearing {
        ((at as f32 - start) / (s.births_until - start)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sweep = u32::try_from(s.sweep_from).unwrap_or(0);
    let bbox = if wearing && sweep >= 1 {
        map_of(ctx, src, t, Some((picture, size))).map_or([0.0, 1.0, 0.0, 1.0], |m| m.bbox())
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
    map_pipe(ctx)?.draw(ctx, base, picture, &d)
}
