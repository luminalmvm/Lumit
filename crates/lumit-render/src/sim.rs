//! Particulate's simulation on the card: a frame is the walk from the layer's
//! in point. Rows, births and what is hit are read at each frame's own time,
//! the particles only ever live on the card, and where the walk got to is kept
//! there every [`KEEP_EVERY`] frames, so playing on is one frame of steps and
//! scrubbing back a few. A kept state is only a shortcut: a frame reached from
//! one is the frame walked from the start, which is what lets an export match
//! the Viewer.

pub(crate) mod ahead;
pub mod alive;
pub mod bake;
pub(crate) mod colliders;
mod distances;
mod drape;
mod forces;
mod joint;
pub(crate) mod maps;
pub mod phys;
pub(crate) mod phys_air;
pub mod phys_box;
mod phys_kept;
pub(crate) mod phys_points;
pub(crate) mod reads;
pub(crate) mod room;
pub mod smoke;
mod soon;
pub mod spill;
pub(crate) mod stand_in;
mod start;
mod still;
mod turns;
mod view;
#[cfg(not(target_arch = "wasm32"))]
mod volume_file;

use std::sync::{Arc, Mutex, Weak};

use lumit_budget::{Reservation, Tier};
use lumit_core::expression::ExpressionContext;
use lumit_core::fx::params::Params;
use lumit_core::fx::points::stepped::sim::{physics, Ledger, Steady};
use lumit_core::fx::points::stepped::Inputs;
use lumit_core::fx::points::trails::Trails;
use lumit_core::model::{Composition, Document, EffectInstance, Layer};
use lumit_gpu::fx::particulate::ParticulateOp;
use lumit_gpu::fx::particulate_sim::{SimFrame, SimStep, SimWork};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::AuxSlot;

type Tex = wgpu::Texture;

pub(crate) const KEEP_EVERY: i64 = 8;

/// The most bytes kept states hold between them, and at most a quarter of what
/// the governor gives the card. Under pressure no more are kept at all.
const KEPT_BYTES: u64 = 4 << 30;
const WALK_BYTES: u64 = 1 << 30;

struct Kept {
    buffer: Arc<lumit_gpu::fx::kept::Kept>,
    ledger: Ledger,
}

impl lumit_cache::ByteSized for Kept {
    fn byte_size(&self) -> usize {
        self.buffer.size() as usize
    }
}

struct Live {
    work: Arc<SimWork>,
    ledger: Ledger,
    between: Option<(lumit_gpu::fx::kept::Kept, Option<Reservation>)>,
    colliders: colliders::Models,
    _held: Option<Reservation>,
}

struct Store {
    ledger: Weak<lumit_budget::Ledger>,
    card: Weak<std::sync::atomic::AtomicU64>,
    kept: lumit_cache::ByteLru<u128, Kept>,
    pool: Arc<lumit_gpu::fx::kept::KeptPool>,
    smoke: Vec<smoke::Live>,
    phys: phys::Store,
    solids: colliders::Tables,
    /// Volume files' frames, latest used first.
    #[cfg(not(target_arch = "wasm32"))]
    files: Vec<volume_file::OnCard>,
}

/// One store a card, so a Viewer and an export don't take each other's walks.
static STORES: Mutex<Vec<Store>> = Mutex::new(Vec::new());

impl Store {
    fn clear_kept(&mut self) {
        self.kept.clear();
        self.phys.clear_kept();
        self.pool.clear();
    }
}

fn with_store<R>(ctx: &GpuContext, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut stores = STORES.lock().ok()?;
    stores.retain(|s| s.card.strong_count() > 0);
    let at = Arc::as_ptr(ctx.ledger());
    if !stores.iter().any(|s| s.ledger.as_ptr() == at) {
        let budget = ctx.ledger().budget(Tier::Vram) / 4;
        let mut kept = lumit_cache::ByteLru::new(KEPT_BYTES.min(budget) as usize);
        kept.account_against(Arc::clone(ctx.ledger()), Tier::Vram);
        stores.push(Store {
            ledger: Arc::downgrade(ctx.ledger()),
            card: ctx.card(),
            kept,
            pool: Arc::default(),
            smoke: Vec::new(),
            phys: phys::Store::new(ctx),
            solids: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            files: Vec::new(),
        });
    }
    stores.iter_mut().find(|s| s.ledger.as_ptr() == at).map(f)
}

