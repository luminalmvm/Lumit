use lumit_core::fx::phys::settings::Settings;
use lumit_gpu::fx::phys_draw::queue::Queue;
use lumit_gpu::fx::phys_draw::{DrawCamera, DrawLight, DrawPipelines, LightSum};
use lumit_gpu::fx::phys_floor::{FloorGlow, FloorPlane, FloorState, FloorTarget, Surface, SIDE};
use lumit_gpu::fx::phys_shape::{Shape, ShapeGlow};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::sim::Source;

type V = [f32; 3];

pub(super) fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn add(a: V, b: V, k: f32) -> V {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    if l > 1e-12 {
        a.map(|c| c / l)
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn grid(centre: V, u: V, v: V, n: V, cell: f32) -> (V, V, V, V, f32) {
    let half = cell * (SIDE / 2) as f32;
    let origin = add(add(centre, u, -half), v, -half);
    (origin, u, v, n, cell)
}

pub(super) struct Lit<'a> {
    pub(super) state: FloorState<'a>,
    pub(super) arcs: Option<(&'a wgpu::Buffer, u32)>,
    pub(super) occluder: Option<&'a wgpu::Texture>,
}

fn axes(up: V) -> (V, V, V) {
    let n = unit(up);
    let u = unit(cross(
        if n[1].abs() < 0.9 {
            [0.0, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        },
        n,
    ));
    (n, u, cross(n, u))
}

fn surface(s: &Settings, u: V, v: V) -> Surface {
    let on = s.mirror_on != 0 && s.floor_on != 0;
    Surface {
        u: [u[0], u[1], u[2], s.surface_size.max(1e-4)],
        v: [v[0], v[1], v[2], 0.0],
        kind: if on { s.surface } else { 0 },
        seed: s.seed as u32,
        invert: s.surface_invert,
        mode: s.surface_sets.max(0) as u32,
        puddles: s.surface_puddles,
        black: s.surface_black,
        white: s.surface_white,
        floor: s.surface_in_floor_glow,
        ..Surface::default()
    }
}

fn shapes(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    [gain, share, soft]: [f32; 3],
    t: f64,
    lit: &Lit<'_>,
    target: &FloorTarget<'_>,
) {
    if target.occluder.is_none() {
        return;
    }
    let solids = crate::sim::colliders::solids(ctx, src, t, t);
    let list = crate::sim::colliders::shapes(&solids, crate::sim::maps::ppm_at(src, t));
    let Some(far) = solids.far.as_ref().filter(|_| !list.is_empty()) else {
        return;
    };
    let room = || {
        (
            ShapeGlow::bytes(),
            ctx.ledger().free(lumit_budget::Tier::Vram),
        )
    };
    let made = || crate::sim::phys::with_room(ctx, || ShapeGlow::new(ctx), room).map(Box::new);
    let Some(kept) = fx.take_kept::<ShapeGlow>().or_else(made) else {
        return;
    };
    for shape in list {
        let shape = Shape {
            gain: [gain, share, soft, 0.0],
            ..shape
        };
        kept.light(ctx, &shape, far, &lit.state, lit.arcs, target);
    }
    fx.keep(kept);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lay(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    s: &Settings,
    up: V,
    (pipes, sum): (&DrawPipelines, &LightSum),
    camera: &DrawCamera,
    light: &DrawLight,
    t: f64,
    mut lit: Lit<'_>,
) {
    let floor = s.floor_on != 0 && s.floor_glow > 0.0;
    let layers = s.floor_glow > 0.0 && s.layer_glow > 0.0;
    let mirrors = s.mirror_on != 0;
    if !floor && !layers && !mirrors {
        return;
    }
    let (cards, masks) = crate::sim::colliders::cards(src, t, t, 0.0);
    let (n, u, v) = axes(up);
    let ground = surface(s, u, v);
    let view = pipes.view_buffer(ctx, sum, camera, light, Queue::default());
    let target = FloorTarget {
        light: sum.light(),
        view: &view,
        w: sum.w,
        h: sum.h,
        occluder: lit.occluder,
    };
    if mirrors {
        let jobs = super::mirror::Jobs {
            state: &lit.state,
            arcs: lit.arcs,
            cards: &cards,
            masks: &masks,
        };
        super::mirror::put(
            fx,
            ctx,
            (pipes, sum),
            camera,
            light,
            s,
            n,
            &ground,
            &jobs,
            &target,
        );
    }
    let pick = lit.state.pick;
    let (open, close) = if pick.still > 0.0 {
        (-pick.still * 0.5, pick.still * 0.5)
    } else {
        (pick.open, pick.close)
    };
    let window = (close - open).max(1e-9);
    let smooth = s.floor_glow_smoothing.max(0.0);
    lit.state.pick.open = open - smooth * 0.5;
    lit.state.pick.close = close + smooth * 0.5;
    lit.state.pick.still = 0.0;
    let gain = s.floor_glow * s.floor_albedo / std::f32::consts::PI * light.gain * light.lod;
    let soft = s.floor_glow_softness.max(0.0);
    if layers {
        let share = window / (window + smooth);
        shapes(
            fx,
            ctx,
            src,
            [gain * s.layer_glow, share, soft],
            t,
            &lit,
            &target,
        );
    }
    if !floor && (!layers || cards.is_empty()) {
        return;
    }
    let Some(kept) = fx.take_kept::<FloorGlow>().or_else(|| {
        crate::sim::phys::with_room(
            ctx,
            || FloorGlow::new(ctx),
            || {
                (
                    FloorGlow::bytes(),
                    ctx.ledger().free(lumit_budget::Tier::Vram),
                )
            },
        )
        .map(Box::new)
    }) else {
        return;
    };
    let plane = |(origin, u, v, n, cell): (V, V, V, V, f32), gain: f32, own: i32, shadows: u32| {
        FloorPlane {
            origin,
            cell,
            u,
            soft,
            v,
            gain,
            n,
            scale: window / (window + smooth),
            count: 0,
            level: 0,
            own,
            shadows,
        }
    };
    if floor {
        let at = s.emitter();
        let centre = add(at, n, s.floor_height - dot(at, n));
        let cell = (s.floor_glow_size / SIDE as f32).max(1e-6);
        let p = plane(grid(centre, u, v, n, cell), gain, -1, cards.len() as u32);
        kept.light(
            ctx, &p, &ground, &lit.state, lit.arcs, &cards, &masks, &target,
        );
    }
    if layers {
        let eye = camera.open.pos;
        for (i, c) in cards.iter().enumerate() {
            let centre = add(add(c.o, c.u, c.w * 0.5), c.v, c.h * 0.5);
            let toward = dot(add(eye, centre, -1.0), c.n) >= 0.0;
            let n = if toward { c.n } else { c.n.map(|k| -k) };
            let cell = ((c.w * c.w + c.h * c.h).sqrt() * 0.5 / (0.7 * (SIDE / 2) as f32))
                .max(s.floor_glow_size / SIDE as f32)
                .max(1e-6);
            let p = plane(
                grid(centre, c.u, c.v, n, cell),
                gain * s.layer_glow,
                i as i32,
                0,
            );
            kept.light(
                ctx, &p, &ground, &lit.state, lit.arcs, &cards, &masks, &target,
            );
        }
    }
    fx.keep(kept);
}
