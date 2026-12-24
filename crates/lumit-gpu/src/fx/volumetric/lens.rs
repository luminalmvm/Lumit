use super::{march_step, view_entry, HazeOp, MAX_VOLUMES};
use crate::GpuContext;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HazeLens {
    pub reach: f32,
    pub focus: f32,
}

pub(crate) const MOST_TEXELS: f32 = 48.0;
const NEAREST: f32 = 0.02;

pub(super) fn widest(op: &HazeOp) -> Option<(HazeLens, f32)> {
    let lens = op.lens?;
    let (eye, ahead) = (glam::Vec3::from(op.eye), glam::Vec3::from(op.forward));
    let blurred = op
        .volumes
        .iter()
        .take(MAX_VOLUMES)
        .flat_map(|v| {
            let [x, y, z, at] = v.look.from_box.map(glam::Vec3::from);
            (0..8u8).map(move |k| {
                let on = |bit: u8| f32::from(k >> bit & 1);
                at + x * on(0) + y * on(1) + z * on(2)
            })
        })
        .map(|p| (p - eye).dot(ahead) / op.zoom.max(1e-3))
        .filter(|t| *t > 0.0)
        .map(|t| (t - lens.focus).abs() / t.max(NEAREST))
        .fold(0.0, f32::max)
        * lens.reach
        * op.scale;
    (blurred >= 0.5).then_some((lens, blurred))
}

pub(crate) struct LensFx {
    layout: wgpu::BindGroupLayout,
    pipe: wgpu::ComputePipeline,
}

pub(crate) fn wide_texture(ctx: &GpuContext, label: &str, w: u32, h: u32) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: U::STORAGE_BINDING | U::TEXTURE_BINDING | U::COPY_SRC,
        view_formats: &[],
    })
}

impl LensFx {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let picture = |binding| {
            entry(
                binding,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fx-haze-lens"),
                entries: &[
                    entry(
                        0,
                        wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                    ),
                    picture(1),
                    picture(2),
                    picture(3),
                    entry(
                        4,
                        wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: wgpu::TextureFormat::Rgba16Float,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                    ),
                ],
            });
        let module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fx-haze-lens"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_smoke_lens.wgsl").into()),
            });
        let whole = ctx.effect_layout("fx-haze-lens", &[&layout]);
        Self {
            pipe: ctx.compute_pipeline("fx-haze-lens", Some(&whole), &module, "smoke_lens"),
            layout,
        }
    }

    pub(super) fn blurred(
        &self,
        ctx: &GpuContext,
        (light, middle, depth): (&wgpu::Texture, &wgpu::Texture, &wgpu::Texture),
        op: &HazeOp,
        (lens, widest): (HazeLens, f32),
        to_sparks: bool,
    ) -> wgpu::Texture {
        let step = march_step(op);
        let grid = step as f32;
        let numbers = [
            lens.reach * op.scale / grid,
            lens.focus,
            (widest / grid).min(MOST_TEXELS),
            op.near,
            grid,
            (step / 2) as f32,
            f32::from(to_sparks),
            0.0,
        ];
        self.soft(ctx, (light, middle, depth), numbers)
    }

    pub(crate) fn soft(
        &self,
        ctx: &GpuContext,
        (light, middle, depth): (&wgpu::Texture, &wgpu::Texture, &wgpu::Texture),
        numbers: [f32; 8],
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        let (w, h) = (light.width(), light.height());
        let out = wide_texture(ctx, "fx-haze-soft-focus", w, h);
        let uniform = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-haze-lens"),
                contents: bytemuck::cast_slice(&numbers),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let views = [light, middle, depth, &out].map(|t| t.create_view(&Default::default()));
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-haze-lens"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                view_entry(1, &views[0]),
                view_entry(2, &views[1]),
                view_entry(3, &views[2]),
                view_entry(4, &views[3]),
            ],
        });
        let mut enc = ctx.encoder("fx-haze-lens");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-haze-lens"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        drop(pass);
        drop(enc);
        out
    }
}
