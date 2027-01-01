use std::sync::{Arc, Mutex, Weak};

use lumit_budget::Tier;
use lumit_core::fx::phys::emit_plan::{self, Plan, Walk};
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::twin;
use lumit_gpu::fx::phys_grid::flow::{flow_seeds, FlowDraw, FlowPass, FlowPipeline, FLOW_STEPS};
use lumit_gpu::fx::phys_grid::{
    air_steps, follow_shift, up_of, AirFrame, AirPipelines, AirScene, AirSettings, AirWork,
    GridSize, Solve,
};
use lumit_gpu::fx::phys_sim::PhysGrid;
use lumit_gpu::GpuContext;
use wgpu::util::DeviceExt;

use super::{state_name, Source, KEEP_EVERY};

const KEPT_BYTES: u64 = 1 << 30;
const LIVE_BYTES: u64 = 1 << 30;
const MAGIC: &[u8; 8] = b"LUMAIR02";
const HEAD: usize = 8 + 8 + 3 * 8 + 4 + 3 * 4;
const STATE_BYTES_PER_CELL: u64 = 20;
const DEPOSIT_BYTES_PER_CELL: u64 = 32;
const CELL_STEP_COST: u64 = 8;

struct Kept {
    buffer: Arc<lumit_gpu::fx::kept::Kept>,
    size: GridSize,
    origin: [f32; 3],
}

impl lumit_cache::ByteSized for Kept {
    fn byte_size(&self) -> usize {
        self.buffer.size() as usize
    }
}

struct Live {
    name: [u8; 32],
    frame: i64,
    work: Option<AirWork>,
    back: web_time::Instant,
}

struct Store {
    ledger: Weak<lumit_budget::Ledger>,
    card: Weak<std::sync::atomic::AtomicU64>,
    pipes: Option<Arc<AirPipelines>>,
    flow: Option<Arc<FlowPipeline>>,
    kept: lumit_cache::ByteLru<u128, Kept>,
    unspilled: std::collections::VecDeque<([u8; 32], i64)>,
    live: Vec<Live>,
}

static STORES: Mutex<Vec<Store>> = Mutex::new(Vec::new());

fn with_store<R>(ctx: &GpuContext, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut stores = STORES.lock().ok()?;
    stores.retain(|s| s.card.strong_count() > 0);
    let at = Arc::as_ptr(ctx.ledger());
    if !stores.iter().any(|s| s.ledger.as_ptr() == at) {
        let budget = ctx.ledger().budget(Tier::Vram) / 8;
        let mut kept = lumit_cache::ByteLru::new(KEPT_BYTES.min(budget) as usize);
        kept.account_against(Arc::clone(ctx.ledger()), Tier::Vram);
        stores.push(Store {
            ledger: Arc::downgrade(ctx.ledger()),
            card: ctx.card(),
            pipes: None,
            flow: None,
            kept,
            unspilled: std::collections::VecDeque::new(),
            live: Vec::new(),
        });
    }
    stores.iter_mut().find(|s| s.ledger.as_ptr() == at).map(f)
}

fn pipes(ctx: &GpuContext) -> Option<Arc<AirPipelines>> {
    if let Some(pipes) = with_store(ctx, |s| s.pipes.clone()).flatten() {
        return Some(pipes);
    }
    let made = Arc::new(AirPipelines::new(ctx));
    with_store(ctx, |s| Arc::clone(s.pipes.get_or_insert(made)))
}

fn flow_pipe(ctx: &GpuContext) -> Option<Arc<FlowPipeline>> {
    if let Some(flow) = with_store(ctx, |s| s.flow.clone()).flatten() {
        return Some(flow);
    }
    let made = Arc::new(FlowPipeline::new(ctx));
    with_store(ctx, |s| Arc::clone(s.flow.get_or_insert(made)))
}

pub(crate) struct FlowTarget<'a> {
    pub light: &'a wgpu::Buffer,
    pub view: &'a wgpu::Buffer,
    pub particles: &'a wgpu::Buffer,
    pub cap: u32,
    pub t: f64,
    pub sim_t: f32,
}

