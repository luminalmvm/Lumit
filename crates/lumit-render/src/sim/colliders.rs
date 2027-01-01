use std::sync::Arc;

use glam::{Mat4, Vec3};
use lumit_core::camera::Place;
use lumit_core::extrude::draws_mesh;
use lumit_core::fx::effects::particulate::{stays, Particulate};
use lumit_core::fx::points::stepped::collider::Collider;
use lumit_core::model::{EffectValue, Layer, LayerKind};
use lumit_gpu::fx::particulate_sim::{ColliderKind, SimCollider};
use lumit_gpu::fx::phys_shape::Shape;
use lumit_gpu::GpuContext;

use super::distances::{self, Distances};
use super::Source;

const MAX_COLLIDERS: usize = 32;

const MAX_EDGES: usize = 1 << 14;

const MOST_DISTANCES: usize = 1 << 24;

const KEPT_TABLES: usize = 4;

const MOST_LIT: usize = 8;

const LEVEL: f64 = 0.35;

const JUST_ABOVE: f64 = 0.02;

type Held = (Arc<Distances>, u32);

pub(super) type Tables = Vec<(Vec<Held>, wgpu::Buffer)>;

#[derive(Clone)]
struct Posed {
    is: SimCollider,
    solid: Option<(Arc<Distances>, Mat4)>,
}

#[derive(Default)]
pub(super) struct Models {
    list: Vec<Held>,
    buffer: Option<wgpu::Buffer>,
    /// What was hit at the last time asked, and when, which is where the next
    /// frame's sweep starts.
    last: Option<(f64, Vec<Posed>)>,
    surface: Option<Option<Arc<[[f32; 4]]>>>,
}

fn rows(p: &Place) -> [[f32; 4]; 3] {
    std::array::from_fn(|r| {
        let m = p.m[r];
        let t = [p.t.0, p.t.1, p.t.2][r];
        [m[0] as f32, m[1] as f32, m[2] as f32, t as f32]
    })
}

pub(super) fn mat_rows(m: &Mat4) -> [[f32; 4]; 3] {
    let r = m.transpose().to_cols_array_2d();
    [r[0], r[1], r[2]]
}

fn both_ways(m: &Mat4) -> ([[f32; 4]; 3], [[f32; 4]; 3]) {
    (mat_rows(&m.inverse()), mat_rows(m))
}

fn same(had: &[Held], list: &[Held]) -> bool {
    had.len() == list.len() && had.iter().zip(list).all(|(a, b)| Arc::ptr_eq(&a.0, &b.0))
}

fn on_card(ctx: &GpuContext, list: &[Held]) -> wgpu::Buffer {
    let kept = super::with_store(ctx, |s| {
        let found = s.solids.iter().find(|(had, _)| same(had, list));
        found.map(|(_, buffer)| buffer.clone())
    });
    if let Some(kept) = kept.flatten() {
        return kept;
    }
    let all: Vec<f32> = list
        .iter()
        .flat_map(|(d, _)| d.values.iter().copied())
        .collect();
    let made = lumit_gpu::fx::particulate_sim::distances_buffer(ctx, &all);
    let _ = super::with_store(ctx, |s| {
        s.solids.truncate(KEPT_TABLES - 1);
        s.solids.insert(0, (list.to_vec(), made.clone()));
    });
    made
}

pub(crate) fn place_mat(p: &Place) -> Mat4 {
    let [a, b, c] = rows(p);
    Mat4::from_cols_array_2d(&[a, b, c, [0.0, 0.0, 0.0, 1.0]]).transpose()
}

/// The layer the particles' pixels are in: the Model layer a Layer emitter names,
/// when it has them born on that model's surface, or their own.
pub(super) fn space<'a>(src: &Source<'a>) -> &'a Layer {
    let named = matches!(src.inst.param("shape"), Some(EffectValue::Choice(9)))
        .then(|| src.inst.layer_ref("emitter_layer"))
        .flatten()
        .and_then(|id| src.comp.layers.iter().find(|l| l.id == id))
        .filter(|l| matches!(l.kind, LayerKind::Model { .. }));
    named
        .filter(|_| lumit_core::fx::effects::particulate::rows::is_scene(src.inst))
        .unwrap_or(src.layer)
}