pub(crate) fn kept_in<T>(
    ctx: &GpuContext,
    make: impl Fn((&lumit_gpu::fx::kept::KeptPool, u64)) -> Option<T>,
) -> Option<T> {
    let most = KEPT_BYTES.min(ctx.ledger().budget(Tier::Vram) / 4);
    let pool = with_store(ctx, |s| Arc::clone(&s.pool))?;
    make((&pool, most)).or_else(|| {
        let _ = with_store(ctx, |s| {
            let _ = s.kept.evict_cold_half();
            s.phys.evict_cold_half();
        });
        phys_air::evict_cold_half(ctx);
        make((&pool, most))
    })
}

pub(crate) fn state_name(walk: &[u8; 32], frame: i64) -> u128 {
    let mut h = blake3::Hasher::new();
    h.update(walk);
    h.update(&frame.to_le_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(out)
}

fn furthest_kept(ctx: &GpuContext, walk: &[u8; 32], frame: i64, from: i64) -> Option<Kept> {
    with_store(ctx, |s| {
        let mut k = frame.div_euclid(KEEP_EVERY) * KEEP_EVERY;
        while k >= from {
            if let Some(kept) = s.kept.get(&state_name(walk, k)) {
                return Some(Kept {
                    buffer: Arc::clone(&kept.buffer),
                    ledger: kept.ledger,
                });
            }
            k -= KEEP_EVERY;
        }
        None
    })
    .flatten()
}

fn volume_file_path(doc: &Document, layer: &Layer) -> Option<std::path::PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    return volume_file::path_of(doc, layer);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (doc, layer);
        None
    }
}

fn walk_name(carried: &Trails) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("lumit card walk 1");
    h.update(&carried.key);
    h.update(&carried.clone.0.to_le_bytes());
    h.update(&carried.clone.1.to_le_bytes());
    *h.finalize().as_bytes()
}

pub(crate) struct Source<'a> {
    pub doc: &'a Arc<Document>,
    pub comp: &'a Composition,
    pub layer: &'a Layer,
    pub inst: &'a EffectInstance,
    pub clone: (u32, u32),
    pub dt: f64,
}

impl<'a> Source<'a> {
    pub(crate) fn find(
        doc: &'a Arc<Document>,
        comp: uuid::Uuid,
        layer: uuid::Uuid,
        effect: uuid::Uuid,
        clone: (u32, u32),
    ) -> Option<Self> {
        let comp = doc.comp(comp)?;
        let layer = comp.layers.iter().find(|l| l.id == layer)?;
        let inst = layer.effects.iter().find(|e| e.id == effect)?;
        Some(Source {
            doc,
            comp,
            layer,
            inst,
            clone,
            dt: 1.0 / comp.frame_rate.fps().max(1.0),
        })
    }

    pub(crate) fn on_own_clock(&self) -> std::borrow::Cow<'a, Composition> {
        lumit_core::group::retime::on_own_clock(self.comp, self.layer.id)
    }

    pub(crate) fn context(&self, tc: f64) -> Arc<ExpressionContext> {
        Arc::new(ExpressionContext {
            document: Arc::clone(self.doc),
            comp: Some(self.comp.id),
            layer: Some(self.layer.id),
            comp_time: tc,
            current_depth: 0,
            inputs: None,
        })
    }

    /// The rows at layer time `lt`, in px@comp.
    pub(crate) fn inputs(&self, lt: f64) -> Option<Inputs> {
        let tc = lt + self.layer.start_offset.0.to_f64();
        let audio = crate::audio_tap::DocumentAudio::new(self.doc, self.comp, tc);
        lumit_core::fx::drivers::walk::rows_at(
            &self.layer.graph,
            self.inst.id,
            lt,
            self.context(tc),
            Some(&audio),
            self.clone,
        )
    }
}