pub(crate) fn flow(ctx: &GpuContext, src: &Source<'_>, to: &FlowTarget<'_>) -> Option<()> {
    let frame = (to.t / src.dt + 1e-6).floor() as i64;
    let s = settings_at(src, frame)?;
    let timing = emit_plan::timing(src.comp.frame_rate, &s);
    let (_, plan) = Walk::start(&timing).next(&timing, s, &[], 1);
    let s = &plan.settings;
    let pose = emit_plan::pose(s, f64::from(to.sim_t));
    let (draw, pipes) = (flow_pipe(ctx)?, pipes(ctx)?);
    let live = take(ctx, &super::joint::air_name(src));
    let air = live
        .as_ref()
        .filter(|l| l.frame == frame && s.atmos_model != 0)
        .and_then(|l| l.work.as_ref());
    let reach = air.map(AirWork::reach).unwrap_or_else(|| {
        let mut lo = pose.pos.map(|c| c - 0.25);
        let mut hi = pose.pos.map(|c| c + 0.25);
        if let Some([plo, phi]) = pipes.bounds(ctx, to.particles, to.cap) {
            for i in 0..3 {
                let m = (phi[i] - plo[i]) * 0.1;
                lo[i] = lo[i].min(plo[i] - m);
                hi[i] = hi[i].max(phi[i] + m);
            }
        }
        [lo, hi]
    });
    let seeds = flow_seeds(reach, s.flow_lines);
    let four = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let args = FlowPass {
        origin: four(seeds.origin, s.flow_length),
        cell: four(seeds.cell, to.sim_t),
        seeds: [seeds.count[0], seeds.count[1], seeds.count[2], FLOW_STEPS],
        grid: air.map_or([0.0; 4], |w| four(w.origin, 1.0 / w.size.h)),
        cells: air.map_or([0; 4], |w| {
            [w.size.cells[0], w.size.cells[1], w.size.cells[2], 1]
        }),
        detail: [s.atmos_fine, 1.0 / s.atmos_fine_size.max(0.003), 0.0, 0.0],
        at: four(pose.pos, 0.0),
        axis: four(pose.axis, 0.0),
        hash: [plan.derived.seed_hash, 0, 0, 0],
    };
    let target = FlowDraw {
        light: to.light,
        view: to.view,
        wind: plan.air_bytes(),
        derived: plan.derived_bytes(),
        air,
    };
    draw.draw(ctx, &args, &target);
    if let Some(live) = live {
        give_back(ctx, live);
    }
    Some(())
}

fn settings_at(src: &Source<'_>, frame: i64) -> Option<Settings> {
    let lt = frame.max(0) as f64 * src.dt;
    Some(
        super::reads::inputs(src, lt)?
            .rows
            .physical_settings_with(1.0, &super::forces::placed(src, lt)),
    )
}

fn air_settings(plan: &Plan) -> AirSettings {
    let s = &plan.settings;
    let d = &plan.derived;
    AirSettings {
        hz: s.atmos_step_rate,
        density: s.atmos_density,
        ambient: s.atmos_kelvin,
        gravity: d.gravity_len,
        buoyancy: s.atmos_lift,
        up: up_of(s.atmos_rise_axis, s.gravity),
        floor: (s.floor_on != 0).then_some(s.floor_height),
        source: s.atmos_heat_source,
        source_window: [s.births_from, s.births_until],
        source_radius: s.atmos_heat_source_size,
        source_flicker: s.atmos_heat_flicker,
        wake: s.atmos_wake,
        blast: s.atmos_blast,
        blast_radius: s.atmos_blast_radius,
        blast_time: s.atmos_blast_secs,
        cooling: s.atmos_cooling,
        damping: s.atmos_damping,
        stir: s.atmos_stir,
        stir_scale: s.atmos_stir_size,
        stir_evolve: s.churn_evolve,
        stir_decay: s.atmos_stir_fade,
        settle_secs: s.settle_secs,
        start_agitation: s.start_agitation,
        swirl: s.atmos_swirls,
        push: s.atmos_push,
        heat: s.atmos_heat,
        forces: s.atmos_forces,
        obstacle_push: s.atmos_obstacles,
        solve: if s.atmos_solve == 1 {
            Solve::Exact
        } else {
            Solve::Fast
        },
        seed: d.seed_hash,
    }
}

