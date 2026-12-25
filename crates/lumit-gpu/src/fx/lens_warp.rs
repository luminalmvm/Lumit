use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::OnceLock;

use crate::GpuContext;

use super::{work_texture, FxEngine};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensWarpOp {
    pub k1: f32,
    pub k1_vertical: f32,
    pub k2: f32,
    pub k3: f32,
    pub p1: f32,
    pub p2: f32,
    pub squeeze: f32,
    pub centre: [f32; 2],
    pub norm: f32,
    pub zoom: f32,
    pub breathe: [f32; 2],
    pub reverse: bool,
    pub edge: u32,
    pub mix: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    centre: [f32; 2],
    norm: f32,
    zoom: f32,
    k1: f32,
    k1_vertical: f32,
    k2: f32,
    k3: f32,
    p1: f32,
    p2: f32,
    squeeze: f32,
    mix_amt: f32,
    breathe: [f32; 2],
    edge: u32,
    reverse: u32,
    matte_on: f32,
    _pad: [f32; 3],
}

pub(super) type LazyLensWarp = OnceLock<wgpu::ComputePipeline>;

pub(super) fn build(ctx: &GpuContext, layout: &wgpu::BindGroupLayout) -> wgpu::ComputePipeline {
    let device = &ctx.device;
    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
        label: Some("fx-lens-warp"),
        source: wgpu::ShaderSource::Wgsl(
            super::at_depth(ctx.working(), include_str!("../fx_lenswarp.wgsl")).into(),
        ),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fx-lens-warp"),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("fx-lens-warp"),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("lens_warp"),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl FxEngine {
    pub fn lens_warp(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &LensWarpOp,
    ) -> wgpu::Texture {
        let pipeline = self.lens_warp.get_or_init(|| build(ctx, &self.layout));
        let out = work_texture(ctx, w, h, "fx-lens-warp-out");
        self.dispatch_matted(
            ctx,
            pipeline,
            src,
            src,
            matte,
            &out,
            w,
            h,
            bytemuck::bytes_of(&Params {
                centre: op.centre,
                norm: op.norm,
                zoom: op.zoom,
                k1: op.k1,
                k1_vertical: op.k1_vertical,
                k2: op.k2,
                k3: op.k3,
                p1: op.p1,
                p2: op.p2,
                squeeze: op.squeeze,
                mix_amt: op.mix,
                breathe: op.breathe,
                edge: op.edge,
                reverse: u32::from(op.reverse),
                matte_on: f32::from(matte.is_some()),
                _pad: [0.0; 3],
            }),
        );
        out
    }
}
