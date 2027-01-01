use lumit_core::fx::effects::particulate::rows_lens::{
    DOF_CAMERA, DOF_OWN, SHOW_DEPTH, SHOW_MOTION,
};
use lumit_core::fx::effects::particulate::Particulate as P;
use lumit_core::fx::params::Params;
use lumit_core::fx::phys::look::Look;
use lumit_core::fx::phys::prepared::Prepared;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::{blackbody, emit_plan, timeline};
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::phys_draw::glow::Glow;
use lumit_gpu::fx::phys_draw::{
    exposure_gain, DrawCamera, DrawLight, DrawPipelines, Iris, LightSum, Pose, StatePick,
    DEPTH_COVERED, DEPTH_SUM, DEPTH_VIEW, EXPOSURE_FSTOP, EXPOSURE_ISO, MOTION_VIEW,
};
use lumit_gpu::fx::phys_map::{OwnLight, StackBase};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

pub(crate) mod arcs;
mod floor;
mod lit;
mod mirror;
mod path;
mod sprites;
mod strands;
pub(crate) mod trails;

use crate::gpufx::AuxSlot;
use crate::sim::Source;

type Tex = wgpu::Texture;

const NEUTRAL_KELVIN: f32 = 5600.0;
const STILL_SHUTTER: f32 = 0.5 / 24.0;
const MOTION_BIAS: f32 = 8_192.0;
const FAR_M: f32 = 10_000.0;

struct Kept {
    pipes: DrawPipelines,
    heat: Tex,
    sum: Option<LightSum>,
    path: path::Kept,
    flakes: Option<lumit_gpu::fx::phys_flake::FlakeBatch>,
    ribbons: Option<lumit_gpu::fx::phys_ribbon::RibbonDraw>,
}

pub(crate) fn let_go(fx: &FxEngine) {
    if let Some(mut kept) = fx.take_kept::<Kept>() {
        kept.sum = None;
        fx.keep(kept);
    }
}

pub(crate) fn flat_camera(ppm: f32, w: u32, h: u32, [x, y]: [f32; 2]) -> (Pose, f32) {
    let ppm = ppm.max(1e-3);
    let zoom = lumit_core::camera::default_zoom(f64::from(w)) as f32;
    (
        Pose {
            pos: [
                (w as f32 * 0.5 - x) / ppm,
                (y - h as f32 * 0.5) / ppm,
                zoom / ppm,
            ],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fwd: [0.0, 0.0, -1.0],
        },
        zoom,
    )
}

fn iris(s: &Settings) -> Iris {
    Iris {
        blades: s.iris_blades.max(0) as u32,
        angle: s.iris_rotation.to_radians(),
        round: s.iris_roundness.clamp(0.0, 1.0),
        aspect: s.iris_squeeze.clamp(0.2, 5.0),
        cat_eye: s.iris_cat_eye,
        rim: s.iris_rim,
        rings: s.iris_rings,
        fringe: s.iris_fringe,
        swirl: s.iris_swirl,
    }
}

fn own_lens(inst: &P, s: &Settings, pose: &Pose, f_px: f32, w: u32) -> (f32, f32) {
    let at = s.emitter();
    let to = [0, 1, 2].map(|i| at[i] - pose.pos[i]);
    let depth = to[0] * pose.fwd[0] + to[1] * pose.fwd[1] + to[2] * pose.fwd[2];
    let focus = (depth * inst.physical_lens.lens_focus / 100.0).max(0.05);
    let fm = f_px / w.max(1) as f32 * (lumit_core::camera::FILM_MM / 1000.0) as f32;
    let fstop = inst.physical_lens.lens_f_stop.max(0.5);
    (focus, fm / fstop * f_px / (focus - fm).max(1e-4))
}

fn on_plane(to_frame: [[f32; 4]; 3], (w, h): (u32, u32)) -> Option<([[f32; 4]; 3], [f32; 3])> {
    let at = |x: f32, y: f32| {
        let row = |r: [f32; 4]| f64::from(r[0] * x + r[1] * y + r[3]);
        let k = row(to_frame[2]);
        (k > 1e-9).then(|| [row(to_frame[0]) / k, row(to_frame[1]) / k, 1.0 / k])
    };
    let (w, h) = (w as f32, h as f32);
    let c = [at(0.0, 0.0)?, at(w, 0.0)?, at(w, h)?, at(0.0, h)?];
    let inv = crate::sim::maps::unsquare(c.map(|p| [p[0], p[1]]))?;
    Some((inv, plane_of(c)?))
}