fn step_on(
    pipes: &AirPipelines,
    ctx: &GpuContext,
    src: &Source<'_>,
    at: i64,
    work: &mut AirWork,
    plan: &Plan,
) -> u64 {
    let span = plan.span.end - plan.span.begin;
    let frame = AirFrame {
        t: plan.span.begin as f32,
        dt: span as f32,
        start: plan.settings.births_from,
        emitter: plan.poses.map(|p| p.pos),
    };
    let (s, d) = (&plan.settings, &plan.derived);
    let wind = [d.wind[0], d.wind[1], d.wind[2]];
    let gusty = |t, c| twin::gust(c, t, wind, s.gusts, s.gust_rate, d.seed_hash);
    let (size, origin) = (work.size, work.origin);
    let settings = air_settings(plan);
    let steps = air_steps(&size, origin, &settings, &frame, gusty);
    let from = at.max(0) as f64 * src.dt;
    let hit = super::reads::cards(src, [from, from + src.dt, span]);
    let scene = AirScene {
        derived: plan.derived_bytes(),
        cards: &hit.0,
        masks: &hit.1,
    };
    pipes.steps(ctx, work, &steps, &scene, settings.solve);
    work.size.cell_count() * steps.len() as u64 * CELL_STEP_COST
}

fn moved(
    pipes: &AirPipelines,
    ctx: &GpuContext,
    work: &mut AirWork,
    plan: &Plan,
    particles: &[(&wgpu::Buffer, u32)],
) -> bool {
    let s = &plan.settings;
    if s.atmos_follow != 0 {
        let at = plan.poses[1].pos;
        let centre = [0, 1, 2].map(|i| at[i] + s.atmos_shift[i]);
        let by = follow_shift(&work.size, work.origin, centre);
        pipes.shift(ctx, work, by);
    }
    if s.atmos_fit == 0 || work.size.full(s.atmos_box) {
        return true;
    }
    let bounds = particles
        .iter()
        .filter_map(|(p, cap)| pipes.bounds(ctx, p, *cap))
        .reduce(|[a, b], [c, d]| {
            let lo = [0, 1, 2].map(|i| a[i].min(c[i]));
            let hi = [0, 1, 2].map(|i| b[i].max(d[i]));
            [lo, hi]
        });
    let Some((size, by)) = bounds.and_then(|b| work.size.fitted(work.origin, s.atmos_box, b))
    else {
        return true;
    };
    let make = || pipes.grown(ctx, work, size, by);
    let next = super::room::made(ctx, size.bytes(), true, make);
    let Some(next) = next else {
        return false;
    };
    *work = next;
    true
}

fn first_box(first: &Settings) -> Option<(GridSize, [f32; 3])> {
    let cells = u32::try_from(first.atmos_cells.max(16)).unwrap_or(16);
    let size = GridSize::new(first.atmos_box, cells, 1.0)?;
    let at = first.emitter();
    let origin =
        [0, 1, 2].map(|i| at[i] + first.atmos_shift[i] - size.cells[i] as f32 * size.h * 0.5);
    Some((size, origin))
}

fn grown(size: &GridSize, first: &Settings) -> GridSize {
    let most = |i: usize| (first.atmos_box[i].abs() * 1.5 / size.h).ceil() as u32;
    GridSize {
        cells: [0, 1, 2].map(|i| size.cells[i].max(most(i))),
        h: size.h,
    }
}

fn grid_at(
    ctx: &GpuContext,
    pipes: &AirPipelines,
    size: GridSize,
    origin: [f32; 3],
) -> Option<AirWork> {
    super::room::made(ctx, size.bytes(), true, || pipes.work(ctx, size, origin))
}

fn placed(
    ctx: &GpuContext,
    pipes: &AirPipelines,
    work: &mut Option<AirWork>,
    size: GridSize,
    origin: [f32; 3],
) -> Option<()> {
    if work.as_ref().is_none_or(|w| w.size != size) {
        *work = None;
        *work = grid_at(ctx, pipes, size, origin);
    }
    let work = work.as_mut()?;
    work.origin = origin;
    Some(())
}

