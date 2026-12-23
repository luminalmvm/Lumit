use lumit_core::fx::phys::settings::Settings;
use lumit_gpu::fx::phys_draw::{DrawCamera, DrawLight, DrawPipelines, LightSum};
use lumit_gpu::fx::phys_floor::{FloorState, FloorTarget, Surface};
use lumit_gpu::fx::phys_mirror::{Mirror, MirrorArgs};
use lumit_gpu::fx::phys_pipes::PhysCollider;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

pub(super) struct Jobs<'a> {
    pub(super) state: &'a FloorState<'a>,
    pub(super) arcs: Option<(&'a wgpu::Buffer, u32)>,
    pub(super) cards: &'a [PhysCollider],
    pub(super) masks: &'a [u8],
}

#[allow(clippy::too_many_arguments)]
pub(super) fn put(
    fx: &FxEngine,
    ctx: &GpuContext,
    (pipes, sum): (&DrawPipelines, &LightSum),
    camera: &DrawCamera,
    light: &DrawLight,
    s: &Settings,
    up: [f32; 3],
    ground: &Surface,
    jobs: &Jobs<'_>,
    target: &FloorTarget<'_>,
) {
    let floor = s.floor_on != 0 && s.mirror_in != 2;
    let cards = if s.mirror_in == 1 {
        0
    } else {
        jobs.cards.len() as u32
    };
    if !floor && cards == 0 {
        return;
    }
    let f0 = s.mirror_strength.clamp(0.0, 1.0);
    let args = MirrorArgs {
        plane: [up[0], up[1], up[2], s.floor_height],
        f0,
        f90: f0 + s.mirror_fresnel.clamp(0.0, 1.0) * (1.0 - f0),
        falloff: s.mirror_falloff.max(0.0),
        rough: s.mirror_blur.max(0.0),
        streak: s.mirror_streaks.max(0.0),
        haze: s.mirror_haze.clamp(0.0, 1.0),
        count: 0,
        floor: u32::from(floor),
        cards,
        pad: [0; 3],
    };
    let mirror = fx
        .take_kept::<Mirror>()
        .unwrap_or_else(|| Box::new(Mirror::new(ctx)));
    mirror.put(
        ctx,
        sum.queue(),
        &args,
        ground,
        jobs.state,
        jobs.arcs,
        jobs.cards,
        jobs.masks,
        target,
    );
    pipes.lay_queued(ctx, sum, camera, light, target.occluder, 0);
    fx.keep(mirror);
}
