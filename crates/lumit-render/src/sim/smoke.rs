//! Smoke and fire's walk: the same kind of walk as the particles', beside them in
//! the card's store. A frame is the walk from the layer's in point, kept every
//! [`KEEP_EVERY`] frames under the same ledger, and baked to the same folder. A
//! kept or baked state is only ever a shortcut.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use glam::{Mat4, Vec3};
use lumit_budget::{Reservation, Tier};
use lumit_core::expression::ExpressionContext;
use lumit_core::extrude::draws_mesh;
use lumit_core::fx::drivers::NO_CLONE;
use lumit_core::fx::effects::smoke::numbers::{self, Physics};
use lumit_core::fx::effects::smoke::{self, Grid, Smoke};
use lumit_core::fx::points::stepped::sim::Ledger;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{Composition, Document, Layer, LayerKind};
use lumit_gpu::fx::smoke::{
    EmitKind, SmokeEmit, SmokeParts, SmokeSolid, SmokeStep, SmokeWork, EMBERS,
};
use lumit_gpu::fx::volumetric::{VolumeFlow, VolumeLook, VolumeOp};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;
use uuid::Uuid;

use super::{
    bake, colliders::space, distances, state_name, with_store, Kept, Source, KEEP_EVERY, WALK_BYTES,
};
use crate::track::{AnalysisError, Progress};

const MAX_SOLIDS: usize = 32;

const EMBER_NAMES: u64 = 1 << 20;

/// A kind the kernel emits nothing from: a row that names no layer.
const EMITS_NOTHING: u32 = 3;

const SLOWEST: f64 = 1e-3;

const FED: f32 = 0.01;

const SLAB_CELLS: f32 = 3.0;

const EMBER_SHUTTER: f64 = 0.5;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Clone)]
pub(crate) struct VolumeDraw {
    pub doc: Arc<Document>,
    pub comp: Uuid,
    pub layer: Uuid,
    pub effect: Uuid,
    /// The walk's time, seconds from the in point, and the comp's.
    pub t: f64,
    pub tc: f64,
    pub look: VolumeLook,
    pub longest: f32,
}

pub(super) struct Live {
    name: [u8; 32],
    work: Arc<SmokeWork>,
    ledger: Ledger,
    /// The Model layers it reads, with where each one's distances start in `work`.
    models: Vec<(Uuid, Arc<distances::Distances>, u32)>,
    _held: Option<Reservation>,
}

pub(crate) fn context(src: &Source<'_>, tc: f64) -> Arc<ExpressionContext> {
    Arc::new(ExpressionContext {
        document: Arc::clone(src.doc),
        comp: Some(src.comp.id),
        layer: Some(src.layer.id),
        comp_time: tc,
        current_depth: 0,
        inputs: None,
    })
}

fn rows_at(src: &Source<'_>, lt: f64) -> Option<Smoke> {
    let tc = lt + src.layer.start_offset.0.to_f64();
    let diag = f64::from(src.comp.width).hypot(f64::from(src.comp.height)) as f32;
    let audio = crate::audio_tap::DocumentAudio::new(src.doc, src.comp, tc);
    let drivers = lumit_core::fx::drivers::resolve_drivers(
        &src.layer.graph,
        lt,
        context(src, tc),
        Some(&audio),
    );
    let stack = lumit_core::fx::resolved::resolve_instance(
        src.inst,
        &drivers,
        lt,
        diag,
        1.0,
        &lumit_core::fx::markers::MarkerContext::NONE,
        context(src, tc),
    );
    Some(Smoke::read(stack.get(0)?.params))
}

/// The box's nought to one to comp pixels at comp time `tc`.
pub(crate) fn box_place(src: &Source<'_>, comp: &Composition, tc: f64) -> Mat4 {
    let size = smoke::box_size(src.doc, comp, src.layer);
    let world = crate::placement::world_placement(comp, src.layer, tc, context(src, tc));
    Mat4::from_cols_array_2d(&world)
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -size[2] * 0.5))
        * Mat4::from_scale(Vec3::from(size))
}

fn rows_of(m: Mat4) -> [[f32; 4]; 3] {
    let r = m.transpose().to_cols_array_2d();
    [r[0], r[1], r[2]]
}

/// How far in from a walked box's sides its gas thins out, a share of the box.
const EDGE_FADE: f32 = 0.12;

