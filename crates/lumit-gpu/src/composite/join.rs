use super::{Compositor, CUT_DEPTH, OVER};
use crate::fx::phys_map::OwnLight;
use crate::mesh::ModelPicture;
use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const CLEAR: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::Zero,
    ..OVER
};

pub(super) const ERASE: wgpu::BlendState = wgpu::BlendState {
    color: CLEAR,
    alpha: CLEAR,
};

/// What a model's picture joins a run with: its shader, its layout, and per
/// sample count and format the draw that lays its depth, the two that draw it
/// in front of and behind what the run laid, the two scene depth draws, and
/// the two a holdout draws in front and behind with.
/// Built the first time a model joins, so a comp with none never builds them.
#[derive(Default)]
pub(super) struct Joins {
    shader: OnceLock<(
        wgpu::ShaderModule,
        wgpu::BindGroupLayout,
        wgpu::PipelineLayout,
    )>,
    #[allow(clippy::type_complexity)]
    sets: Mutex<HashMap<(u32, wgpu::TextureFormat), Arc<[wgpu::RenderPipeline; 13]>>>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct JoinUniform {
    matrix: [[f32; 4]; 4],
    params: [f32; 4],
    flags: [f32; 4],
}

impl Compositor {
    fn join_shader(
        &self,
        ctx: &GpuContext,
    ) -> &(
        wgpu::ShaderModule,
        wgpu::BindGroupLayout,
        wgpu::PipelineLayout,
    ) {
        self.joins.shader.get_or_init(|| {
            let shader = ctx
                .device
                .own_shader(wgpu::include_wgsl!("../model_join.wgsl"));
            let texture = |binding, filterable| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let layout = ctx
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("composite-join"),
                    entries: &[
                        texture(0, true),
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        texture(2, false),
                        texture(4, false),
                        texture(5, false),
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
            let pipeline_layout =
                ctx.device
                    .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("composite-join"),
                        bind_group_layouts: &[&layout],
                        push_constant_ranges: &[],
                    });
            (shader, layout, pipeline_layout)
        })
    }

    pub(super) fn join_set(
        &self,
        ctx: &GpuContext,
        samples: u32,
    ) -> Arc<[wgpu::RenderPipeline; 13]> {
        self.join_set_as(ctx, samples, ctx.working())
    }

    pub(super) fn join_set_as(
        &self,
        ctx: &GpuContext,
        samples: u32,
        format: wgpu::TextureFormat,
    ) -> Arc<[wgpu::RenderPipeline; 13]> {
        let (shader, _, layout) = self.join_shader(ctx);
        let build = || Self::join_pipelines(ctx, samples, format, shader, layout, "fs_join");
        let key = (samples, format);
        if let Some(pipeline) = self
            .joins
            .sets
            .lock()
            .ok()
            .and_then(|sets| sets.get(&key).cloned())
        {
            return pipeline;
        }
        let built = build();
        self.joins.sets.lock().map_or_else(
            |_| built.clone(),
            |mut sets| Arc::clone(sets.entry(key).or_insert_with(|| built.clone())),
        )
    }

    pub(super) fn join_layout(&self, ctx: &GpuContext) -> &wgpu::BindGroupLayout {
        &self.join_shader(ctx).1
    }

    pub(super) fn join_pipelines(
        ctx: &GpuContext,
        samples: u32,
        format: wgpu::TextureFormat,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        drawn: &str,
    ) -> Arc<[wgpu::RenderPipeline; 13]> {
        {
            let make = |entry: &str,
                        blend: Option<wgpu::BlendState>,
                        write_mask: wgpu::ColorWrites,
                        depth: Option<(bool, wgpu::CompareFunction)>| {
                ctx.device
                    .cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("composite-join"),
                        layout: Some(layout),
                        vertex: wgpu::VertexState {
                            module: shader,
                            entry_point: Some("vs_join"),
                            buffers: &[],
                            compilation_options: Default::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: shader,
                            entry_point: Some(entry),
                            targets: &[Some(wgpu::ColorTargetState {
                                format,
                                blend,
                                write_mask,
                            })],
                            compilation_options: Default::default(),
                        }),
                        primitive: Default::default(),
                        depth_stencil: depth.map(|(write, compare)| wgpu::DepthStencilState {
                            format: CUT_DEPTH,
                            depth_write_enabled: write,
                            depth_compare: compare,
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: wgpu::MultisampleState {
                            count: samples,
                            ..Default::default()
                        },
                        multiview: None,
                        cache: None,
                    })
            };
            use wgpu::{ColorWrites as W, CompareFunction as C};
            let veil = format!("{drawn}_veil");
            let over = Some(wgpu::BlendState {
                color: OVER,
                alpha: OVER,
            });
            let nearest = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Min,
            };
            Arc::new([
                make(
                    "fs_join_cut",
                    None,
                    W::empty(),
                    Some((true, C::GreaterEqual)),
                ),
                make(drawn, over, W::ALL, Some((false, C::Equal))),
                make(drawn, over, W::ALL, Some((false, C::Less))),
                make(
                    "fs_join_depth",
                    Some(wgpu::BlendState {
                        color: nearest,
                        alpha: nearest,
                    }),
                    W::ALL,
                    None,
                ),
                make("fs_join_depth", None, W::ALL, None),
                // A holdout puts back what was under the run, so it replaces.
                make("fs_join", None, W::ALL, Some((false, C::Equal))),
                make("fs_join", None, W::ALL, Some((false, C::Less))),
                make(drawn, Some(ERASE), W::ALL, Some((false, C::Equal))),
                make(drawn, Some(ERASE), W::ALL, Some((false, C::Less))),
                make(&veil, over, W::ALL, Some((false, C::Always))),
                make(&veil, Some(ERASE), W::ALL, Some((false, C::Always))),
                make(drawn, over, W::ALL, Some((false, C::GreaterEqual))),
                make(drawn, Some(ERASE), W::ALL, Some((false, C::GreaterEqual))),
            ])
        }
    }

    pub(super) fn join_group(
        &self,
        ctx: &GpuContext,
        model: &ModelPicture,
        matrix: [[f32; 4]; 4],
        params: [f32; 4],
        flags: [f32; 4],
        plate: Option<&wgpu::Texture>,
    ) -> wgpu::BindGroup {
        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("composite-join"),
                contents: bytemuck::bytes_of(&JoinUniform {
                    matrix,
                    params,
                    flags,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let own = match &model.veil {
            Some(OwnLight::Part(share)) => share,
            Some(OwnLight::All) => &self.white,
            Some(OwnLight::None) | None => &self.black,
        };
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite-join"),
            layout: &self.join_shader(ctx).1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view(&model.colour)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view(&model.depth)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&view(
                        plate.unwrap_or(&self.black),
                    )),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&view(own)),
                },
            ],
        })
    }
}