fn pack(frame: i64, (size, origin): (GridSize, [f32; 3]), bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD + bytes.len() / 2);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&frame.to_le_bytes());
    for c in size.cells {
        out.extend_from_slice(&u64::from(c).to_le_bytes());
    }
    out.extend_from_slice(&size.h.to_le_bytes());
    for o in origin {
        out.extend_from_slice(&o.to_le_bytes());
    }
    out.extend_from_slice(&lz4_flex::compress_prepend_size(bytes));
    out
}

type Unpacked = (i64, GridSize, [f32; 3], Vec<u8>);

fn unpack(file: &[u8], most: GridSize) -> Option<Unpacked> {
    if file.get(..8)? != MAGIC {
        return None;
    }
    let word = |at: usize| -> Option<[u8; 8]> { file.get(at..at + 8)?.try_into().ok() };
    let quarter = |at: usize| -> Option<f32> {
        Some(f32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?))
    };
    let frame = i64::from_le_bytes(word(8)?);
    let mut cells = [0u32; 3];
    for (i, c) in cells.iter_mut().enumerate() {
        *c = u32::try_from(u64::from_le_bytes(word(16 + 8 * i)?)).ok()?;
    }
    let h = most.h;
    if quarter(40)?.to_bits() != h.to_bits() || (0..3).any(|i| cells[i] > most.cells[i]) {
        return None;
    }
    let origin = [quarter(44)?, quarter(48)?, quarter(52)?];
    let size = GridSize { cells, h };
    let body = file.get(HEAD..)?;
    let want = size.cell_count() * STATE_BYTES_PER_CELL;
    let announced = u32::from_le_bytes(body.get(..4)?.try_into().ok()?);
    if u64::from(announced) != want {
        return None;
    }
    let bytes = lz4_flex::decompress_size_prepended(body).ok()?;
    Some((frame, size, origin, bytes))
}

fn file_of(frame: i64) -> String {
    format!("{frame}.air")
}

fn baked(src: &Source<'_>, name: &[u8; 32], most: GridSize, frame: i64) -> Option<Unpacked> {
    let baked = super::bake::baked_dir(src.inst.id, name)
        .and_then(|dir| lumit_ingress::files::read(&dir.join(file_of(frame))).ok());
    let file = baked.or_else(|| super::spill::read(name, &file_of(frame)))?;
    unpack(&file, most).filter(|(k, ..)| *k == frame)
}

pub(super) fn spill_one(ctx: &GpuContext) -> bool {
    if !super::spill::on() {
        let _ = with_store(ctx, |s| s.unspilled.clear());
        return false;
    }
    loop {
        if super::spill::full() {
            return with_store(ctx, |s| !s.unspilled.is_empty()).unwrap_or(false);
        }
        let Some((name, frame)) = with_store(ctx, |s| s.unspilled.pop_back()).flatten() else {
            return false;
        };
        let file = file_of(frame);
        if !super::spill::wanted(&name, &file) {
            continue;
        }
        let Some(kept) = kept_at(ctx, &name, frame) else {
            continue;
        };
        if let Some(bytes) = super::spill::read_back(ctx, &kept.buffer) {
            let place = (kept.size, kept.origin);
            super::spill::write(&name, file, move || pack(frame, place, &bytes));
        }
        return true;
    }
}

pub(super) fn evict_cold_half(ctx: &GpuContext) -> bool {
    with_store(ctx, |s| s.kept.evict_cold_half()).unwrap_or(false)
}

pub(super) fn start_again(ctx: &GpuContext) {
    let _ = with_store(ctx, |s| {
        s.kept.clear();
        s.unspilled.clear();
        s.live.clear();
    });
}

pub(super) fn let_go_of_closed() {
    if let Ok(mut stores) = STORES.lock() {
        stores.retain(|s| s.card.strong_count() > 0);
    }
}

pub(super) fn clear_kept() {
    if let Ok(mut stores) = STORES.lock() {
        for s in stores.iter_mut() {
            s.kept.clear();
        }
    }
}

pub(super) fn clear_kept_on(ctx: &GpuContext) {
    let _ = with_store(ctx, |s| s.kept.clear());
}

pub(super) fn oldest(ctx: &GpuContext, newest: bool) -> Option<web_time::Instant> {
    with_store(ctx, |s| {
        let last = s.live.last()?;
        (newest || s.live.len() > 1).then_some(last.back)
    })
    .flatten()
}