pub(crate) fn volumes(
    doc: &Arc<Document>,
    comp: &lumit_core::model::Composition,
    t: f64,
) -> Vec<VolumeDraw> {
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    comp.layers
        .iter()
        .filter(|l| {
            clocks.in_span(l, t)
                && smoke::on_layer(l).is_some()
                && lumit_core::occlusion::shown(comp, l)
                && (!matches!(l.kind, LayerKind::Model { .. })
                    || super::volume_file_path(doc, l).is_some())
        })
        .filter_map(|l| {
            let inst = smoke::on_layer(l)?;
            let src = Source::find(doc, comp.id, l.id, inst.id, NO_CLONE)?;
            let place = box_place(&src, comp, t);
            let tc = t;
            let t = clocks.comp_time(l.id, t);
            let lt = t - l.start_offset.0.to_f64();
            let rows = rows_at(&src, lt)?;
            let size = [place.x_axis, place.y_axis, place.z_axis].map(|a| a.truncate().length());
            let longest = size[0].max(size[1]).max(size[2]);
            let opacity = l
                .transform
                .opacity
                .value_at_with_context(lt, context(&src, t)) as f32
                / 100.0;
            let mut look = numbers::look(&rows, longest, opacity);
            // A file's density is the file's, and this row thins or thickens it.
            if super::volume_file_path(doc, l).is_some() {
                look.thickness *= rows.density.max(0.0) / 100.0;
            }
            let corner = |c: glam::Vec4| c.truncate().to_array();
            Some(VolumeDraw {
                doc: Arc::clone(doc),
                comp: comp.id,
                layer: l.id,
                effect: inst.id,
                t: l.source_time_at(lt),
                tc,
                longest,
                look: VolumeLook {
                    from_box: [
                        corner(place.x_axis),
                        corner(place.y_axis),
                        corner(place.z_axis),
                        corner(place.w_axis),
                    ],
                    thickness: look.thickness,
                    smoke: look.smoke,
                    shadow: look.shadow,
                    detail: look.detail,
                    detail_cells: look.detail_cells,
                    forward: look.forward,
                    bleed: look.bleed,
                    fill: look.fill,
                    fire_low: look.fire_low,
                    fire_high: look.fire_high,
                    fire_gain: look.fire_gain,
                    fire_start: look.fire_start,
                    fire_contrast: look.fire_contrast,
                    fire_opacity: look.fire_opacity,
                    white_hot: look.white_hot,
                    fire_light: look.fire_light,
                    base: look.base,
                    base_gain: look.base_gain,
                    ember_size: look.ember_size,
                    ember_gain: look.ember_gain,
                    ember_trail: (src.dt * EMBER_SHUTTER) as f32 * rows.speed.max(0.0) / 100.0,
                    clock: l.source_time_at(lt) as f32,
                    fade: EDGE_FADE,
                },
            })
        })
        .collect()
}

fn step_of(grid: &Grid, p: &Physics, span: f64) -> SmokeStep {
    let [nx, ny, nz] = numbers::air_cells(grid).map(|c| c as f32);
    let [gx, gy, gz] = grid.cells.map(|c| c as f32);
    let [hot, fuel] = [p.emit[1], p.emit[2]];
    SmokeStep {
        cells: [nx, ny, nz, (span / f64::from(p.steps)) as f32],
        fine: [gx, gy, gz, 0.0],
        wind: p.wind,
        emit: [p.emit[0], hot, fuel, p.emit_kind as f32],
        middle: p.middle,
        reach: p.reach,
        jet: p.jet,
        motion: p.motion,
        turb: p.turb,
        burn: p.burn,
        fade: p.fade,
        more: p.more,
        drift: [0.0; 4],
        seed: p.seed,
        maps: [0.0; 4],
        solids: [0.0, span as f32, 0.0, 0.0],
        embers: [0.0, 0.0, p.ember_life, 0.0],
        sparks: [p.sparks[0], p.sparks[1], p.sparks[2], 0.0],
        to_model: [[0.0; 4]; 3],
        model_cells: [1.0, 1.0, 1.0, 0.0],
    }
}

fn begins(src: &Source<'_>) -> Ledger {
    let warm = rows_at(src, 0.0).map_or(0, |r| numbers::warm_frames(&r, src.dt));
    Ledger {
        frame: -warm,
        ..Ledger::default()
    }
}