/// The steps of one frame, or the part of one `h` seconds long a time between
/// frames asks for. `frame` is the frame it starts from.
fn steps_of(then: &Inputs, steady: &Steady, frame: i64, h: f64, dt: f64) -> Vec<SimStep> {
    let phys = physics(&then.rows);
    let whole = h >= dt;
    let count = if whole { phys.steps.max(1) } else { 1 };
    let each = h / f64::from(count);
    // The flow's push is sized so its top speed at this Drag is about the row.
    let curl = then.rows.motion.turbulence_amount.max(0.0) * then.rows.motion.drag.max(0.5) * 2.0;
    (0..count)
        .map(|k| {
            let end = f64::from(k + 1) * each;
            let (a, b) = steady.between(f64::from(k) * each, end);
            SimStep {
                h: each as f32,
                clock: (frame as f64 * dt + end) as f32,
                steady_first: steady.first + u64::from(a),
                steady_n: b - a,
                off0: steady.off(a) as f32,
                off_step: (steady.dt / f64::from(steady.n.max(1))) as f32,
                end: end as f32,
                burst_first: 0,
                burst_n: 0,
                contact: phys.contact,
                keep: phys.keep,
                slip: phys.slip,
                sparks: phys.sparks,
                spark_speed: phys.spark_speed,
                spark_life: phys.spark_life,
                sparks_from: phys.sparks_from,
                axis: phys.axis,
                attractor: phys.attractor,
                vortex: phys.vortex,
                field: phys.field,
                sphere: phys.sphere,
                curl,
                flock_radius: phys.flock_radius,
                apart: phys.apart,
                along: phys.along,
                together: phys.together,
                pose0: (f64::from(k) / f64::from(count)) as f32,
                pose1: (f64::from(k + 1) / f64::from(count)) as f32,
                spark_inherit: phys.spark_inherit,
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn run_steps(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    work: &SimWork,
    models: &mut colliders::Models,
    then: &Inputs,
    (from_lt, lt): (f64, f64),
    steps: &[SimStep],
) {
    let packed = then.rows.points();
    let style = then.rows.draw_style();
    let sched = lumit_core::fx::points::schedule::PointsSchedule::default();
    let frames = [[0u32; 4]];
    let curves = packed.particle.curves();
    let surface = models.surface(src);
    let poly = if packed.emitter.shape.is_outline() {
        lumit_core::fx::points::emitter::outline_polyline(&packed.emitter)
    } else {
        then.path().clone()
    };
    let path: Vec<[f32; 4]> = match &surface {
        Some(tris) => tris.to_vec(),
        None => poly
            .points
            .iter()
            .zip(poly.arc.iter())
            .map(|(pt, a)| [pt[0], pt[1], *a, 0.0])
            .collect(),
    };
    let op = crate::gpufx_particulate::particulate_op(
        &packed,
        style,
        &sched,
        &frames,
        &curves,
        &path,
        poly.length(),
        0,
        None,
        None,
        0,
    );
    let op = ParticulateOp {
        shape: if surface.is_some() { 10 } else { op.shape },
        ..op
    };
    let frame = then.frame();
    let (rows, edges) = models.at(ctx, src, from_lt, lt, &then.rows);
    fx.sim_steps(
        ctx,
        work,
        &SimFrame {
            op: &op,
            frame: (frame[0].max(1.0) as u32, frame[1].max(1.0) as u32),
            colliders: &rows,
            edges: &edges,
            distances: models.distances(),
        },
        steps,
    );
}

fn start_from(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    name: &[u8; 32],
    live: &mut Live,
    target: i64,
    from: i64,
) -> Option<()> {
    if let Some((state, _held)) = live.between.take() {
        fx.sim_restore(ctx, &live.work, &state);
    }
    let here = Some(live.ledger.frame).filter(|f| *f <= target && *f >= from);
    let kept =
        furthest_kept(ctx, name, target, from).filter(|k| here.is_none_or(|f| k.ledger.frame > f));
    if let Some(kept) = kept {
        fx.sim_restore(ctx, &live.work, &kept.buffer);
        live.ledger = kept.ledger;
    }
    let reached = kept_frame(here, live, target);
    // A walk already within a few frames needs no file, which is what keeps
    // playing on from reading the disk every so often.
    if reached.is_none_or(|r| target - r > KEEP_EVERY) {
        if let Some(baked) = bake::nearest(src.inst.id, name, target, reached) {
            if fx.sim_write(ctx, &live.work, &baked.bytes) {
                live.ledger = baked.ledger;
                return Some(());
            }
        }
    }
    if reached.is_none() {
        fx.sim_clear(ctx, &live.work);
        live.ledger = Ledger {
            frame: from,
            ..Ledger::default()
        };
        let now = src.inputs(from as f64 * src.dt)?;
        let (first, n) = live.ledger.burst(&now.rows);
        if n > 0 {
            let steady = live.ledger.steady(0.0, src.dt, live.work.cap);
            let mut steps = steps_of(&now, &steady, from, src.dt, src.dt);
            steps.truncate(1);
            if let Some(s) = steps.first_mut() {
                s.h = 0.0;
                s.burst_first = first;
                s.burst_n = n.min(live.work.cap);
            }
            let (work, lt) = (Arc::clone(&live.work), from as f64 * src.dt);
            run_steps(
                fx,
                ctx,
                src,
                &work,
                &mut live.colliders,
                &now,
                (lt, lt),
                &steps,
            );
        }
    }
    Some(())
}

fn kept_frame(here: Option<i64>, live: &Live, target: i64) -> Option<i64> {
    let f = live.ledger.frame;
    (here.is_some() || f <= target && f > 0).then_some(f)
}

#[cfg(feature = "test-fixtures")]
thread_local! {
    static WALKED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many frames this thread has walked, for a test to see a change draw again
/// rather than walk again.
#[cfg(feature = "test-fixtures")]
#[must_use]
pub fn walked_here() -> u64 {
    WALKED.with(std::cell::Cell::get)
}

fn frame_on(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    live: &mut Live,
    now: &Inputs,
) -> Option<Inputs> {
    #[cfg(feature = "test-fixtures")]
    WALKED.with(|w| w.set(w.get() + 1));
    let f = live.ledger.frame;
    let lt = (f + 1) as f64 * src.dt;
    let then = src.inputs(lt)?;
    let rate = now.rows.emitter.emit_rate;
    let steady = live.ledger.steady(rate, src.dt, live.work.cap);
    let mut steps = steps_of(&then, &steady, f, src.dt, src.dt);
    live.ledger.advance(rate, &steady);
    let (first, n) = live.ledger.burst(&then.rows);
    if let Some(last) = steps.last_mut() {
        last.burst_first = first;
        last.burst_n = n.min(live.work.cap);
    }
    let work = Arc::clone(&live.work);
    let from = f as f64 * src.dt;
    run_steps(
        fx,
        ctx,
        src,
        &work,
        &mut live.colliders,
        &then,
        (from, lt),
        &steps,
    );
    Some(then)
}

const SAY_WALKING_AFTER_MS: u128 = 250;

/// Particle steps between handing work to the card and waiting for it, so a
/// stop lands soon and no one submission gets near the card's limit on a slow
/// one (docs/13 section 5).
const WORK_PER_SUBMIT: u64 = 2_000_000;

pub(crate) fn hand_over(ctx: &GpuContext, work: &mut u64, more: u64) {
    *work += more;
    if *work >= WORK_PER_SUBMIT {
        *work = 0;
        ctx.flush();
        ctx.device.poll(wgpu::Maintain::Wait);
    }
}

pub fn let_go() {
    if let Ok(mut stores) = STORES.lock() {
        stores.clear();
    }
    crate::trails::let_go();
}

pub(crate) struct DropAfterCard;

impl Drop for DropAfterCard {
    fn drop(&mut self) {
        if let Ok(mut stores) = STORES.lock() {
            stores.retain(|s| s.card.strong_count() > 0);
        }
        phys_air::let_go_of_closed();
        crate::trails::let_go_of_closed();
    }
}

pub(crate) fn start_again(ctx: &GpuContext) {
    let _ = with_store(ctx, |s| {
        s.clear_kept();
        s.smoke.clear();
        s.solids.clear();
        s.phys.start_again();
        #[cfg(not(target_arch = "wasm32"))]
        s.files.clear();
    });
    phys_air::start_again(ctx);
    crate::trails::let_go_on(ctx);
}

pub fn clear_kept() {
    if let Ok(mut stores) = STORES.lock() {
        stores.iter_mut().for_each(Store::clear_kept);
    }
    phys_air::clear_kept();
    crate::trails::let_go();
}

fn clear_kept_on(ctx: &GpuContext) {
    let _ = with_store(ctx, Store::clear_kept);
    phys_air::clear_kept_on(ctx);
}

/// How long one step of `effect`'s walk takes on the card, in milliseconds, the
/// fastest of `runs` frames after `warm` to fill it. `None` with no card.
#[must_use]
pub fn timed_steps(
    doc: &Arc<Document>,
    comp: uuid::Uuid,
    layer: uuid::Uuid,
    effect: uuid::Uuid,
    warm: i64,
    runs: i64,
) -> Option<f64> {
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    let ctx = GpuContext::headless().ok()?;
    let fx = FxEngine::new(&ctx);
    let mut now = src.inputs(0.0)?;
    let cap = now.rows.points().cap;
    let steps = f64::from(physics(&now.rows).steps);
    let mut live = bake::fresh(&fx, &ctx, cap);
    fx.sim_clear(&ctx, &live.work);
    live.ledger.frame = 0;
    let mut best = f64::INFINITY;
    for k in 0..warm + runs {
        let begun = web_time::Instant::now();
        now = frame_on(&fx, &ctx, &src, &mut live, &now)?;
        ctx.device.poll(wgpu::Maintain::Wait);
        if k >= warm {
            best = best.min(begun.elapsed().as_secs_f64() * 1e3 / steps);
        }
    }
    Some(best)
}

/// Where `effect`'s walk is after `frames` frames, on a card of its own: each
/// particle's place and age, speed and life, and id, for a test to hold against
/// the CPU reference.
#[cfg(feature = "test-fixtures")]
pub fn state_after(
    doc: &Arc<Document>,
    comp: uuid::Uuid,
    layer: uuid::Uuid,
    effect: uuid::Uuid,
    frames: i64,
) -> Option<Vec<([f32; 8], u64)>> {
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    let ctx = GpuContext::headless().ok()?;
    let fx = FxEngine::new(&ctx);
    let mut now = src.inputs(0.0)?;
    let mut live = bake::fresh(&fx, &ctx, now.rows.points().cap);
    start_from(&fx, &ctx, &src, &[0; 32], &mut live, 0, 0)?;
    for _ in 0..frames {
        now = frame_on(&fx, &ctx, &src, &mut live, &now)?;
    }
    let bytes = fx.sim_read(&ctx, &live.work)?;
    let part = lumit_gpu::fx::particulate_sim::PART_BYTES as usize;
    Some(
        bytes
            .get(16..)?
            .chunks_exact(part)
            .map(|p| {
                let word = |i: usize| {
                    u32::from_le_bytes([p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]])
                };
                (
                    std::array::from_fn(|i| f32::from_bits(word(i))),
                    u64::from(word(8)) | (u64::from(word(9)) << 32),
                )
            })
            .collect(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    fx: &FxEngine,
    ctx: &GpuContext,
    input: &Tex,
    w: u32,
    h: u32,
    p: Params<'_>,
    aux: AuxSlot<'_>,
    carried: &Trails,
) -> Tex {
    let _reads = reads::scope();
    let (effect, _) = aux.op();
    let t = aux.schedule().map_or(0.0, |s| s.t);
    let source = Source::find(
        &carried.doc,
        carried.comp,
        carried.layer,
        effect,
        carried.clone,
    );
    if crate::gpufx_phys::trails::wanted(p) {
        return source
            .and_then(|src| {
                crate::gpufx_phys::trails::draw(fx, ctx, input, (w, h), p, aux, &src, carried, t)
            })
            .unwrap_or_else(|| input.clone());
    }
    source
        .and_then(|src| {
            let walked = phys::walked_at(ctx, &src, t, phys::emitter_picture(aux))?;
            crate::gpufx_phys::draw(fx, ctx, input, w, h, p, aux, &src, &walked, t)
        })
        .unwrap_or_else(|| input.clone())
}