pub(super) fn drop_oldest(ctx: &GpuContext, newest: bool) -> bool {
    with_store(ctx, |s| {
        (newest || s.live.len() > 1) && s.live.pop().is_some()
    })
    .unwrap_or(false)
}

fn kept_at(ctx: &GpuContext, name: &[u8; 32], frame: i64) -> Option<Kept> {
    with_store(ctx, |s| {
        s.kept.get(&state_name(name, frame)).map(|kept| Kept {
            buffer: Arc::clone(&kept.buffer),
            size: kept.size,
            origin: kept.origin,
        })
    })
    .flatten()
}

fn seek(
    ctx: &GpuContext,
    pipes: &AirPipelines,
    src: &Source<'_>,
    first: &Settings,
    live: &mut Live,
    frame: i64,
    start: i64,
) -> Option<()> {
    if live.frame == frame {
        return Some(());
    }
    let (size, origin) = first_box(first)?;
    if let Some(kept) = kept_at(ctx, &live.name, frame) {
        placed(ctx, pipes, &mut live.work, kept.size, kept.origin)?;
        pipes.restore(ctx, live.work.as_mut()?, kept.buffer.slice());
    } else if let Some((_, at, place, bytes)) = baked(src, &live.name, grown(&size, first), frame) {
        let buffer = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-grid-baked"),
                contents: &bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        placed(ctx, pipes, &mut live.work, at, place)?;
        pipes.restore(ctx, live.work.as_mut()?, (&buffer, 0, buffer.size()));
    } else if frame == start {
        placed(ctx, pipes, &mut live.work, size, origin)?;
        pipes.clear(ctx, live.work.as_mut()?);
    } else {
        return None;
    }
    live.frame = frame;
    Some(())
}

pub(super) fn at(
    ctx: &GpuContext,
    src: &Source<'_>,
    name: &[u8; 32],
    frame: i64,
    start: i64,
) -> bool {
    let Some(first) = settings_at(src, 0).filter(|s| s.atmos_model != 0) else {
        return true;
    };
    let Some(pipes) = pipes(ctx) else {
        return true;
    };
    let mut live = take(ctx, name).unwrap_or(Live {
        name: *name,
        frame: i64::MIN,
        work: None,
        back: web_time::Instant::now(),
    });
    let found = seek(ctx, &pipes, src, &first, &mut live, frame, start).is_some();
    if live.work.is_some() {
        give_back(ctx, live);
    }
    found
}

pub(super) fn refusal(ctx: &GpuContext, src: &Source<'_>) -> (u64, u64) {
    let free = ctx.ledger().free(Tier::Vram);
    let first = settings_at(src, 0).filter(|s| s.atmos_model != 0);
    let Some((first, (size, _))) = first.and_then(|s| Some((s, first_box(&s)?))) else {
        return (0, free);
    };
    let limits = ctx.device.limits();
    let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
    let widest = size.cell_count().saturating_mul(DEPOSIT_BYTES_PER_CELL);
    if widest > most {
        (widest, most)
    } else if size.bytes() > free {
        (size.bytes(), free)
    } else {
        (grown(&size, &first).bytes(), free)
    }
}

pub(super) fn reach(ctx: &GpuContext, name: &[u8; 32], frame: i64) -> Option<[[f32; 3]; 2]> {
    with_store(ctx, |s| {
        let live = s
            .live
            .iter()
            .find(|l| l.name == *name && l.frame == frame)?;
        let w = live.work.as_ref()?;
        Some([w.origin, w.size.cells.map(|c| c as f32 * w.size.h)])
    })
    .flatten()
}

pub(super) fn spoilt(ctx: &GpuContext, name: &[u8; 32]) {
    let Some(live) = take(ctx, name) else {
        return;
    };
    if let Some((work, pipes)) = live.work.as_ref().zip(pipes(ctx)) {
        pipes.clear_deposit(ctx, work);
    }
    give_back(ctx, live);
}