enum Emits<'a> {
    Patch,
    Nothing,
    Particles(&'a Layer, Vec<Uuid>),
    Model(&'a Layer),
}

fn emits<'a>(src: &Source<'a>) -> Emits<'a> {
    use lumit_core::model::EffectValue;
    let source = smoke::emit_layer(src.comp, src.inst);
    match src.inst.param("emit_from") {
        Some(EffectValue::Choice(1)) => source
            .and_then(|l| {
                let at = l
                    .effects
                    .iter()
                    .position(|e| e.enabled && e.effect.match_name == "particulate")?;
                let systems = lumit_core::fx::effects::particulate::systems::block(&l.effects, at);
                let ids = l
                    .effects
                    .get(systems)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|e| e.enabled)
                    .map(|e| e.id);
                Some(Emits::Particles(l, ids.collect()))
            })
            .unwrap_or(Emits::Nothing),
        Some(EffectValue::Choice(2)) => source
            .filter(|l| draws_mesh(l))
            .map_or(Emits::Nothing, Emits::Model),
        _ => Emits::Patch,
    }
}

/// Working buffers for a walk with nothing in them, reserved first. `None`, with
/// the Bake line saying why, when the card can't hold them even with its kept
/// states gone. A walk then draws no smoke, and never crashes.
pub(super) fn fresh(fx: &FxEngine, ctx: &GpuContext, src: &Source<'_>) -> Option<Live> {
    let grid = smoke::grid(src.doc, src.comp, src.layer, src.inst);
    let what = emits(src);
    // Every Model layer the walk reads, one table on the card. One not read yet
    // is a walk not started, which the next frame tries again.
    let mut readers: Vec<&Layer> = Vec::new();
    if let Emits::Model(l) = &what {
        readers.push(l);
    }
    let hits: Vec<&Layer> = smoke::solid_layers(src.comp, src.inst, src.layer.id)
        .take(MAX_SOLIDS)
        .collect();
    readers.extend(hits.iter().copied());
    let mut models: Vec<(Uuid, Arc<distances::Distances>, u32)> = Vec::new();
    let mut table = Vec::new();
    let begins = src.layer.start_offset.0.to_f64();
    for l in readers.into_iter().filter(|l| draws_mesh(l)) {
        let d = distances::solid(src.doc, src.comp, l, begins, &context(src, begins))?.far;
        // A file on two takes has two shapes, and two layers in one pose share one.
        let at = match models.iter().find(|m| Arc::ptr_eq(&m.1, &d)) {
            Some(same) => same.2,
            None => {
                table.extend_from_slice(&d.values);
                (table.len() - d.values.len()) as u32
            }
        };
        models.push((l.id, d, at));
    }
    let bytes = lumit_gpu::fx::smoke::work_bytes(grid.cells);
    let limits = ctx.device.limits();
    let fits = lumit_gpu::fx::smoke::holds(&limits, grid.cells);
    let held = fits
        .then(|| {
            ctx.ledger().reserve(Tier::Vram, bytes).ok().or_else(|| {
                super::clear_kept_on(ctx);
                ctx.ledger().reserve(Tier::Vram, bytes).ok()
            })
        })
        .flatten();
    let Some(held) = held else {
        refused(src.inst.id);
        match fits {
            true => ctx.leave_out(bytes, ctx.ledger().free(Tier::Vram)),
            false => ctx.leave_out(
                lumit_gpu::fx::smoke::state_bytes(grid.cells),
                limits.max_buffer_size,
            ),
        }
        return None;
    };
    let work = fx.smoke_work(
        ctx,
        grid.cells,
        &SmokeEmit {
            distances: Some(table.as_slice()),
            particles: matches!(what, Emits::Particles(..)),
            model: matches!(what, Emits::Model(_)),
            solids: !hits.is_empty(),
        },
    );
    fx.smoke_clear(ctx, &work);
    accepted(src.inst.id);
    Some(Live {
        name: smoke::definition(src.doc, src.comp, src.layer, src.inst),
        work: Arc::new(work),
        ledger: Ledger {
            frame: i64::MAX,
            ..Ledger::default()
        },
        models,
        _held: Some(held),
    })
}

fn refused(effect: Uuid) {
    if !matches!(
        crate::track::progress(effect),
        Some(Progress::Failed(AnalysisError::TooBig))
    ) {
        crate::track::finish(effect, Some(Progress::Failed(AnalysisError::TooBig)));
    }
}

