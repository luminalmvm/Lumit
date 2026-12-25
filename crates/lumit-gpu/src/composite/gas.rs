use crate::pipeline_cache::DevicePipelines as _;
use super::{CompositeLayer, Compositor, Cut, LayerUniform, PipelineSet, Region, PIECE_CORNERS};
use crate::fx::cloud::{shader_source, Gas};
use crate::mesh::ModelPicture;
use crate::GpuContext;
use glam::Mat4;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type SetKey = (u32, wgpu::TextureFormat, Option<wgpu::CompareFunction>);

#[derive(Default)]
pub(super) struct Gases {
    modules: OnceLock<(wgpu::ShaderModule, wgpu::ShaderModule)>,
    sets: Mutex<HashMap<SetKey, Arc<PipelineSet>>>,
    #[allow(clippy::type_complexity)]
    joins: Mutex<HashMap<(u32, wgpu::TextureFormat), Arc<[wgpu::RenderPipeline; 13]>>>,
    base: Mutex<HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>>,
}

impl Compositor {
    fn gas_modules(&self, ctx: &GpuContext) -> &(wgpu::ShaderModule, wgpu::ShaderModule) {
        self.gases.modules.get_or_init(|| {
            let module = |label: &str, head: &str, tail: &str| {
                ctx.device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some(label),
                        source: wgpu::ShaderSource::Wgsl(shader_source(head, tail).into()),
                    })
            };
            (
                module(
                    "composite-gas",
                    include_str!("../composite.wgsl"),
                    include_str!("../composite_gas.wgsl"),
                ),
                module(
                    "composite-join-gas",
                    include_str!("../model_join.wgsl"),
                    include_str!("../model_join_gas.wgsl"),
                ),
            )
        })
    }

    fn gas_layout(
        &self,
        ctx: &GpuContext,
        first: &wgpu::BindGroupLayout,
        gas: &Gas,
    ) -> wgpu::PipelineLayout {
        ctx.device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("composite-gas"),
                bind_group_layouts: &[first, &gas.layout],
                push_constant_ranges: &[],
            })
    }

    pub(super) fn gas_set(
        &self,
        ctx: &GpuContext,
        samples: u32,
        cut: Option<wgpu::CompareFunction>,
        gas: &Gas,
    ) -> Arc<PipelineSet> {
        self.gas_set_in(ctx, samples, ctx.working(), cut, gas)
    }

    pub(super) fn gas_set_in(
        &self,
        ctx: &GpuContext,
        samples: u32,
        format: wgpu::TextureFormat,
        cut: Option<wgpu::CompareFunction>,
        gas: &Gas,
    ) -> Arc<PipelineSet> {
        let build = || {
            Arc::new(Self::build_set(
                &ctx.device,
                &self.gas_modules(ctx).0,
                &self.gas_layout(ctx, &self.layout, gas),
                samples,
                format,
                cut,
                "fs_layer_gas",
            ))
        };
        match self.gases.sets.lock() {
            Ok(mut sets) => Arc::clone(sets.entry((samples, format, cut)).or_insert_with(build)),
            Err(_) => build(),
        }
    }

    pub(super) fn gas_join_set(
        &self,
        ctx: &GpuContext,
        samples: u32,
        gas: &Gas,
    ) -> Arc<[wgpu::RenderPipeline; 13]> {
        let build = || {
            let layout = self.gas_layout(ctx, self.join_layout(ctx), gas);
            Self::join_pipelines(
                ctx,
                samples,
                ctx.working(),
                &self.gas_modules(ctx).1,
                &layout,
                "fs_join_gas",
            )
        };
        match self.gases.joins.lock() {
            Ok(mut sets) => Arc::clone(sets.entry((samples, ctx.working())).or_insert_with(build)),
            Err(_) => build(),
        }
    }

    fn gas_base_pipeline(&self, ctx: &GpuContext, gas: &Gas) -> wgpu::RenderPipeline {
        let build = || {
            let module = &self.gas_modules(ctx).0;
            ctx.device
                .cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("composite-gas-base"),
                    layout: Some(&self.gas_layout(ctx, &self.layout, gas)),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_layer"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some("fs_gas_base"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: ctx.working(),
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview: None,
                    cache: None,
                })
        };
        match self.gases.base.lock() {
            Ok(mut map) => map.entry(ctx.working()).or_insert_with(build).clone(),
            Err(_) => build(),
        }
    }

    fn gas_base(
        &self,
        ctx: &GpuContext,
        below: &wgpu::Texture,
        (width, height): (u32, u32),
        region: Option<Region>,
        gas: &Gas,
    ) -> wgpu::Texture {
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("comp-frame"),
            size: below.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let uniform = LayerUniform {
            matrix: self.full_frame_matrix(width, height, region),
            params: [1.0, 0.0, 0.0, 0.0],
            target: [below.width() as f32, below.height() as f32, -1.0, 1.0],
            cut: [0.0; 4],
            piece: [[0.0; 4]; PIECE_CORNERS / 2],
        };
        let buffer = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("composite-gas-base"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite-gas-base"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view(below)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<LayerUniform>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&view(&self.white)),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&view(&self.black)),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&view(&self.white)),
                },
            ],
        });
        let pipeline = self.gas_base_pipeline(ctx, gas);
        let mut encoder = ctx.encoder("composite-gas-base");
        {
            let target_view = view(&target);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite-gas-base"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[0]);
            pass.set_bind_group(1, &gas.group, &[]);
            pass.draw(0..6, 0..1);
        }
        target
    }

    #[allow(clippy::too_many_arguments)]
    pub fn composite_gassed(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompositeLayer<'_>],
        camera: Option<Mat4>,
        seed: Option<&wgpu::Texture>,
        render_scale: f32,
        samples: u32,
        region: Option<Region>,
        cuts: &[Option<Cut>],
        models: &[ModelPicture],
        display: bool,
        (gas, first): (&Gas, usize),
    ) -> wgpu::Texture {
        let first = first.min(layers.len());
        let split = first.min(cuts.len());
        let below = self.composite_drawn(
            ctx,
            (width, height),
            background,
            &layers[..first],
            camera,
            seed,
            render_scale,
            samples,
            region,
            &cuts[..split],
            models,
            display,
            None,
        );
        let based = self.gas_base(ctx, &below, (width, height), region, gas);
        self.composite_drawn(
            ctx,
            (width, height),
            background,
            &layers[first..],
            camera,
            Some(&based),
            render_scale,
            samples,
            region,
            &cuts[split..],
            models,
            display,
            Some(gas),
        )
    }
}
