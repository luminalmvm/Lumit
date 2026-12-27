use super::{v4, view_entry, HazeOp, VolumeOp};
use crate::fx::smoke::EMBERS;
use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Shown {
    eye: [f32; 4],
    right: [f32; 4],
    down: [f32; 4],
    ahead: [f32; 4],
    from_box: [[f32; 4]; 4],
    cells: [f32; 4],
    low: [f32; 4],
    high: [f32; 4],
    more: [f32; 4],
}

fn shown(op: &HazeOp, v: &VolumeOp, air: wgpu::Extent3d) -> Shown {
    let l = &v.look;
    let lens = op.lens.map_or([0.0; 2], |l| [l.reach * op.scale, l.focus]);
    let [x, y, z, at] = l.from_box;
    let air = [air.width, air.height, air.depth_or_array_layers].map(|c| c as f32);
    Shown {
        eye: v4(op.eye, op.zoom),
        right: v4(op.right, op.comp.0),
        down: v4(op.up, op.comp.1),
        ahead: v4(op.forward, op.scale),
        from_box: [v4(x, lens[0]), v4(y, lens[1]), v4(z, 0.0), v4(at, 0.0)],
        cells: v4(air, l.ember_trail),
        low: v4(l.fire_low, l.white_hot),
        high: v4(l.fire_high, l.ember_gain),
        more: [l.ember_size, l.thickness, op.near, l.fire_opacity],
    }
}

pub(super) struct EmberFx {
    layout: wgpu::BindGroupLayout,
    clamped: wgpu::Sampler,
    pipe: wgpu::RenderPipeline,
}

impl EmberFx {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        use wgpu::ShaderStages as S;
        let device = &ctx.device;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = |filterable, view_dimension| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-haze-embers"),
            entries: &[
                entry(
                    0,
                    S::VERTEX_FRAGMENT,
                    buffer(wgpu::BufferBindingType::Uniform),
                ),
                entry(
                    1,
                    S::VERTEX,
                    buffer(wgpu::BufferBindingType::Storage { read_only: true }),
                ),
                entry(2, S::VERTEX, texture(true, wgpu::TextureViewDimension::D3)),
                entry(
                    3,
                    S::VERTEX,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    4,
                    S::VERTEX_FRAGMENT,
                    texture(false, wgpu::TextureViewDimension::D2),
                ),
            ],
        });
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-haze-embers"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_smoke_embers.wgsl").into()),
        });
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipe = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fx-haze-embers"),
            layout: Some(&ctx.effect_layout("fx-haze-embers", &[&layout])),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("ember_out"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("ember_light"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: add,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self {
            layout,
            clamped: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-haze-embers"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipe,
        }
    }

    pub(super) fn drawn(
        &self,
        ctx: &GpuContext,
        depth: &wgpu::Texture,
        op: &HazeOp,
        volumes: &[&VolumeOp],
    ) -> wgpu::TextureView {
        use wgpu::util::DeviceExt;
        let out = ctx
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("fx-haze-embers"),
                size: depth.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let v_depth = depth.create_view(&Default::default());
        let groups: Vec<wgpu::BindGroup> = volumes
            .iter()
            .filter_map(|v| {
                let flow = v.flow.as_ref()?;
                let shown = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-haze-embers"),
                        contents: bytemuck::bytes_of(&shown(op, v, flow.maps[0].size())),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let fields = v.fields.create_view(&Default::default());
                Some(ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-haze-embers"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: shown.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: flow.embers.as_ref()?.as_entire_binding(),
                        },
                        view_entry(2, &fields),
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&self.clamped),
                        },
                        view_entry(4, &v_depth),
                    ],
                }))
            })
            .collect();
        let mut enc = ctx.encoder("fx-haze-embers");
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fx-haze-embers"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipe);
        for group in &groups {
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..4, 0..EMBERS);
        }
        drop(pass);
        drop(enc);
        out
    }
}
