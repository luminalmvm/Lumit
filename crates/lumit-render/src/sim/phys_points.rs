use lumit_core::fx::effects::particulate::Particulate as P;
use lumit_core::fx::params::Params;
use lumit_core::fx::phys::blackbody;
use lumit_core::fx::phys::look::Look;
use lumit_core::fx::phys::prepared::Prepared;
use lumit_core::fx::points::{PointsStream, Projection, CAP_HARD};
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::phys_draw::{
    exposure_gain, heat_table, life_table, StatePick, EXPOSURE_FSTOP, EXPOSURE_ISO,
};
use lumit_gpu::fx::phys_lit::LitScene;
use lumit_gpu::fx::phys_points::{PhysPoint, PhysPoints};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use super::Source;
use crate::gpufx::AuxSlot;

const NEUTRAL_KELVIN: f32 = 5600.0;
const STILL_SHUTTER: f32 = 0.5 / 24.0;

struct Kept {
    pipe: PhysPoints,
    heat: wgpu::Texture,
}

pub(crate) fn stream(
    fx: &FxEngine,
    ctx: &GpuContext,
    (w, h): (u32, u32),
    p: Params<'_>,
    aux: AuxSlot<'_>,
) -> Option<PointsStream> {
    let sched = aux.schedule()?;
    let carried = sched.trails.as_ref()?;
    let (effect, _) = aux.op();
    let src = Source::find(
        &carried.doc,
        carried.comp,
        carried.layer,
        effect,
        carried.clone,
    )?;
    let walked = super::phys::walked_at(ctx, &src, sched.t, super::phys::emitter_picture(aux))?;
    if crate::cancel::requested() {
        return None;
    }
    let inst = P::read(p);
    let px_scale = P::px_scale_of(p);
    let s = inst.physical_settings(px_scale);
    let derived = Prepared::new(&s);
    let mut look = Look::new(&s, &derived);
    look.ribbon[0] = walked.work.hist as f32;
    let life = inst.over_life();
    if let Some(o) = &life {
        look.over_life = o.drives;
        look.speeds = o.speeds;
    }
    let ppm = inst.physical_time.pixels_per_metre.max(1e-3);
    let placed = sched
        .projection
        .filter(|m| !m.is_flat())
        .map(|m| m.rescaled(px_scale));
    let zoom = lumit_core::camera::default_zoom(f64::from(w)) as f32;
    let [sx, sy] = placed.map_or([0.0; 2], |m| [m.m[0][3], m.m[1][3]]);
    let (half_w, half_h) = (w as f32 * 0.5, h as f32 * 0.5);
    let eye = [(half_w - sx) / ppm, (sy - half_h) / ppm, zoom / ppm];
    let lit = LitScene {
        tint: s.lit_tint,
        sun: [
            derived.lit_direction[0],
            derived.lit_direction[1],
            derived.lit_direction[2],
        ],
        forward: [0.0, 0.0, -1.0],
        albedo_luma: look.albedo_luma,
        ..LitScene::default()
    }
    .buffer(ctx);
    let kept = fx.take_kept::<Kept>().unwrap_or_else(|| {
        Box::new(Kept {
            pipe: PhysPoints::new(ctx),
            heat: heat_table(ctx, &blackbody::table(NEUTRAL_KELVIN)),
        })
    });
    let table = life.as_ref().map(|o| life_table(ctx, &kept.heat, &o.rows));
    let ahead =
        crate::gpufx_phys::into_step(&src, sched.t) * src.dt * f64::from(s.sim_speed.max(0.0));
    let pick = StatePick {
        t: walked.time() as f32,
        open: ahead as f32,
        close: ahead as f32,
        still: 1.0,
        converge: s.homing,
        eye,
        ..StatePick::default()
    };
    let work = &walked.work;
    let read = super::phys::with_room(
        ctx,
        || {
            let heat = table.as_ref().unwrap_or(&kept.heat);
            let state = &work.state;
            kept.pipe
                .read(ctx, look.bytes(), heat, state, work.cap, pick, &lit)
        },
        || PhysPoints::refusal(ctx, work.cap),
    );
    fx.keep(kept);
    let mut points: Vec<PhysPoint> = read?.into_iter().filter(|q| q.alive > 0.0).collect();
    points.sort_by_key(|q| q.id);
    let skip = points.len().saturating_sub(CAP_HARD as usize);
    let gain = exposure_gain(
        s.ev,
        s.all_brightness,
        EXPOSURE_ISO,
        EXPOSURE_FSTOP,
        0.0,
        0.0,
    );
    let px = |v: [f32; 3]| [v[0] * ppm, -v[1] * ppm, -v[2] * ppm];
    let flat = Projection {
        m: [
            [1.0, 0.0, half_w / zoom, sx],
            [0.0, 1.0, half_h / zoom, sy],
            [0.0, 0.0, 1.0 / zoom, 1.0],
        ],
    };
    let mut out = PointsStream {
        projection: placed.filter(|_| inst.in_scene).unwrap_or(flat),
        ..Default::default()
    };
    let angle = inst.particle.rotation.to_radians();
    let jitter = inst.particle.rotation_jitter.to_radians();
    let spin = inst.particle.spin.to_radians();
    for q in points.iter().skip(skip) {
        out.position.push(px(q.pos));
        out.speed.push(px(q.speed));
        out.age.push(q.age);
        out.life.push(q.life);
        let size = q.diameter * ppm;
        let r = (size * 0.5).max(s.spot_px);
        let k = gain * STILL_SHUTTER / (std::f32::consts::PI * r * r).max(1e-6);
        out.size.push(size);
        let sample =
            q.id.wrapping_mul(0x9e37_79b9)
                .wrapping_add(7u32.wrapping_mul(0x85eb_ca6b));
        let offset =
            lumit_core::fx::phys::twin::unit_float(lumit_core::fx::phys::twin::mix32(sample)) - 0.5;
        let mut rotation = angle + jitter * offset + spin * q.age;
        if inst.particle.align_to_motion && (q.speed[0] != 0.0 || q.speed[1] != 0.0) {
            rotation += (-q.speed[1]).atan2(q.speed[0]);
        }
        out.rotation.push(rotation);
        out.colour
            .push([q.rgb[0] * k, q.rgb[1] * k, q.rgb[2] * k, 1.0]);
        out.id.push(u64::from(q.id));
    }
    Some(out.rescaled(1.0 / px_scale.max(1e-6)))
}