pub(super) fn held(src: &Source<'_>, tc: f64) -> Option<Place> {
    stays::stays(src.layer, src.inst)
        .then(|| stays::carries(src.doc, src.comp, src.layer, [tc; 2]))
        .flatten()
        .map(|[at, _]| at)
}

fn carried(c: Collider, by: Option<&Place>) -> Collider {
    match by {
        Some(by) => c.carried(by),
        None => c,
    }
}

impl Models {
    pub(super) fn surface(&mut self, src: &Source<'_>) -> Option<Arc<[[f32; 4]]>> {
        self.surface
            .get_or_insert_with(|| crate::realise::scene::surface_of(src.doc, src.comp, src.layer))
            .clone()
    }

    pub(super) fn distances(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }

    fn settle<'d>(&mut self, ctx: &GpuContext, solids: impl Iterator<Item = &'d Arc<Distances>>) {
        let mut list: Vec<Held> = Vec::new();
        let mut at = 0;
        for d in solids {
            let more = d.values.len();
            if list.iter().any(|(had, _)| Arc::ptr_eq(had, d)) || at + more > MOST_DISTANCES {
                continue;
            }
            list.push((Arc::clone(d), at as u32));
            at += more;
        }
        if same(&self.list, &list) {
            return;
        }
        self.buffer = (!list.is_empty()).then(|| on_card(ctx, &list));
        self.list = list;
    }

    /// Everything the particles hit at layer time `lt`, and every edge they read,
    /// each collider's pose at the frame's start the one the frame before ended on.
    pub(super) fn at(
        &mut self,
        ctx: &GpuContext,
        src: &Source<'_>,
        start: f64,
        lt: f64,
        rows_now: &Particulate,
    ) -> (Vec<SimCollider>, Vec<u32>) {
        let offset = src.layer.start_offset.0.to_f64();
        let was = match self.last.take() {
            Some((at, poses)) if at == start => poses,
            _ => {
                let then = src.inputs(start);
                let rows = then.as_ref().map_or(rows_now, |i| &i.rows);
                self.posed(ctx, src, start + offset, rows).0
            }
        };
        let (mut out, edges) = self.posed(ctx, src, lt + offset, rows_now);
        // A layer that comes or goes stands still for the frame.
        if was.len() == out.len() {
            for (c, w) in out.iter_mut().zip(&was) {
                (c.is.was_from, c.is.was_to) = match (&c.solid, &w.solid) {
                    (Some((far, _)), Some((_, place))) => both_ways(&(*place * far.cell_to_model)),
                    _ => (w.is.from, w.is.to),
                };
            }
        }
        let hit = out.iter().map(|c| c.is).collect();
        self.last = Some((lt, out));
        (hit, edges)
    }

    fn posed(
        &mut self,
        ctx: &GpuContext,
        src: &Source<'_>,
        tc: f64,
        rows_now: &Particulate,
    ) -> (Vec<Posed>, Vec<u32>) {
        let context = &src.context(tc);
        let (doc, comp) = (src.doc.as_ref(), src.comp);
        let owner = space(src);
        let by = held(src, tc);
        let mut out = Vec::new();
        let mut edges: Vec<[f32; 4]> = Vec::new();
        let mut grids: Vec<u32> = Vec::new();
        let hits = lumit_core::fx::points::stepped::sim::hit_layers(comp, src.inst, src.layer.id)
            .filter(|l| l.id != owner.id);
        let hits: Vec<_> = hits
            .take(MAX_COLLIDERS)
            .filter_map(|target| {
                let c = Collider::of_in_3d(doc, comp, owner, target, tc, context);
                let c = carried(c, by.as_ref());
                if !draws_mesh(target) {
                    return Some((c, None));
                }
                let solid = distances::solid(doc, comp, target, tc, context)?;
                Some((c, Some(solid)))
            })
            .collect();
        self.settle(ctx, hits.iter().filter_map(|(_, s)| Some(&s.as_ref()?.far)));
        for (c, solid) in hits {
            let Some(solid) = solid else {
                out.push(Posed {
                    is: flat(&c, &mut edges, &mut grids),
                    solid: None,
                });
                continue;
            };
            let known = |(d, _): &&Held| Arc::ptr_eq(d, &solid.far);
            let Some((far, first)) = self.list.iter().find(known) else {
                continue;
            };
            let place = place_mat(c.to_layer()) * solid.place;
            let (from, to) = both_ways(&(place * far.cell_to_model));
            let [nx, ny, nz] = far.cells;
            out.push(Posed {
                is: SimCollider {
                    from,
                    to,
                    was_from: from,
                    was_to: to,
                    lo: [0.0; 2],
                    hi: [0.0; 2],
                    kind: ColliderKind::Model as u32,
                    first: 0,
                    n: 0,
                    cell: 0.0,
                    grid: [*first, nx, ny, nz],
                },
                solid: Some((solid.far, place)),
            });
        }
        if rows_now.motion.ground && rows_now.motion.ground_height.is_finite() {
            let floor = f64::from(comp.height) * 0.5 - f64::from(rows_now.motion.ground_height);
            let c = Collider::ground(comp, owner, tc, context, floor);
            let c = carried(c, by.as_ref());
            out.push(Posed {
                is: SimCollider {
                    kind: ColliderKind::Floor as u32,
                    ..flat(&c, &mut edges, &mut grids)
                },
                solid: None,
            });
        }
        // The grids come after every edge, and say where they are from there.
        let base = edges.len() as u32 * 4;
        for c in out
            .iter_mut()
            .map(|c| &mut c.is)
            .filter(|c| c.kind == ColliderKind::Walls as u32)
        {
            c.grid[0] += base;
            c.grid[1] += base;
        }
        let mut words: Vec<u32> = edges.iter().flatten().map(|v| v.to_bits()).collect();
        words.append(&mut grids);
        (out, words)
    }
}

