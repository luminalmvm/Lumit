//! Shatter burst's pass: one dispatch of `fx_shatter_burst.wgsl`, built the
//! first time one is drawn.

use std::sync::OnceLock;

use crate::GpuContext;

use super::{work_texture, FxEngine};

/// One frame of Shatter burst. Mirrors
/// `lumit_core::fx::effects::shatter_burst::ShatterBurstParams`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShatterBurstOp {
    pub centre: [f32; 2],
    pub disperse: f32,
    pub start_radius: f32,
    pub hollow: f32,
    pub size: f32,
    pub density: f32,
    pub layers: u32,
    pub speed: f32,
    pub spread: f32,
    pub gap: f32,
    pub stretch: f32,
    pub jagged: f32,
    pub turns: f32,
    pub depth: f32,
    pub colour: [f32; 3],
    pub colour_2: [f32; 3],
    pub edge: [f32; 3],
    pub edge_width: f32,
    pub body: f32,
    pub shine: f32,
    pub light: [f32; 3],
    pub refraction: f32,
    pub highlight: f32,
    pub highlight_width: f32,
    pub bevel: f32,
    pub bevel_inset: f32,
    pub clarity: f32,
    pub reflection: f32,
    pub variation: f32,
    pub tilt_range: f32,
    pub spin_turns: f32,
    pub facets: f32,
    pub heat: f32,
    pub fade_from: f32,
    pub seed: u32,
    pub composite: bool,
    pub mix: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    centre: [f32; 2],
    disperse: f32,
    start_radius: f32,
    size: f32,
    density: f32,
    layers: u32,
    speed: f32,
    spread: f32,
    gap: f32,
    stretch: f32,
    turns: f32,
    depth: f32,
    edge_width: f32,
    body: f32,
    shine: f32,
    colour: [f32; 4],
    colour_2: [f32; 4],
    edge: [f32; 4],
    light: [f32; 4],
    refraction: f32,
    fade_from: f32,
    seed: u32,
    composite: u32,
    mix_amt: f32,
    jagged: f32,
    hollow: f32,
    highlight: f32,
    highlight_width: f32,
    bevel: f32,
    bevel_inset: f32,
    clarity: f32,
    reflection: f32,
    variation: f32,
    tilt_range: f32,
    spin_turns: f32,
    facets: f32,
    heat: f32,
    _pad: [f32; 2],
}

pub(super) type LazyShatterBurst = OnceLock<wgpu::ComputePipeline>;

impl FxEngine {
    /// Apply one frame of Shatter burst to a linear working texture, returning
    /// a new texture of the same size.
    pub fn shatter_burst(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &ShatterBurstOp,
    ) -> wgpu::Texture {
        let pipeline = self.shatter_burst.get_or_init(|| {
            let device = &ctx.device;
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fx-shatter-burst"),
                source: wgpu::ShaderSource::Wgsl(
                    super::at_depth(ctx.working(), include_str!("../fx_shatter_burst.wgsl")).into(),
                ),
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-shatter-burst"),
                bind_group_layouts: &[&self.layout],
                push_constant_ranges: &[],
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("fx-shatter-burst"),
                layout: Some(&pl),
                module: &module,
                entry_point: Some("shatter_burst"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let four = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
        let p = Params {
            centre: op.centre,
            disperse: op.disperse,
            start_radius: op.start_radius,
            size: op.size,
            density: op.density,
            layers: op.layers,
            speed: op.speed,
            spread: op.spread,
            gap: op.gap,
            stretch: op.stretch,
            turns: op.turns,
            depth: op.depth,
            edge_width: op.edge_width,
            body: op.body,
            shine: op.shine,
            colour: four(op.colour),
            colour_2: four(op.colour_2),
            edge: four(op.edge),
            light: four(op.light),
            refraction: op.refraction,
            fade_from: op.fade_from,
            seed: op.seed,
            composite: u32::from(op.composite),
            mix_amt: op.mix,
            jagged: op.jagged,
            hollow: op.hollow,
            highlight: op.highlight,
            highlight_width: op.highlight_width,
            bevel: op.bevel,
            bevel_inset: op.bevel_inset,
            clarity: op.clarity,
            reflection: op.reflection,
            variation: op.variation,
            tilt_range: op.tilt_range,
            spin_turns: op.spin_turns,
            facets: op.facets,
            heat: op.heat,
            _pad: [0.0; 2],
        };
        let out = work_texture(ctx, w, h, "fx-shatter-burst-out");
        self.dispatch(ctx, pipeline, src, src, &out, w, h, bytemuck::bytes_of(&p));
        out
    }
}