fn accepted(effect: Uuid) {
    if matches!(
        crate::track::progress(effect),
        Some(Progress::Failed(AnalysisError::TooBig))
    ) {
        crate::track::finish(effect, None);
    }
}

/// The air's cells to comp pixels at comp time `tc`.
fn cells_place(src: &Source<'_>, live: &Live, tc: f64) -> Mat4 {
    let cells = Vec3::from(live.work.air.map(|c| c as f32));
    box_place(src, &src.on_own_clock(), tc) * Mat4::from_scale(Vec3::ONE / cells.max(Vec3::ONE))
}

/// A model's cells of distances to comp pixels at comp time `tc`.
fn model_place(src: &Source<'_>, layer: &Layer, d: &distances::Distances, tc: f64) -> Option<Mat4> {
    let place = distances::placed(src.doc, src.comp, layer)?;
    let own = Arc::new(ExpressionContext {
        layer: Some(layer.id),
        ..(*context(src, tc)).clone()
    });
    let world = crate::placement::world_placement(&src.on_own_clock(), layer, tc, own);
    Some(Mat4::from_cols_array_2d(&world) * place * d.cell_to_model)
}

/// What the frame at layer time `lt` emits: particles laid in the grid, and the
/// model's cells in a step's own numbers. `None` when the frame is no longer
/// wanted, which must stop the walk here: a step on what was laid for another
/// frame would put wrong gas in every frame after.
fn prepare_emit(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    live: &Live,
    lt: f64,
    step: &mut SmokeStep,
) -> Option<()> {
    let tc = lt + src.layer.start_offset.0.to_f64();
    let cells_to_comp = cells_place(src, live, tc);
    match emits(src) {
        Emits::Patch => {}
        Emits::Nothing => step.emit[3] = EMITS_NOTHING as f32,
        Emits::Particles(layer, effects) => {
            step.emit[3] = EmitKind::Particles as u32 as f32;
            let systems: Vec<Source<'_>> = effects
                .into_iter()
                .filter_map(|e| Source::find(src.doc, src.comp.id, layer.id, e, NO_CLONE))
                .collect();
            let from = systems.first()?;
            let lt = tc - layer.start_offset.0.to_f64();
            if lt < 0.0 {
                step.emit[3] = EMITS_NOTHING as f32;
                return Some(());
            }
            let room = space(from);
            let world =
                crate::placement::world_placement(&src.on_own_clock(), room, tc, context(from, tc));
            let to_cells = cells_to_comp.inverse() * Mat4::from_cols_array_2d(&world);
            for (k, system) in systems.iter().enumerate() {
                let walked = super::phys::walked_at(ctx, system, lt, None)?;
                let ppm = system.inputs(lt)?.rows.physical_time.pixels_per_metre;
                let ppm = ppm.max(1e-3);
                let metres = Mat4::from_scale(Vec3::new(ppm, -ppm, -ppm));
                let parts = SmokeParts {
                    state: &walked.work.state,
                    cap: walked.work.cap,
                    to_cells: rows_of(to_cells * metres),
                };
                fx.smoke_splat(ctx, &live.work, &parts, k > 0);
            }
        }
        Emits::Model(layer) => {
            let (_, d, at) = live.models.iter().find(|m| m.0 == layer.id)?;
            let cell_to_comp = model_place(src, layer, d, tc)?;
            step.emit[3] = EmitKind::Model as u32 as f32;
            step.to_model = rows_of(cell_to_comp.inverse() * cells_to_comp);
            let [x, y, z] = d.cells.map(|c| c as f32);
            step.model_cells = [x, y, z, *at as f32];
        }
    }
    if step.emit[3] == EmitKind::Particles as u32 as f32
        || step.emit[3] == EmitKind::Model as u32 as f32
    {
        fx.smoke_source(ctx, &live.work, step);
    }
    Some(())
}

