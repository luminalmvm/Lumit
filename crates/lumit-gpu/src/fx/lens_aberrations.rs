use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::OnceLock;

use crate::GpuContext;

use super::hologram::{Copies, Halver};
use super::{work_texture, FxEngine};

pub(super) const HALVINGS: u32 = 7;
const EVERY_HALVING_IS_WHOLE: u32 = 1 << HALVINGS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensAberrationsOp {
    pub spherical: f32,
    pub split: f32,
    pub coma: f32,
    pub astig_x: f32,
    pub astig_y: f32,
    pub field: f32,
    pub squeeze: f32,
    pub pupil: [[f32; 4]; 48],
    pub count: u32,
    pub taps_lie_apart: bool,
    pub mix: f32,
    pub half: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    pupil: [[f32; 4]; 48],
    spherical: f32,
    split: f32,
    coma: f32,
    astig_x: f32,
    astig_y: f32,
    field: f32,
    squeeze: f32,
    mix_amt: f32,
    count: u32,
    half: f32,
    levels: u32,
    _pad: u32,
    copies_per_px: [f32; 2],
    _pad1: [f32; 2],
}

type Built = (wgpu::ComputePipeline, wgpu::Sampler, Halver);

pub(super) type LazyLensAberrations = OnceLock<Built>;

pub(super) fn build(ctx: &GpuContext) -> Built {
    let device = &ctx.device;
    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
        label: Some("fx-lens-aberrations"),
        source: wgpu::ShaderSource::Wgsl(
            super::at_depth(ctx.working(), include_str!("../fx_lens_aberrations.wgsl")).into(),
        ),
    });
    let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("fx-lens-aberrations"),
        layout: None,
        module: &module,
        entry_point: Some("lens_aberrations"),
        compilation_options: Default::default(),
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("fx-lens-aberrations"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    (pipeline, sampler, Halver::new(device))
}

impl FxEngine {
    pub fn lens_aberrations(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &LensAberrationsOp,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        if op.mix == 0.0 || [op.spherical, op.coma, op.astig_x, op.astig_y, op.field] == [0.0; 5] {
            return src.clone();
        }
        let (pipeline, sampler, halver) = self.lens_aberrations.get_or_init(|| build(ctx));
        let (copies, [pw, ph]) = if op.taps_lie_apart {
            let padded = [w, h].map(|n| n.next_multiple_of(EVERY_HALVING_IS_WHOLE));
            let kind = Copies::WholeSizeToFewTexels;
            (halver.mips(ctx, src, padded[0], padded[1], kind), padded)
        } else {
            (src.clone(), [w, h])
        };
        let out = work_texture(ctx, w, h, "fx-lens-aberrations-out");
        let params = Params {
            pupil: op.pupil,
            spherical: op.spherical,
            split: op.split,
            coma: op.coma,
            astig_x: op.astig_x,
            astig_y: op.astig_y,
            field: op.field,
            squeeze: op.squeeze,
            mix_amt: op.mix,
            count: op.count,
            half: op.half,
            levels: (copies.mip_level_count() - 1).min(HALVINGS),
            _pad: 0,
            copies_per_px: [1.0 / pw as f32, 1.0 / ph as f32],
            _pad1: [0.0; 2],
        };
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-aberrations"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-lens-aberrations"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &src.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &out.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &copies.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-lens-aberrations");
        {
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-lens-aberrations"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(pipeline);
            cpass.set_bind_group(0, &bind, &[]);
            cpass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        drop(enc);
        out
    }
}
