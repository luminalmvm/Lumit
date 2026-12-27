use super::{work_texture, FxEngine};
use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

const INV_W: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

#[derive(Debug, Clone, Copy)]
pub struct DepthInSceneOp {
    pub target: (u32, u32),
    pub render_scale: f32,
    pub comp: (u32, u32),
    pub zoom: f32,
    pub px_per_metre: f32,
    pub kind: u32,
    pub channel: u32,
    pub invert: bool,
    pub from_point: bool,
    pub near_m: f32,
    pub far_m: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct View {
    frame: [f32; 4],
    comp: [f32; 4],
    range: [f32; 4],
    kind: [u32; 4],
}

pub(super) struct Pipeline {
    layout: wgpu::BindGroupLayout,
    draw: wgpu::RenderPipeline,
}

impl Pipeline {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let module = ctx.device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-depth-in-scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../fx_depth_in_scene.wgsl").into()),
        });
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fx-depth-in-scene"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    picture(1),
                    picture(2),
                ],
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-depth-in-scene"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let draw = ctx
            .device
            .cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fx-depth-in-scene"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("ds_vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("ds_fs"),
                    targets: &[target(ctx.working()), target(INV_W)],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });
        Self { layout, draw }
    }
}

impl FxEngine {
    pub fn depth_in_scene(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        depth: &wgpu::Texture,
        op: &DepthInSceneOp,
    ) -> (wgpu::Texture, wgpu::Texture) {
        let (tw, th) = op.target;
        let out = work_texture(ctx, tw, th, "fx-depth-in-scene");
        ctx.charge_vram(crate::texture_bytes(INV_W, tw, th));
        let inv_w = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-depth-in-scene-depth"),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: INV_W,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let set = self.depth_in_scene.get_or_init(|| Pipeline::new(ctx));
        let uniform = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("fx-depth-in-scene"),
                contents: bytemuck::bytes_of(&View {
                    frame: [tw as f32, th as f32, op.render_scale, 0.0],
                    comp: [op.comp.0 as f32, op.comp.1 as f32, op.zoom, op.px_per_metre],
                    range: [op.near_m, op.far_m, 0.0, 0.0],
                    kind: [
                        op.kind,
                        op.channel,
                        u32::from(op.invert),
                        u32::from(op.from_point),
                    ],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let view_of = |t: &wgpu::Texture| t.create_view(&Default::default());
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-depth-in-scene"),
            layout: &set.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view_of(src)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view_of(depth)),
                },
            ],
        });
        let (out_view, inv_view) = (view_of(&out), view_of(&inv_w));
        let attach = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut enc = ctx.encoder("fx-depth-in-scene");
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fx-depth-in-scene"),
            color_attachments: &[attach(&out_view), attach(&inv_view)],
            ..Default::default()
        });
        rp.set_pipeline(&set.draw);
        rp.set_bind_group(0, &bind, &[]);
        rp.draw(0..3, 0..1);
        drop(rp);
        drop(enc);
        (out, inv_w)
    }
}