fn solids_at(
    src: &Source<'_>,
    live: &Live,
    (then, tc): (f64, f64),
    grid: &Grid,
) -> Vec<SmokeSolid> {
    use lumit_core::fx::points::stepped::collider::Collider;
    let (now_cells, was_cells) = (cells_place(src, live, tc), cells_place(src, live, then));
    let was_cells_inv = was_cells.inverse();
    smoke::solid_layers(src.comp, src.inst, src.layer.id)
        .take(MAX_SOLIDS)
        .filter_map(|l| {
            let (now, was, lo, hi, cells, kind) = if draws_mesh(l) {
                let (_, d, at) = live.models.iter().find(|m| m.0 == l.id)?;
                let [x, y, z] = d.cells;
                (
                    model_place(src, l, d, tc)?,
                    model_place(src, l, d, then)?,
                    [0.0; 4],
                    [0.0; 4],
                    [*at, x, y, z],
                    1,
                )
            } else {
                let comp = src.on_own_clock();
                let at = |t: f64| {
                    let w = crate::placement::world_placement(&comp, l, t, context(src, t));
                    Mat4::from_cols_array_2d(&w)
                };
                let c = Collider::of_in_3d(src.doc, src.comp, src.layer, l, tc, &context(src, tc));
                if !c.is_surface() || c.edges().is_empty() {
                    return None;
                }
                let mut lo = [f32::INFINITY; 2];
                let mut hi = [f32::NEG_INFINITY; 2];
                for p in c.edges().iter().flatten() {
                    for k in 0..2 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                let now = at(tc);
                // A card has no thickness, so it is a slab a cell or two thick.
                let thick = SLAB_CELLS * grid.cell_px / now.z_axis.truncate().length().max(1e-3);
                (
                    now,
                    at(then),
                    [lo[0], lo[1], -thick, 0.0],
                    [hi[0], hi[1], thick, 0.0],
                    [0; 4],
                    0,
                )
            };
            Some(SmokeSolid {
                from_cell: rows_of(now.inverse() * now_cells),
                was: rows_of(was_cells_inv * was * now.inverse() * now_cells),
                lo,
                hi,
                grid: cells,
                kind: [kind, 0, 0, 0],
            })
        })
        .collect()
}

fn frame_on(fx: &FxEngine, ctx: &GpuContext, src: &Source<'_>, live: &mut Live) -> Option<u32> {
    let f = live.ledger.frame;
    let [then, lt] = [f, f + 1].map(|f| f.max(0) as f64 * src.dt);
    let rows = rows_at(src, lt)?;
    let grid = smoke::grid(src.doc, src.comp, src.layer, src.inst);
    let p = numbers::physics(&rows, &grid);
    let speed = f64::from(p.speed).max(SLOWEST);
    let span = src.dt * speed;
    let mut first = step_of(&grid, &p, span);
    prepare_emit(fx, ctx, src, live, lt, &mut first)?;
    let start = src.layer.start_offset.0.to_f64();
    let times = (then + start, lt + start);
    let solids = solids_at(src, live, times, &grid);
    if rows.trail {
        // Where the box's middle was a frame ago, in today's cells: the gas stays
        // put in the comp while the box moves through it.
        let middle = Vec3::from(live.work.air.map(|c| c as f32)) * 0.5;
        let was = cells_place(src, live, times.1).inverse() * cells_place(src, live, times.0);
        let by = (was.transform_point3(middle) - middle) / span as f32;
        first.drift = [by.x, by.y, by.z, 0.0];
    }
    first.drift[3] = p.source_carry / speed as f32;
    first.solids[0] = solids.len() as f32;
    if !solids.is_empty() {
        fx.smoke_solids(ctx, &live.work, &solids, &first);
    }
    let clock = live.ledger.carry;
    let after = |k: u32| clock + span * f64::from(k) / f64::from(p.steps);
    let mut births = live.ledger.births;
    let fed = p.emit.iter().any(|v| *v > FED) && first.emit[3] != EMITS_NOTHING as f32;
    let life = numbers::detail_life(live.ledger.life, fed, &p, span);
    let turns = span / f64::from(p.steps) / life;
    let turned = |k: u32| live.ledger.turns + turns * f64::from(k);
    let steps: Vec<SmokeStep> = (0..p.steps)
        .map(|k| {
            let mut s = first;
            s.fine[3] = after(k) as f32;
            let [a, b] = numbers::starts_again(turned(k), turned(k + 1)).map(f32::from);
            s.maps = [a, b, turned(k + 1) as f32, 0.0];
            let born = numbers::embers_born(p.ember_rate, after(k), after(k + 1));
            s.embers[0] = (births % EMBER_NAMES) as f32;
            s.embers[1] = born.min(EMBERS) as f32;
            births += u64::from(born);
            s.embers[3] = f32::from(births > 0);
            s
        })
        .collect();
    fx.smoke_steps(ctx, &live.work, &steps);
    live.ledger.turns = turned(p.steps);
    live.ledger.life = life;
    live.ledger.carry = after(p.steps);
    live.ledger.births = births;
    live.ledger.frame = f + 1;
    Some(p.steps)
}

fn drawn(live: &Live, look: VolumeLook) -> VolumeOp {
    VolumeOp {
        fields: live.work.fields().clone(),
        flow: Some(VolumeFlow {
            maps: live.work.flow().map(Clone::clone),
            turns: live.ledger.turns as f32,
            rooms: live.work.rooms().clone(),
            embers: (live.ledger.births > 0).then(|| live.work.embers().clone()),
        }),
        look,
    }
}

fn take_live(fx: &FxEngine, ctx: &GpuContext, src: &Source<'_>, name: &[u8; 32]) -> Option<Live> {
    let found = with_store(ctx, |s| {
        s.smoke
            .iter()
            .position(|l| l.name == *name)
            .map(|at| s.smoke.remove(at))
    })?;
    if found.is_some() {
        return found;
    }
    fresh(fx, ctx, src)
}

fn give_back(ctx: &GpuContext, live: Live) {
    let _ = with_store(ctx, |s| {
        s.smoke.insert(0, live);
        let mut bytes = 0;
        let mut first = true;
        s.smoke.retain(|l| {
            bytes += l.work.bytes();
            let stays = first || bytes <= WALK_BYTES;
            first = false;
            stays
        });
    });
}

pub(super) fn drop_oldest(s: &mut super::Store) -> bool {
    let idle = |l: &Live| Arc::strong_count(&l.work) == 1;
    let at = s.smoke.iter().rposition(idle);
    at.map(|at| s.smoke.remove(at)).is_some()
}

fn start_from(fx: &FxEngine, ctx: &GpuContext, src: &Source<'_>, live: &mut Live, target: i64) {
    let here = Some(live.ledger.frame).filter(|f| *f <= target);
    let kept = super::furthest_kept(ctx, &live.name, target, 0)
        .filter(|k| here.is_none_or(|f| k.ledger.frame > f));
    if let Some(kept) = kept {
        fx.smoke_restore(ctx, &live.work, kept.buffer.slice());
        live.ledger = kept.ledger;
    }
    let reached = Some(live.ledger.frame).filter(|f| *f <= target);
    if reached.is_none_or(|r| target - r > KEEP_EVERY) {
        if let Some(baked) = bake::nearest(src.inst.id, &live.name, target, reached) {
            if fx.smoke_write(ctx, &live.work, &baked.bytes) {
                live.ledger = baked.ledger;
                return;
            }
        }
    }
    if reached.is_none() {
        fx.smoke_clear(ctx, &live.work);
        live.ledger = begins(src);
    }
}

fn step_work(live: &Live, steps: u32) -> u64 {
    lumit_gpu::fx::smoke::cell_count(live.work.cells) * u64::from(steps)
}

fn hand_on(ctx: &GpuContext, work: &mut u64, more: u64) {
    *work += more;
    if *work >= super::WORK_PER_SUBMIT {
        *work = 0;
        ctx.flush_paced();
    }
}

/// Keeps where `live` has got to, unless the card is short: a walk then only goes
/// slower, and its frames are the same.
fn keep(fx: &FxEngine, ctx: &GpuContext, live: &Live) {
    if !matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy) {
        return;
    }
    let Some(buffer) = super::kept_in(ctx, |pool| fx.smoke_keep(ctx, &live.work, pool)) else {
        return;
    };
    let buffer = std::sync::Arc::new(buffer);
    let at = state_name(&live.name, live.ledger.frame);
    let ledger = live.ledger;
    let _ = with_store(ctx, |s| s.kept.insert(at, Kept { buffer, ledger }));
}