fn plane_of([a, b, c, _]: [[f64; 3]; 4]) -> Option<[f32; 3]> {
    let plane = solve([a, b, c].map(|p| [p[0], p[1], 1.0]), [a[2], b[2], c[2]])?;
    Some(plane.map(|v| v as f32))
}

fn placed(
    fx: &FxEngine,
    ctx: &GpuContext,
    map: &lumit_gpu::fx::phys_map::PhysMap,
    picture: &Tex,
    to_frame: [[f32; 4]; 3],
    (w, h): (u32, u32),
) -> Option<(Tex, [f32; 3])> {
    let (inv, plane) = on_plane(to_frame, (picture.width(), picture.height()))?;
    let clear = fx.particulate_clear(ctx, w, h);
    let d = lumit_gpu::fx::phys_map::LayerDraw {
        inv,
        wear: [1.0, 0.0, 0.0, 0.0],
        ..Default::default()
    };
    let out = map.draw(ctx, &clear, picture, &d);
    ctx.recycle(clear);
    Some((out?, plane))
}

#[allow(clippy::too_many_arguments)]
fn over_layer(
    fx: &FxEngine,
    ctx: &GpuContext,
    src: &Source<'_>,
    aux: AuxSlot<'_>,
    s: &Settings,
    when: (f64, f64),
    (camera, w_per_m, mode): (&DrawCamera, f32, u32),
    (out, depth, own): (Tex, Tex, OwnLight),
) -> (Tex, Tex, OwnLight) {
    if s.layer_shown == 0 {
        return (out, depth, own);
    }
    let (w, h) = (out.width(), out.height());
    let clear = fx.particulate_clear(ctx, w, h);
    let centre = camera.centre.unwrap_or([w as f32 * 0.5, h as f32 * 0.5]);
    let view = (camera.f_px, centre);
    let layer = crate::sim::phys::draw_layer(ctx, src, aux, &clear, s, when, &camera.open, view);
    ctx.recycle(clear);
    let joined = layer.and_then(|(under, corners)| {
        let near = |z: f64| 1.0 / (z * f64::from(w_per_m)).max(1e-9);
        let plane = plane_of(corners.map(|[x, y, z]| [x, y, near(z)]))?;
        let base = StackBase::Original(plane);
        let lights = [&OwnLight::None, &own];
        let map = crate::sim::phys::map_pipe(ctx)?;
        let joined = map.stack(ctx, (&under, base), mode, (&out, &depth), lights);
        ctx.recycle(under);
        joined
    });
    match joined {
        Some(joined) => {
            ctx.recycle(out);
            joined
        }
        None => (out, depth, own),
    }
}

fn drawn_before(src: &Source<'_>) -> bool {
    src.layer
        .effects
        .iter()
        .take_while(|e| e.id != src.inst.id)
        .any(|e| e.enabled && lumit_core::fx::effects::particulate::rows::on_its_layer(e))
}