fn flat(c: &Collider, edges: &mut Vec<[f32; 4]>, grids: &mut Vec<u32>) -> SimCollider {
    let first = edges.len() as u32;
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    let room = MAX_EDGES.saturating_sub(edges.len());
    // An edge the room turned away must not stay in a grid.
    let whole = c.edges().len() <= room;
    for [a, b] in c.edges().iter().take(room) {
        edges.push([a[0], a[1], b[0], b[1]]);
        for k in 0..2 {
            lo[k] = lo[k].min(a[k]).min(b[k]);
            hi[k] = hi[k].max(a[k]).max(b[k]);
        }
    }
    let n = edges.len() as u32 - first;
    let square = n == 4
        && edges[first as usize..]
            .iter()
            .all(|e| e[0] == e[2] || e[1] == e[3]);
    let kind = match (c.is_surface(), square) {
        (false, _) => ColliderKind::Walls,
        (true, true) => ColliderKind::Rect,
        (true, false) => ColliderKind::Shapes,
    };
    let (from, to) = (rows(c.from_layer()), rows(c.to_layer()));
    let mut made = SimCollider {
        from,
        to,
        was_from: from,
        was_to: to,
        lo,
        hi,
        kind: kind as u32,
        first,
        n,
        cell: 1.0,
        grid: [0; 4],
    };
    if kind == ColliderKind::Walls && whole {
        let (origin, cell, size, starts, items) = c.grid();
        made.lo = origin;
        made.cell = cell;
        let at = grids.len() as u32;
        made.grid = [at, at + starts.len() as u32, size[0] as u32, size[1] as u32];
        grids.extend_from_slice(starts);
        grids.extend_from_slice(items);
    } else if kind == ColliderKind::Walls {
        made.n = 0;
    }
    made
}

pub(crate) fn has_solids(src: &Source<'_>) -> bool {
    let flat = !src.layer.switches.three_d;
    lumit_core::fx::points::stepped::sim::hit_layers(src.comp, src.inst, src.layer.id)
        .any(|l| flat || !l.switches.three_d || draws_mesh(l))
}