/// The gas at walk time `t`, as `look` draws it. `None` before the in point, when
/// it can't fit, when the frame is no longer wanted, or with Simulate off and
/// nothing to show.
fn walked(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    t: f64,
    look: VolumeLook,
) -> Option<VolumeOp> {
    if t.is_nan() || t < 0.0 {
        return None;
    }
    let target = (t / src.dt + 1e-6).floor() as i64;
    let name = smoke::definition(src.doc, src.comp, src.layer, src.inst);
    let mut live = take_live(fx, ctx, src, &name)?;
    start_from(fx, ctx, src, &mut live, target);
    let simulates = rows_at(src, t)?.simulate;
    let mut work = 0u64;
    let (began, from) = (web_time::Instant::now(), live.ledger.frame);
    while simulates && live.ledger.frame < target {
        if began.elapsed().as_millis() >= super::SAY_WALKING_AFTER_MS {
            let done = (live.ledger.frame - from) as f32;
            crate::profile::report_walk(done / (target - from).max(1) as f32);
        }
        if crate::cancel::requested() {
            crate::cancel::cut_short();
            give_back(ctx, live);
            return None;
        }
        let Some(steps) = frame_on(fx, ctx, src, &mut live) else {
            give_back(ctx, live);
            return None;
        };
        if live.ledger.frame >= 0 && live.ledger.frame % KEEP_EVERY == 0 {
            keep(fx, ctx, &live);
        }
        if live.ledger.frame < target {
            hand_on(ctx, &mut work, step_work(&live, steps));
        }
    }
    if !simulates && live.ledger.frame == begins(src).frame {
        give_back(ctx, live);
        return None;
    }
    let out = drawn(&live, look);
    give_back(ctx, live);
    Some(out)
}