pub(crate) fn stacked(
    fx: &FxEngine,
    ctx: &GpuContext,
    input: &Tex,
    (to_frame, keep, mode): ([[f32; 4]; 3], bool, u32),
    (out, depth, own): (Tex, Tex, OwnLight),
) -> (Tex, Tex, OwnLight) {
    let Some(map) = crate::sim::phys::map_pipe(ctx) else {
        return (out, depth, own);
    };
    let joined = if let Some((before, _, _, lit)) = crate::realise::scene::earlier() {
        map.stack(
            ctx,
            (input, StackBase::Scene(&before)),
            mode,
            (&out, &depth),
            [&lit, &own],
        )
    } else if keep {
        placed(fx, ctx, &map, input, to_frame, (out.width(), out.height())).and_then(
            |(under, plane)| {
                let joined = map.stack(
                    ctx,
                    (&under, StackBase::Original(plane)),
                    mode,
                    (&out, &depth),
                    [&OwnLight::None, &own],
                );
                ctx.recycle(under);
                joined
            },
        )
    } else {
        None
    };
    match joined {
        Some(joined) => {
            ctx.recycle(out);
            joined
        }
        None => (out, depth, own),
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn scaled(a: [f64; 3], k: f64) -> [f64; 3] {
    a.map(|v| v * k)
}

fn solve(rows: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let [r0, r1, r2] = rows;
    let det = r0[0] * (r1[1] * r2[2] - r1[2] * r2[1]) - r0[1] * (r1[0] * r2[2] - r1[2] * r2[0])
        + r0[2] * (r1[0] * r2[1] - r1[1] * r2[0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let col = |c: usize| {
        let mut m = rows;
        for (row, v) in m.iter_mut().zip(b) {
            row[c] = v;
        }
        let [a0, a1, a2] = m;
        a0[0] * (a1[1] * a2[2] - a1[2] * a2[1]) - a0[1] * (a1[0] * a2[2] - a1[2] * a2[0])
            + a0[2] * (a1[0] * a2[1] - a1[1] * a2[0])
    };
    Some([col(0) / det, col(1) / det, col(2) / det])
}

fn unit(v: [f64; 3]) -> Option<([f64; 3], f64)> {
    let n = dot(v, v).sqrt();
    (n > 1e-12).then(|| (scaled(v, 1.0 / n), n))
}

pub(crate) fn seen_camera(m: [[f32; 4]; 3], ppm: f32) -> Option<(Pose, f32, [f32; 2], f32)> {
    let k = [f64::from(ppm), -f64::from(ppm), -f64::from(ppm)];
    let row = |r: usize| -> [f64; 3] {
        let src = m.get(r).copied().unwrap_or([0.0; 4]);
        [0, 1, 2].map(|c| f64::from(src[c]) * k[c])
    };
    let b = m.map(|r| f64::from(r[3]));
    let (a0, a1, a2) = (row(0), row(1), row(2));
    let (q2, u22) = unit(a2)?;
    let u12 = dot(a1, q2);
    let (q1, u11) = unit(sub(a1, scaled(q2, u12)))?;
    let u02 = dot(a0, q2);
    let unit_float = dot(a0, q1);
    let (q0, u00) = unit(sub(sub(a0, scaled(q2, u02)), scaled(q1, unit_float)))?;
    let cross = [
        q0[1] * q1[2] - q0[2] * q1[1],
        q0[2] * q1[0] - q0[0] * q1[2],
        q0[0] * q1[1] - q0[1] * q1[0],
    ];
    if dot(cross, q2) <= 0.0 {
        return None;
    }
    let eye = solve([a0, a1, a2], b.map(|v| -v))?;
    let f = (u00 + u11) * 0.5 / u22;
    let centre = [u02 / u22, u12 / u22];
    let to = |v: [f64; 3]| v.map(|c| c as f32);
    Some((
        Pose {
            pos: to(eye),
            right: to(q0),
            up: to(scaled(q1, -1.0)),
            fwd: to(q2),
        },
        f as f32,
        [centre[0] as f32, centre[1] as f32],
        u22 as f32,
    ))
}

pub(crate) struct Rows<'a> {
    pub(crate) inst: P,
    pub(crate) s: Settings,
    pub(crate) ppm: f32,
    pub(crate) px_scale: f32,
    pub(crate) projection: Option<[[f32; 4]; 3]>,
    pub(crate) frame: Option<[f32; 4]>,
    pub(crate) sprite: Option<&'a sprites::Sprite>,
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
    src: &Source<'_>,
    walked: &crate::sim::phys::Walked,
    t: f64,
) -> Option<Tex> {
    let inst = P::read(p);
    let px_scale = P::px_scale_of(p);
    let sprite = sprites::prepare(fx, ctx, p, aux)?;
    let rows = Rows {
        inst,
        s: {
            let mut s = inst.physical_settings(px_scale);
            crate::sim::phys::carry(src, t, &mut s);
            s
        },
        ppm: inst.physical_time.pixels_per_metre,
        px_scale,
        projection: aux
            .schedule()
            .and_then(|sched| sched.projection)
            .filter(|proj| !proj.is_flat())
            .map(|proj| proj.rescaled(px_scale).m),
        frame: lumit_core::fx::schema::frame_rect(p),
        sprite: sprite.as_ref(),
    };
    draw_with(fx, ctx, input, (w, h), &rows, aux, src, walked, t)
}

pub(crate) fn into_step(src: &Source<'_>, t: f64) -> f64 {
    src.comp.motion_blur.drawn.map_or(0.0, |_| {
        let frames = t / src.dt;
        (frames - (frames + 1e-6).floor()).max(0.0)
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_with(
    fx: &FxEngine,
    ctx: &GpuContext,
    input: &Tex,
    (w, h): (u32, u32),
    rows: &Rows<'_>,
    aux: AuxSlot<'_>,
    src: &Source<'_>,
    walked: &crate::sim::phys::Walked,
    t: f64,
) -> Option<Tex> {
    let work = &*walked.work;
    let Rows {
        inst,
        mut s,
        ppm,
        px_scale,
        projection,
        frame,
        sprite,
    } = *rows;
    let derived = Prepared::new(&s);
    let mut look = Look::new(&s, &derived);
    look.ribbon[0] = work.hist as f32;
    if let Some(sp) = sprite {
        look.flake = [1, if inst.particle.align_to_motion { 1 } else { 2 }, 0, 0];
        look.plate[3] = 0.0;
        look.sprite = [
            inst.particle.rotation.to_radians(),
            inst.particle.rotation_jitter.to_radians(),
            inst.particle.spin.to_radians(),
            sp.aspect,
        ];
        look.cells = sp.cells;
        look.fit = sp.fit;
    }
    let life = inst.over_life();
    if let Some(o) = &life {
        look.over_life = o.drives;
        look.speeds = o.speeds;
    }

    let fd = src.dt;
    let timing = emit_plan::timing(src.comp.frame_rate, &s);
    let speed = f64::from(s.sim_speed.max(0.0));
    let at = walked.time();
    let blur = src.comp.motion_blur;
    let share = blur
        .drawn
        .map_or(1.0, |_| src.comp.frame_seconds() / src.dt);
    let part = into_step(src, t);
    let ahead = part * fd * speed;
    let (angle, phase) = (blur.shutter_angle * share, blur.shutter_phase * share);
    let show = inst.physical_lens.display;
    let moving =
        (show == SHOW_MOTION || blur.enabled && src.layer.switches.motion_blur) && angle > 0.0;
    let (open, close, still, gain) = if moving {
        let open = (phase - timing.phase) / 360.0 * fd * speed + ahead;
        let close = open + angle / 360.0 * fd * speed;
        let keep = f64::from(s.real_time_blur);
        let open = close - timeline::window(fd, speed, angle, keep);
        let gain = exposure_gain(
            s.ev,
            s.all_brightness,
            EXPOSURE_ISO,
            EXPOSURE_FSTOP,
            blur.shutter_angle as f32,
            (close - open) as f32,
        );
        (open as f32, close as f32, 0.0, gain)
    } else {
        let gain = exposure_gain(
            s.ev,
            s.all_brightness,
            EXPOSURE_ISO,
            EXPOSURE_FSTOP,
            0.0,
            0.0,
        );
        (ahead as f32, ahead as f32, STILL_SHUTTER, gain)
    };

    if s.carried != 0 {
        s.carried_over(at, fd * speed);
    }
    let at_raster = s.emitter();
    let at_raster = [at_raster[0], -at_raster[1], -at_raster[2]].map(|v| v * ppm);
    let scene = projection
        .filter(|_| inst.in_scene)
        .and_then(|m| crate::realise::scene::physical(m, px_scale, at_raster));
    let shown = show != SHOW_DEPTH && show != SHOW_MOTION;
    let onto = crate::realise::scene::earlier()
        .filter(|_| shown && scene.is_none())
        .and_then(|(before, middle, plane, own)| Some((before, middle, plane?, own)));
    let (w, h) = scene
        .as_ref()
        .map_or_else(|| onto.as_ref().map_or((w, h), |o| o.2 .1), |sc| sc.target);
    let seen = scene.as_ref().map(|sc| sc.to_frame).or(projection);
    let frame = frame.filter(|_| scene.is_none());
    let (pose, f_px, centre, w_per_m) = seen
        .filter(|_| scene.is_some())
        .and_then(|m| seen_camera(m, ppm))
        .map_or_else(
            || {
                let [x, y] = seen.map_or([0.0; 2], |m| [m[0][3], m[1][3]]);
                let Some([left, top, across, down]) = frame else {
                    let (pose, f) = flat_camera(ppm, w, h, [x, y]);
                    return (pose, f, None, 0.0);
                };
                let size = [across, down].map(|n| n.max(1.0) as u32);
                let (pose, f) = flat_camera(ppm, size[0], size[1], [x - left, y - top]);
                let centre = [left + across * 0.5, top + down * 0.5];
                (pose, f, Some(centre), 0.0)
            },
            |(pose, f, c, k)| (pose, f, Some(c), k),
        );
    let lens = match inst.physical_lens.depth_of_field {
        DOF_OWN => {
            let across = frame.map_or(w, |f| f[2] as u32);
            Some(own_lens(&inst, &s, &pose, f_px, across))
        }
        DOF_CAMERA if scene.is_some() => scene.as_ref().and_then(|sc| {
            let zoom = sc.camera.zoom.max(1.0);
            sc.camera.dof.map(|dof| {
                (
                    (dof.focus_distance as f32 / (w_per_m * zoom as f32).max(1e-6)).max(0.05),
                    lumit_core::camera::coc_per_zoom(&dof, zoom) as f32 * f_px,
                )
            })
        }),
        _ => None,
    };
    let (focus, coc_k) = lens.unwrap_or((1.0, 0.0));
    let ends = scene
        .as_ref()
        .and_then(|sc| sc.swept.filter(|_| moving))
        .and_then(|[a, b]| Some([seen_camera(a, ppm)?.0, seen_camera(b, ppm)?.0]))
        .unwrap_or([pose; 2]);
    let camera = DrawCamera {
        open: ends[0],
        close: ends[1],
        shutter: [open, close],
        f_px,
        centre,
        focus,
        coc_k,
        psf: s.spot_px,
        iris: iris(&s),
        depth: {
            let (near, fallback, hide) = scene.as_ref().map_or((0.0, 0.0, 0.0), |sc| {
                let hide = if sc.occluder.is_some() {
                    DEPTH_COVERED
                } else {
                    0.0
                };
                (sc.near, sc.fallback, hide)
            });
            let view = match show {
                SHOW_DEPTH => DEPTH_SUM + DEPTH_VIEW,
                SHOW_MOTION => MOTION_VIEW,
                _ if scene.is_some() => DEPTH_SUM,
                _ => 0.0,
            };
            [w_per_m, near, view + hide, fallback]
        },
        out: {
            let tc = t + src.layer.start_offset.0.to_f64();
            let to_comp = scene.as_ref().map_or(1.0 / px_scale.max(1e-6), |sc| {
                src.comp.width as f32 / sc.target.0.max(1) as f32
            });
            let comp_ppm = src.comp.px_per_metre(tc) as f32;
            [
                ppm / (px_scale * comp_ppm).max(1e-6),
                MOTION_BIAS,
                to_comp,
                FAR_M,
            ]
        },
    };
    let light = DrawLight {
        gain,
        lod: 1.0,
        soft: s.soft_edge != 0,
        feather: s.feather,
        blur_quality: s.blur_quality,
        mix: (inst.mix / 100.0).clamp(0.0, 1.0),
        blend: inst.render.particle_blend,
        glow: Glow {
            amount: inst.physical_colour.glow * 0.004,
            spread: 0.6 + 0.0055 * inst.physical_colour.glow_size,
            white: inst.physical_colour.white_hot * 0.01,
            px: src.comp.height as f32 / (1080.0 * camera.out[2]),
        },
    };

    let mut kept = fx.take_kept::<Kept>().unwrap_or_else(|| {
        let pipes = DrawPipelines::new(ctx);
        let heat = lumit_gpu::fx::phys_draw::heat_table(ctx, &blackbody::table(NEUTRAL_KELVIN));
        Box::new(Kept {
            pipes,
            heat,
            sum: None,
            path: path::Kept::default(),
            flakes: None,
            ribbons: None,
        })
    });
    let depth = (camera.depth[2] as u32 & DEPTH_SUM as u32) != 0;
    if kept
        .sum
        .as_ref()
        .is_none_or(|sum| sum.w != w || sum.h != h || sum.depth != depth)
    {
        kept.sum = None;
        let pipes = &kept.pipes;
        kept.sum = crate::sim::phys::with_room(
            ctx,
            || pipes.light_sum(ctx, w, h, depth),
            || DrawPipelines::light_refusal(ctx, w, h, depth),
        );
    }
    let table = life
        .as_ref()
        .map(|o| lumit_gpu::fx::phys_draw::life_table(ctx, &kept.heat, &o.rows));
    let heat = table.as_ref().unwrap_or(&kept.heat);
    let mut paths = std::mem::take(&mut kept.path);
    let mut flakes = kept.flakes.take();
    let mut ribbons = kept.ribbons.take();
    let out = kept.sum.as_ref().and_then(|sum| {
        let pipes = &kept.pipes;
        pipes.begin(ctx, sum);
        let slots = walked.most_alive().0.max(1);
        if s.show_flow != 2 {
            let pick = StatePick {
                t: at as f32,
                open,
                close,
                still,
                converge: s.homing,
                into_step: part as f32,
                eye: pose.pos,
                ahead: ahead as f32,
                ..StatePick::default()
            };
            let occluder = scene.as_ref().and_then(|sc| sc.occluder.as_ref());
            let from_comp = scene
                .as_ref()
                .map(|sc| sc.from_comp)
                .filter(|m| m.is_finite())
                .unwrap_or_else(|| glam::Mat4::from_scale(glam::Vec3::splat(px_scale)));
            let lights = lit::scene(
                src,
                &s,
                &derived,
                look.albedo_luma,
                &pose,
                (t, at),
                ppm,
                inst.physical_lit.composition_lights.then_some(from_comp),
            );
            let lit = lights.buffer(ctx);
            if lights.volumes() > 0 {
                let dust = fx
                    .take_kept::<lumit_gpu::fx::phys_lit::HazeShadow>()
                    .unwrap_or_else(|| Box::new(lumit_gpu::fx::phys_lit::HazeShadow::new(ctx)));
                dust.build(ctx, &lit, lights.volumes(), &work.state, slots);
                fx.keep(dust);
            }
            let flaked = s.drawn_as != 0 || sprite.is_some();
            let traced = !flaked
                && moving
                && path::lay(
                    ctx,
                    src,
                    walked,
                    (pipes, sum),
                    &camera,
                    &light,
                    path::Look {
                        bytes: look.bytes(),
                        heat,
                        lit: &lit,
                        step: derived.base_step,
                    },
                    occluder,
                    &mut paths,
                );
            let state = lumit_gpu::fx::phys_floor::FloorState {
                look: look.bytes(),
                heat,
                state: &work.state,
                slots,
                pick,
                lit: &lit,
            };
            if flaked {
                flakes
                    .get_or_insert_with(|| lumit_gpu::fx::phys_flake::FlakeBatch::new(ctx))
                    .lay(
                        ctx,
                        (pipes, sum),
                        &camera,
                        &light,
                        &state,
                        (occluder, sprite.map(|sp| &sp.tex)),
                        (s.flake.min(5), lumit_core::fx::phys::flakes::family),
                    );
            } else if !traced {
                pipes.lay_state(
                    ctx,
                    sum,
                    &camera,
                    &light,
                    look.bytes(),
                    heat,
                    &work.state,
                    slots,
                    pick,
                    occluder,
                    &lit,
                );
            }
            if work.hist > 1 && s.ribbon_brightness > 0.0 {
                ribbons
                    .get_or_insert_with(|| lumit_gpu::fx::phys_ribbon::RibbonDraw::new(ctx))
                    .lay(
                        ctx,
                        (pipes, sum),
                        &camera,
                        &light,
                        &state,
                        (occluder, work.hist),
                    );
            }
            if show != SHOW_MOTION && s.shape == 7 && inst.strands.strand_count > 0 {
                strands::lay(ctx, src, (pipes, sum), &camera, &light, occluder, t, &s)?;
            }
            if show != SHOW_MOTION {
                let half = f64::from(STILL_SHUTTER) * 0.5;
                let shutter = if moving {
                    [at + f64::from(open), at + f64::from(close)]
                } else {
                    [at + ahead - half, at + ahead + half]
                };
                let frame = [at, at + fd * speed];
                let arcs = {
                    let drawn = (&camera, &light, occluder);
                    arcs::lay(ctx, pipes, sum, drawn, &s, shutter, frame)?
                };
                let lit = floor::Lit {
                    state: lumit_gpu::fx::phys_floor::FloorState {
                        look: look.bytes(),
                        heat,
                        state: &work.state,
                        slots,
                        pick,
                        lit: &lit,
                    },
                    arcs: arcs.as_ref().map(|(b, n)| (b, *n)),
                    occluder,
                };
                let up = [derived.up[0], derived.up[1], derived.up[2]];
                floor::lay(fx, ctx, src, &s, up, (pipes, sum), &camera, &light, t, lit);
            }
        }
        if s.show_flow != 0 {
            let flow = crate::sim::phys_air::FlowTarget {
                light: sum.light(),
                view: &pipes.view_buffer(ctx, sum, &camera, &light, Default::default()),
                particles: &work.state,
                cap: slots,
                t,
                sim_t: (at + f64::from(open + close) * 0.5) as f32,
            };
            let _ = crate::sim::phys_air::flow(ctx, src, &flow);
        }
        if let Some(sc) = scene.as_ref() {
            let depth = lumit_gpu::fx::phys_draw::depth_texture(ctx, w, h);
            let clear = fx.particulate_clear(ctx, w, h);
            let behind = Some((&depth, sc.occluder.as_ref()));
            let out = pipes.resolve(ctx, sum, &camera, &light, &clear, behind);
            ctx.recycle(clear);
            let size = (input.width(), input.height());
            let picture = crate::realise::scene::layer_plane(size, px_scale).unwrap_or(sc.to_frame);
            let plane = crate::realise::scene::earlier().map_or(Some((picture, size)), |e| e.2);
            let own = crate::realise::scene::own_light(src.inst);
            let (out, depth, own) = match out {
                Some(out) if shown => {
                    let seen = (&camera, w_per_m, light.blend);
                    let drawn = (out, depth, own);
                    let (out, depth, own) = over_layer(fx, ctx, src, aux, &s, (t, at), seen, drawn);
                    let keep = inst.composite_on_original || drawn_before(src);
                    let onto = (picture, keep, light.blend);
                    let (out, depth, own) = stacked(fx, ctx, input, onto, (out, depth, own));
                    (Some(out), depth, own)
                }
                out => (out, depth, OwnLight::All),
            };
            crate::realise::scene::join(depth, sc.middle, plane, own);
            out
        } else {
            let base = if inst.composite_on_original && shown && onto.is_none() {
                None
            } else {
                Some(fx.particulate_clear(ctx, w, h))
            };
            let under = base.as_ref().unwrap_or(input);
            let centre = camera.centre.unwrap_or([w as f32 * 0.5, h as f32 * 0.5]);
            let drawn = shown
                .then(|| {
                    crate::sim::phys::draw_layer(
                        ctx,
                        src,
                        aux,
                        under,
                        &s,
                        (t, at),
                        &camera.open,
                        (camera.f_px, centre),
                    )
                })
                .flatten()
                .map(|(drawn, _)| drawn);
            let out = pipes.resolve(
                ctx,
                sum,
                &camera,
                &light,
                drawn.as_ref().unwrap_or(under),
                None,
            );
            base.into_iter()
                .chain(drawn)
                .for_each(|done| ctx.recycle(done));
            match onto {
                Some((before, middle, (to_frame, raster), lit)) => {
                    let out = out?;
                    let map = crate::sim::phys::map_pipe(ctx)?;
                    let size = (input.width(), input.height());
                    let (flat, plane) = placed(fx, ctx, &map, &out, to_frame, size)?;
                    ctx.recycle(out);
                    let own = crate::realise::scene::own_light(src.inst);
                    let (joined, depth, own) = map.stack(
                        ctx,
                        (&flat, StackBase::Plane(plane)),
                        0,
                        (input, &before),
                        [&own, &lit],
                    )?;
                    ctx.recycle(flat);
                    crate::realise::scene::join(depth, middle, Some((to_frame, raster)), own);
                    Some(joined)
                }
                None => out,
            }
        }
    });
    kept.path = paths;
    kept.flakes = flakes;
    kept.ribbons = ribbons;
    fx.keep(kept);
    out
}