#[derive(Default)]
pub(crate) struct Solids {
    pub list: Vec<SimCollider>,
    pub head: Vec<u32>,
    pub far: Option<wgpu::Buffer>,
}

pub(crate) fn solids(ctx: &GpuContext, src: &Source<'_>, from: f64, to: f64) -> Solids {
    let now = has_solids(src).then(|| super::reads::inputs(src, to));
    let Some(now) = now.flatten() else {
        return Solids::default();
    };
    let mut models = Models::default();
    let (all, edges) = models.at(ctx, src, from, to, &now.rows);
    let solid = |c: &SimCollider| {
        c.kind == ColliderKind::Walls as u32 || c.kind == ColliderKind::Model as u32
    };
    let list: Vec<SimCollider> = all
        .into_iter()
        .filter(solid)
        .take(lumit_gpu::fx::phys_sim::MOST_SOLIDS)
        .collect();
    if list.is_empty() {
        return Solids::default();
    }
    let head = std::iter::once(1 + edges.len() as u32).chain(edges);
    Solids {
        list,
        head: head.collect(),
        far: models.buffer,
    }
}

pub(crate) fn shapes(solids: &Solids, ppm: f64) -> Vec<Shape> {
    let k = ppm as f32;
    let px = [k, -k, -k];
    let metres = |c: &SimCollider, i: usize| Vec3::from([0, 1, 2].map(|r| c.to[r][i] / px[r]));
    let shape = |c: &SimCollider| {
        let along = [0, 1, 2].map(|i| metres(c, i));
        let cells = [c.grid[1], c.grid[2], c.grid[3]].map(|n| (n as f32 - 1.0) * 0.5);
        let reach: [f32; 3] = std::array::from_fn(|i| along[i].length() * cells[i]);
        let centre = (0..3).fold(metres(c, 3), |at, i| at + along[i] * cells[i]);
        let axis = |i: usize| along[i].normalize_or_zero().extend(reach[i]).to_array();
        Shape {
            to_cell: c
                .from
                .map(|r| [r[0] * px[0], r[1] * px[1], r[2] * px[2], r[3]]),
            axis: [axis(0), axis(1), axis(2)],
            centre: centre
                .extend(reach[0].max(reach[1]).max(reach[2]))
                .to_array(),
            size: [c.grid[1], c.grid[2], c.grid[3], c.grid[0]],
            ..Shape::default()
        }
    };
    let solid = |c: &&SimCollider| c.kind == ColliderKind::Model as u32;
    let usable = |s: &Shape| s.axis.iter().all(|a| a[3] > 0.0) && s.centre[3].is_finite();
    let all = solids.list.iter().filter(solid).map(shape);
    all.filter(usable).take(MOST_LIT).collect()
}

type Card = ([f64; 3], [f64; 3], [f64; 3], [f32; 2], [f32; 2]);