pub(super) fn with_grid<R>(
    ctx: &GpuContext,
    name: &[u8; 32],
    frame: i64,
    plan: &Plan,
    f: impl FnOnce(Option<PhysGrid<'_>>) -> R,
) -> R {
    let s = &plan.settings;
    let Some(live) = take(ctx, name) else {
        return f(None);
    };
    let grid = live
        .work
        .as_ref()
        .filter(|_| live.frame == frame)
        .map(|w| PhysGrid {
            air: w.air_now(),
            deposit: w.deposit(),
            cells: w.size.cells,
            origin: w.origin,
            h: w.size.h,
            detail: s.atmos_fine,
            detail_scale: s.atmos_fine_size,
            push: s.atmos_push,
            heat: s.atmos_heat,
        });
    let out = f(grid);
    give_back(ctx, live);
    out
}

pub(super) fn step(
    ctx: &GpuContext,
    src: &Source<'_>,
    name: &[u8; 32],
    from: i64,
    to: i64,
    plan: &Plan,
    particles: &[(&wgpu::Buffer, u32)],
) -> u64 {
    let Some(mut live) = take(ctx, name) else {
        return 0;
    };
    let Some(pipes) = pipes(ctx) else {
        give_back(ctx, live);
        return 0;
    };
    let mut cost = 0;
    if live.frame == from {
        live.frame = to;
        if let Some(work) = live
            .work
            .as_mut()
            .filter(|_| plan.settings.atmos_model != 0)
        {
            cost = step_on(&pipes, ctx, src, from, work, plan);
            if !moved(&pipes, ctx, work, plan, particles) {
                return cost;
            }
        }
        let easy = matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy);
        let keep = live.work.as_ref().filter(|_| easy && to % KEEP_EVERY == 0);
        if let Some((work, buffer)) = keep.and_then(|work| {
            let kept = super::kept_in(ctx, |pool| pipes.keep(ctx, work, pool))?;
            Some((work, kept))
        }) {
            let kept = Kept {
                buffer: Arc::new(buffer),
                size: work.size,
                origin: work.origin,
            };
            let _ = with_store(ctx, |s| {
                s.kept.insert(state_name(name, to), kept);
                s.unspilled.push_back((*name, to));
                if s.unspilled.len() > 4096 {
                    s.unspilled.pop_front();
                }
            });
        }
    }
    give_back(ctx, live);
    cost
}

fn take(ctx: &GpuContext, name: &[u8; 32]) -> Option<Live> {
    with_store(ctx, |s| {
        let at = s.live.iter().position(|l| l.name == *name)?;
        Some(s.live.remove(at))
    })
    .flatten()
}

fn give_back(ctx: &GpuContext, mut live: Live) {
    live.back = web_time::Instant::now();
    let _ = with_store(ctx, |s| s.live.insert(0, live));
    let_go(ctx);
}

pub(super) fn let_go(ctx: &GpuContext) {
    let easy = matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy);
    thin(ctx, easy);
}

pub(super) fn thin(ctx: &GpuContext, easy: bool) {
    let most = LIVE_BYTES.min(ctx.ledger().budget(Tier::Vram) / 4);
    let exporting = crate::model::stop_flag().is_some();
    let _ = with_store(ctx, |s| {
        let mut bytes = 0;
        let mut first = true;
        s.live.retain(|l| {
            bytes += l.work.as_ref().map_or(0, AirWork::bytes);
            let fresh = exporting || l.back.elapsed() < super::room::UNUSED;
            let stays = first || (fresh && (easy || bytes <= most));
            first = false;
            stays
        });
    });
}