/// A volume file's frame as the marcher reads it: its field, in its own box.
#[cfg(not(target_arch = "wasm32"))]
fn file_volume(
    ctx: &GpuContext,
    src: &Source<'_>,
    d: &VolumeDraw,
    path: &std::path::Path,
) -> Option<VolumeOp> {
    let LayerKind::Model { item, settings } = &src.layer.kind else {
        return None;
    };
    let frame = (d.t / src.dt + 1e-6).floor() as i64;
    let (fields, bounds) = match super::volume_file::field(ctx, path, frame)? {
        Ok(found) => found,
        Err(wanted) => {
            refused(src.inst.id);
            ctx.leave_out(wanted, ctx.ledger().free(Tier::Vram));
            return None;
        }
    };
    accepted(src.inst.id);
    let scene = crate::model::scene(src.doc, *item)?;
    let tc = d.tc;
    let world = crate::placement::world_placement(src.comp, src.layer, tc, context(src, tc));
    let size = (src.comp.width as f32, src.comp.height as f32);
    let (lo, hi) = (Vec3::from(bounds.min), Vec3::from(bounds.max));
    let to_comp = Mat4::from_cols_array_2d(&world)
        * Mat4::from_cols_array_2d(&crate::model::model_to_comp(settings, &scene.bounds, size));
    let boxed = |lo: Vec3, hi: Vec3| {
        to_comp * Mat4::from_translation(lo) * Mat4::from_scale((hi - lo).max(Vec3::splat(1e-6)))
    };
    let place = boxed(lo, hi);
    let whole = boxed(scene.bounds.min.into(), scene.bounds.max.into());
    let longest = [whole.x_axis, whole.y_axis, whole.z_axis]
        .map(|a| a.truncate().length())
        .into_iter()
        .fold(0.0, f32::max);
    let corner = |c: glam::Vec4| c.truncate().to_array();
    let mut look = d.look;
    look.fade = 0.0;
    look.from_box = [
        corner(place.x_axis),
        corner(place.y_axis),
        corner(place.z_axis),
        corner(place.w_axis),
    ];
    // The file's own density, as thick across as the rows say a simulated one is.
    let as_big = longest.max(1.0) / d.longest.max(1.0);
    look.thickness /= as_big;
    look.fire_gain /= as_big;
    look.base_gain /= as_big;
    look.fire_light *= as_big;
    Some(VolumeOp {
        fields,
        flow: None,
        look,
    })
}

pub(crate) fn walked_volumes(
    fx: &FxEngine,
    ctx: &GpuContext,
    draws: &[VolumeDraw],
) -> Vec<VolumeOp> {
    draws
        .iter()
        .filter_map(|d| {
            let src = Source::find(&d.doc, d.comp, d.layer, d.effect, NO_CLONE)?;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(path) = super::volume_file::path_of(&d.doc, src.layer) {
                return file_volume(ctx, &src, d, &path);
            }
            walked(fx, ctx, &src, d.t, d.look)
        })
        .collect()
}