fn card(c: &Collider, ppm: f64) -> Option<Card> {
    if !c.is_surface() || c.edges().is_empty() {
        return None;
    }
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for e in c.edges().iter().flatten() {
        for k in 0..2 {
            lo[k] = lo[k].min(e[k]);
            hi[k] = hi[k].max(e[k]);
        }
    }
    let at = |x: f32, y: f32| {
        let p = c.to_layer().point((f64::from(x), f64::from(y), 0.0));
        [p.0 / ppm, -p.1 / ppm, -p.2 / ppm]
    };
    let o = at(lo[0], lo[1]);
    let u = at(hi[0], lo[1]);
    let v = at(lo[0], hi[1]);
    let edge = |p: [f64; 3]| [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    Some((o, edge(u), edge(v), lo, hi))
}

fn length(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = length(v);
    if l > 0.0 {
        v.map(|c| c / l)
    } else {
        [0.0; 3]
    }
}

fn fill(edges: &[[[f32; 2]; 2]], [lo, hi]: [[f32; 2]; 2], [w, h]: [u32; 2], masks: &mut Vec<u8>) {
    let mut crossed: Vec<f32> = Vec::new();
    for j in 0..h {
        let t = (j as f32 + 0.5) / h as f32;
        let y = lo[1] + t * (hi[1] - lo[1]);
        let across = edges.iter().filter(|[c, d]| (c[1] > y) != (d[1] > y));
        crossed.clear();
        crossed.extend(across.map(|[c, d]| c[0] + (y - c[1]) / (d[1] - c[1]) * (d[0] - c[0])));
        for i in 0..w {
            let s = (i as f32 + 0.5) / w as f32;
            let x = lo[0] + s * (hi[0] - lo[0]);
            let right = crossed.iter().filter(|c| x < **c).count();
            masks.push(if right % 2 == 1 { 255 } else { 0 });
        }
    }
}

pub(super) fn floor_below(
    src: &Source<'_>,
    lt: f64,
    from: [f32; 3],
    up: [f32; 3],
    height: f32,
) -> bool {
    let ppm = super::maps::ppm_at(src, lt);
    let tc = lt + src.layer.start_offset.0.to_f64();
    let context = src.context(tc);
    let by = held(src, tc);
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (from, up) = (from.map(f64::from), up.map(f64::from));
    let under = |l: &Layer| {
        let c = Collider::of_in_3d(src.doc.as_ref(), src.comp, src.layer, l, tc, &context);
        let Some((o, u, v, ..)) = card(&carried(c, by.as_ref()), ppm) else {
            return false;
        };
        let (uu, vv) = (dot(u, u), dot(v, v));
        let level = |edge: [f64; 3], long: f64| dot(edge, up).abs() <= long.sqrt() * LEVEL;
        if !(uu > 0.0 && vv > 0.0 && level(u, uu) && level(v, vv)) {
            return false;
        }
        let n = unit([
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]);
        let gap = [0, 1, 2].map(|k| o[k] - from[k]);
        let drop = dot(gap, n) / dot(up, n);
        let at = [0, 1, 2].map(|k| up[k] * drop - gap[k]);
        let inside = |edge: [f64; 3], long: f64| (0.0..=long).contains(&dot(at, edge));
        dot(from, up) + drop <= f64::from(height) + JUST_ABOVE && inside(u, uu) && inside(v, vv)
    };
    lumit_core::fx::points::stepped::sim::hit_layers(src.comp, src.inst, src.layer.id)
        .filter(|l| l.switches.three_d && !draws_mesh(l))
        .any(under)
}

const MASK_SIDE: f64 = 128.0;

pub(crate) fn cards(
    src: &Source<'_>,
    from: f64,
    to: f64,
    span: f64,
) -> (Vec<lumit_gpu::fx::phys_pipes::PhysCollider>, Vec<u8>) {
    use lumit_gpu::fx::phys_pipes::{PhysCollider, MOST_COLLIDERS};
    let ppm = super::maps::ppm_at(src, from);
    let offset = src.layer.start_offset.0.to_f64();
    let (doc, comp) = (src.doc.as_ref(), src.comp);
    let hits: Vec<&Layer> =
        lumit_core::fx::points::stepped::sim::hit_layers(comp, src.inst, src.layer.id)
            .filter(|l| !draws_mesh(l))
            .take(MOST_COLLIDERS)
            .collect();
    let seen = |lt: f64| {
        let tc = lt + offset;
        let context = src.context(tc);
        let by = held(src, tc);
        hits.iter()
            .map(|l| Collider::of_in_3d(doc, comp, src.layer, l, tc, &context))
            .map(|c| carried(c, by.as_ref()))
            .collect::<Vec<_>>()
    };
    let rate = if span > 0.0 { 1.0 / span } else { 0.0 };
    let mut out = Vec::new();
    let mut masks = Vec::new();
    for (ca, cb) in seen(from).iter().zip(seen(to).iter()) {
        let (Some(a), Some(b)) = (card(ca, ppm), card(cb, ppm)) else {
            continue;
        };
        let half = |x: [f64; 3], y: [f64; 3]| {
            [
                (x[0] + y[0]) * 0.5,
                (x[1] + y[1]) * 0.5,
                (x[2] + y[2]) * 0.5,
            ]
        };
        let per = |x: [f64; 3], y: [f64; 3]| {
            [
                (y[0] - x[0]) * rate,
                (y[1] - x[1]) * rate,
                (y[2] - x[2]) * rate,
            ]
        };
        let (ua, ub, va, vb) = (unit(a.1), unit(b.1), unit(a.2), unit(b.2));
        let u = unit(half(ua, ub));
        let v = unit(half(va, vb));
        let n = unit([
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]);
        let (d_o, d_u, d_v) = (per(a.0, b.0), per(ua, ub), per(va, vb));
        let w = (length(a.1) + length(b.1)) * 0.5;
        let h = (length(a.2) + length(b.2)) * 0.5;
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let moving = [d_o, d_u, d_v].iter().flatten().any(|r| r.abs() > 1e-9);
        let f3 = |p: [f64; 3]| p.map(|c| c as f32);
        let mut made = PhysCollider {
            o: f3(half(a.0, b.0)),
            w: w as f32,
            u: f3(u),
            h: h as f32,
            v: f3(v),
            flags: 1,
            n: f3(n),
            moving: u32::from(moving),
            d_o: f3(d_o),
            d_u: f3(d_u),
            d_v: f3(d_v),
            ..PhysCollider::default()
        };
        let edges = ca.edges();
        let square = edges.len() == 4
            && edges
                .iter()
                .all(|e| e[0][0] == e[1][0] || e[0][1] == e[1][1]);
        if !square {
            let (lo, hi) = (a.3, a.4);
            let (mw, mh) = if w >= h {
                (MASK_SIDE, (MASK_SIDE * h / w).round().max(1.0))
            } else {
                ((MASK_SIDE * w / h).round().max(1.0), MASK_SIDE)
            };
            made.mask_at = masks.len() as u32;
            made.mask_w = mw as u32;
            made.mask_h = mh as u32;
            fill(edges, [lo, hi], [made.mask_w, made.mask_h], &mut masks);
        }
        out.push(made);
    }
    (out, masks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn odd(edges: &[[[f32; 2]; 2]], p: [f32; 2]) -> bool {
        let mut odd = false;
        for [c, d] in edges {
            if (c[1] > p[1]) != (d[1] > p[1])
                && p[0] < c[0] + (p[1] - c[1]) / (d[1] - c[1]) * (d[0] - c[0])
            {
                odd = !odd;
            }
        }
        odd
    }

    #[test]
    fn an_outline_filled_by_rows_is_the_outline_tested_point_by_point() {
        let ring = |points: usize, turns: usize, size: f32| {
            let at = move |i: usize| {
                let a = (i * turns % points) as f32 / points as f32 * std::f32::consts::TAU;
                [a.cos() * size + 31.0, a.sin() * size * 0.7 - 12.0]
            };
            (0..points).map(move |i| [at(i), at((i + 1) % points)])
        };
        let edges: Vec<_> = ring(7, 3, 90.0)
            .chain(ring(200, 1, 40.0))
            .chain(ring(5, 2, 63.5))
            .collect();
        let (lo, hi) = ([-59.0, -75.0], [121.0, 51.0]);
        for [w, h] in [[128u32, 90u32], [31, 128], [1, 1]] {
            let mut rows = Vec::new();
            fill(&edges, [lo, hi], [w, h], &mut rows);
            let mut points = Vec::new();
            for (j, i) in (0..h).flat_map(|j| (0..w).map(move |i| (j, i))) {
                let s = (i as f32 + 0.5) / w as f32;
                let t = (j as f32 + 0.5) / h as f32;
                let p = [lo[0] + s * (hi[0] - lo[0]), lo[1] + t * (hi[1] - lo[1])];
                points.push(if odd(&edges, p) { 255 } else { 0 });
            }
            assert_eq!(rows, points);
        }
    }
}