pub(super) fn bake(ctx: &GpuContext, dir: &std::path::Path, name: &[u8; 32], frame: i64) {
    let Some(pipes) = pipes(ctx) else {
        return;
    };
    let Some(live) = take(ctx, name) else {
        return;
    };
    let packed = live
        .work
        .as_ref()
        .filter(|_| live.frame == frame)
        .and_then(|work| {
            Some(pack(
                frame,
                (work.size, work.origin),
                &pipes.read(ctx, work)?,
            ))
        });
    give_back(ctx, live);
    if let Some(packed) = packed {
        let _ = lumit_ingress::files::write(&dir.join(file_of(frame)), &packed);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn a_baked_atmosphere_reads_back_and_refuses_another_grid() {
        let size = GridSize::new([2.0, 1.0, 1.0], 16, 1.0).unwrap();
        let origin: [f32; 3] = [-1.0, 0.25, -0.5];
        let bytes: Vec<u8> = (0..size.cell_count() * STATE_BYTES_PER_CELL)
            .map(|i| (i * 7 % 251) as u8)
            .collect();
        let mut file = Vec::new();
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&24i64.to_le_bytes());
        for c in size.cells {
            file.extend_from_slice(&u64::from(c).to_le_bytes());
        }
        file.extend_from_slice(&size.h.to_le_bytes());
        for o in origin {
            file.extend_from_slice(&o.to_le_bytes());
        }
        file.extend_from_slice(&lz4_flex::compress_prepend_size(&bytes));
        let small = GridSize {
            cells: [size.cells[0] - 1, size.cells[1], size.cells[2]],
            h: size.h,
        };
        assert_eq!(unpack(&file, small), None);
        assert_eq!(unpack(&file, size), Some((24, size, origin, bytes)));
        let other = GridSize::new([2.0, 1.0, 1.0], 24, 1.0).unwrap();
        assert_eq!(unpack(&file, other), None);
    }

    pub(in crate::sim) fn document() -> (
        Arc<lumit_core::model::Document>,
        uuid::Uuid,
        uuid::Uuid,
        [uuid::Uuid; 2],
    ) {
        use lumit_core::anim::Property;
        use lumit_core::model::{
            Composition, Document, EffectValue, Layer, LayerKind, LinearColour, ProjectItem,
            SolidDef, Switches, TransformGroup,
        };
        use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
        let def = uuid::Uuid::now_v7();
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Solid".into(),
            colour: LinearColour([0.0, 0.0, 0.0, 1.0]),
            width: 480,
            height: 270,
            extra: serde_json::Map::new(),
        }));
        let mut e = lumit_core::fx::builtins::instantiate("particulate").unwrap();
        let mut set = |id: &str, value: EffectValue| {
            e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
        };
        set("atmosphere_model", EffectValue::Choice(1));
        set(
            "atmosphere_cells",
            EffectValue::Float(Property::fixed(24.0)),
        );
        set(
            "atmosphere_heat_source",
            EffectValue::Float(Property::fixed(40.0)),
        );
        set(
            "atmosphere_blast",
            EffectValue::Float(Property::fixed(900.0)),
        );
        set("seed", EffectValue::Seed(7));
        let mut rider = e.clone();
        rider.id = uuid::Uuid::now_v7();
        for p in &mut rider.params {
            match p.id.as_str() {
                "atmosphere_model" => p.value = EffectValue::Choice(0),
                "atmosphere_shared" => p.value = EffectValue::Bool(true),
                "seed" => p.value = EffectValue::Seed(9),
                _ => {}
            }
        }
        let effect = [e.id, rider.id];
        let layer = Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: uuid::Uuid::now_v7(),
            name: "Solid".into(),
            kind: LayerKind::Solid { def },
            in_point: CompTime(Rational::ZERO),
            out_point: CompTime(Rational::new(30, 1).unwrap()),
            start_offset: CompTime(Rational::ZERO),
            transform: TransformGroup {
                anchor_x: Property::fixed(240.0),
                anchor_y: Property::fixed(135.0),
                position_x: Property::fixed(240.0),
                position_y: Property::fixed(135.0),
                ..TransformGroup::default()
            },
            matte: None,
            parent: None,
            label: 2,
            volume_db: Property::zero(),
            pan: Property::zero(),
            audio_only: false,
            audio_streams: Default::default(),
            adjustment: false,
            pitch_follows_speed: false,
            audio_routes: Default::default(),
            audio_gain_db: 0.0,
            automation: Default::default(),
            duck: None,
            retime: None,
            interpolation: Default::default(),
            parked_flow: None,
            grade_versions: None,
            graph_inputs: None,
            blend: Default::default(),
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            tracking: Default::default(),
            effects: vec![e, rider],
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        };
        let layer_id = layer.id;
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: uuid::Uuid::now_v7(),
            name: "Air".into(),
            width: 480,
            height: 270,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(30, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![layer],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let comp_id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (Arc::new(doc), comp_id, layer_id, effect)
    }

    #[test]
    fn air_with_no_room_fails_the_frame_and_is_there_once_it_fits() {
        use crate::headless::HeadlessRenderer;
        use lumit_core::model::{Document, EffectValue};
        let (doc, comp, _, _) = document();
        let mut doc = Document::clone(&doc);
        let effects = &mut doc.comp_mut(comp).unwrap().layers[0].effects;
        effects.truncate(1);
        let detail = |p: &&mut lumit_core::model::EffectParam| p.id == "atmosphere_detail";
        effects[0].params.iter_mut().find(detail).unwrap().value = EffectValue::Choice(1);
        let doc = Arc::new(doc);
        let _alone = lumit_gpu::test_support::lease();
        let (Ok(mut tight), Ok(mut roomy)) = (HeadlessRenderer::new(), HeadlessRenderer::new())
        else {
            return;
        };
        let quality = crate::plan::Quality::default();
        let draw = |r: &mut HeadlessRenderer| r.render_preview_linear(&doc, comp, 3, quality);
        const ROOM: u64 = 120 << 20;
        tight.set_memory_budgets(ROOM, 8 << 30);
        assert!(draw(&mut tight).is_err(), "never drawn without its air");
        assert!(tight.over_budget().is_some_and(|o| o.wanted > ROOM));
        tight.set_memory_budgets(2 << 30, 8 << 30);
        let (after, first) = (draw(&mut tight).unwrap(), draw(&mut roomy).unwrap());
        assert!(after.0 == first.0, "the refusal left nothing behind");
    }

    fn air_of(ctx: &GpuContext, name: &[u8; 32]) -> (i64, Vec<u8>) {
        let pipes = pipes(ctx).unwrap();
        let live = take(ctx, name).unwrap();
        let out = (
            live.frame,
            pipes.read(ctx, live.work.as_ref().unwrap()).unwrap(),
        );
        give_back(ctx, live);
        out
    }

    #[test]
    fn the_atmosphere_reached_by_a_jump_is_the_atmosphere_played() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let (doc, comp, layer, [owner, rider]) = document();
        let src =
            Source::find(&doc, comp, layer, rider, lumit_core::fx::drivers::NO_CLONE).unwrap();
        let name = super::super::joint::air_name(&src);
        let walk = |frame| {
            let phys = |effect| {
                let work = super::super::phys::walk_to(&ctx, &doc, comp, layer, effect, frame);
                work.unwrap().read(&ctx).unwrap()
            };
            (phys(rider), phys(owner), air_of(&ctx, &name))
        };
        let mut at_eleven = None;
        for frame in 0..20 {
            let state = walk(frame);
            if frame == 11 {
                at_eleven = Some(state);
            }
        }
        let played = walk(20);
        assert_eq!(played.2 .0, 20);
        assert!(played.2 .1.iter().any(|b| *b != 0), "the air moved");
        assert!(played.0 != played.1, "two systems");
        assert!(Some(walk(11)) == at_eleven, "jumped back to a kept state");
        assert!(walk(20) == played, "jumped ahead to a kept state");
        crate::sim::clear_kept();
        let _ = with_store(&ctx, |s| s.kept.clear());
        assert!(Some(walk(11)) == at_eleven, "walked again from the start");
        assert!(walk(20) == played, "played on from there");

        let folder = tempfile::tempdir().unwrap();
        super::super::bake::set_root(Some(folder.path().to_path_buf()));
        super::super::spill::set_room(u64::MAX);
        let forget = || {
            crate::sim::let_go();
            let _ = with_store(&ctx, |s| {
                s.kept.clear();
                s.live.clear();
            });
        };
        forget();
        assert!(walk(20) == played, "walked to spill");
        let began = std::time::Instant::now();
        while (super::super::phys_kept::spill_one(&ctx)
            | spill_one(&ctx)
            | super::super::spill::busy())
            && began.elapsed().as_secs() < 60
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        forget();
        let me = super::super::joint::of(&src).unwrap().me().0;
        let on_disk = super::super::phys_kept::kept_frames(&ctx, &me, (20, 0), true);
        assert_eq!(on_disk, vec![16, 8], "kept on disk");
        assert!(Some(walk(11)) == at_eleven, "read back from disk");
        assert!(walk(20) == played, "played on from disk");
        super::super::spill::set_room(0);
        super::super::bake::set_root(None);
    }
}