pub(super) fn bake_walk(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(), AnalysisError> {
    let src = Source::find(doc, comp, layer, effect, NO_CLONE).ok_or(AnalysisError::Unreadable)?;
    let (first, end) = bake::frames_shown(&src);
    if end <= first || super::volume_file_path(doc, src.layer).is_some() {
        return Err(AnalysisError::NoFrames);
    }
    let total = (end - first) as usize;
    report(Progress::Tracking { done: 0, total });
    let ctx = GpuContext::headless().map_err(|_| AnalysisError::Unreadable)?;
    let fx = FxEngine::new(&ctx);
    let mut live = fresh(&fx, &ctx, &src).ok_or(AnalysisError::TooBig)?;
    let name = live.name;
    let dir = bake::start_dir(effect, &name).ok_or(AnalysisError::Unreadable)?;
    fx.smoke_clear(&ctx, &live.work);
    live.ledger = begins(&src);
    let mut writer = bake::Writer::default();
    let mut work = 0u64;
    while live.ledger.frame < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        report(Progress::Tracking {
            done: (live.ledger.frame - first).max(0) as usize,
            total,
        });
        let steps = frame_on(&fx, &ctx, &src, &mut live).ok_or(AnalysisError::Unreadable)?;
        hand_on(&ctx, &mut work, step_work(&live, steps));
        let frame = live.ledger.frame;
        if frame >= 0 && frame % KEEP_EVERY == 0 && frame + KEEP_EVERY > first {
            let bytes = fx
                .smoke_read(&ctx, &live.work)
                .ok_or(AnalysisError::Unreadable)?;
            if writer.write(&dir, &live.ledger, &bytes)? {
                break;
            }
        }
    }
    report(Progress::Tracking { done: total, total });
    Ok(())
}

#[must_use]
pub fn fits(
    fx: &FxEngine,
    ctx: &GpuContext,
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
) -> bool {
    Source::find(doc, comp, layer, effect, NO_CLONE)
        .is_some_and(|src| fresh(fx, ctx, &src).is_some())
}

/// How long one step and one march of `effect`'s box take on the card, in
/// milliseconds, each the fastest of `runs` after `warm` frames to fill it. `None`
/// with no card or no room.
#[must_use]
pub fn timed(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    warm: i64,
    runs: i64,
) -> Option<(f64, f64)> {
    use std::time::Instant;
    let src = Source::find(doc, comp, layer, effect, NO_CLONE)?;
    let ctx = GpuContext::headless().ok()?;
    let fx = FxEngine::new(&ctx);
    let mut live = fresh(&fx, &ctx, &src)?;
    live.ledger.frame = 0;
    let mut step = f64::INFINITY;
    for k in 0..warm + runs {
        let begun = Instant::now();
        frame_on(&fx, &ctx, &src, &mut live)?;
        ctx.flush();
        ctx.device.poll(wgpu::Maintain::Wait);
        if k >= warm {
            step = step.min(begun.elapsed().as_secs_f64() * 1e3);
        }
    }
    let draw = volumes(doc, src.comp, (warm + runs) as f64 * src.dt)
        .into_iter()
        .find(|d| d.effect == effect)?;
    let (w, h) = (src.comp.width, src.comp.height);
    let pose = lumit_core::camera::default_pose(f64::from(w), f64::from(h));
    let [right, up, forward] = lumit_core::camera::axes(pose.rotation_deg);
    let v = |p: (f64, f64, f64)| [p.0 as f32, p.1 as f32, p.2 as f32];
    let op = lumit_gpu::fx::volumetric::HazeOp {
        eye: v(pose.position),
        right: v(right),
        up: v(up),
        forward: v(forward),
        zoom: pose.zoom as f32,
        comp: (w as f32, h as f32),
        scale: 1.0,
        near: 0.0,
        centre: [0.0; 3],
        radius: 1.0,
        lights: Vec::new(),
        volumes: vec![drawn(&live, draw.look)],
        lens: None,
        no_shadow: None,
        sparks: false,
    };
    let depth = fx.far_depth(&ctx, w, h);
    let mut march = f64::INFINITY;
    for _ in 0..runs {
        let begun = Instant::now();
        let _ = fx.haze_scatter(&ctx, &depth, &op, None, None);
        ctx.flush();
        ctx.device.poll(wgpu::Maintain::Wait);
        march = march.min(begun.elapsed().as_secs_f64() * 1e3);
    }
    Some((step, march))
}
