use crate::pace::{sent, tiles, Pace};
use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use super::gas_soft::{Front, Soft};
use super::{CompositeLayer, Compositor, Cut, LayerUniform, PipelineSet, Region, PIECE_CORNERS};
use crate::fx::cloud::{shader_source, Gas};
use crate::mesh::ModelPicture;
use crate::{GpuContext};
use glam::Mat4;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const MOST_IN_ONE: u64 = 1 << 21;

type SetKey = (
    u32,
    wgpu::TextureFormat,
    Option<wgpu::CompareFunction>,
    bool,
);
type Modules = OnceLock<(wgpu::ShaderModule, wgpu::ShaderModule)>;

pub(super) struct Paced<'a> {
    pub(super) targets: &'a [(&'a wgpu::TextureView, wgpu::Color)],
    pub(super) within: [u32; 4],
    pub(super) marches: u64,
}

pub(super) struct Gases {
    pace: Pace,
    modules: [Modules; 2],
    soft: OnceLock<Soft>,
    sets: Mutex<HashMap<SetKey, Arc<PipelineSet>>>,
    #[allow(clippy::type_complexity)]
    joins: Mutex<HashMap<(u32, wgpu::TextureFormat, bool), Arc<[wgpu::RenderPipeline; 13]>>>,
    base: Mutex<HashMap<(wgpu::TextureFormat, bool), wgpu::RenderPipeline>>,
}

impl Default for Gases {
    fn default() -> Self {
        Self {
            pace: Pace::patchy(1 << 12),
            modules: Default::default(),
            soft: OnceLock::default(),
            sets: Mutex::default(),
            joins: Mutex::default(),
            base: Mutex::default(),
        }
    }
}

impl Paced<'_> {
    fn pass<'e>(&self, encoder: &'e mut wgpu::CommandEncoder, first: bool) -> wgpu::RenderPass<'e> {
        let into: Vec<_> = self
            .targets
            .iter()
            .map(|(view, clear)| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if first {
                            wgpu::LoadOp::Clear(*clear)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })
            })
            .collect();
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("composite-gas-base"),
            color_attachments: &into,
            ..Default::default()
        })
    }
}

impl Compositor {
    pub(super) fn gas_tiles(
        &self,
        ctx: &GpuContext,
        size: (u32, u32),
        gas: Option<&Gas>,
        marches: usize,
    ) -> Vec<[u32; 4]> {
        if gas.is_none_or(|g| g.ahead()) || marches == 0 {
            return vec![[0, 0, size.0, size.1]];
        }
        tiles(
            size,
            self.gases.pace.each(ctx.unified_memory, marches as u64),
        )
    }

    pub(super) fn gas_soft(&self, ctx: &GpuContext, gas: &Gas) -> &Soft {
        self.gases.soft.get_or_init(|| Soft::new(ctx, gas))
    }

    fn gas_modules(
        &self,
        ctx: &GpuContext,
        gas: &Gas,
    ) -> &(wgpu::ShaderModule, wgpu::ShaderModule) {
        let soft = gas.ahead();
        self.gases.modules[usize::from(soft)].get_or_init(|| {
            let module = |label: &str, head: &str, hard: &str, blurred: &str| {
                let source = if soft {
                    format!("{head}\n{blurred}")
                } else {
                    shader_source(head, hard)
                };
                ctx.device.own_shader(wgpu::ShaderModuleDescriptor {
                    label: Some(label),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                })
            };
            (
                module(
                    "composite-gas",
                    include_str!("../composite.wgsl"),
                    include_str!("../composite_gas.wgsl"),
                    include_str!("../composite_gas_soft.wgsl"),
                ),
                module(
                    "composite-join-gas",
                    include_str!("../model_join.wgsl"),
                    include_str!("../model_join_gas.wgsl"),
                    include_str!("../model_join_gas_soft.wgsl"),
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
        let second = if gas.ahead() {
            &self.gas_soft(ctx, gas).layout
        } else {
            &gas.layout
        };
        ctx.device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("composite-gas"),
                bind_group_layouts: &[first, second],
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
                &self.gas_modules(ctx, gas).0,
                &self.gas_layout(ctx, &self.layout, gas),
                samples,
                format,
                cut,
                "fs_layer_gas",
            ))
        };
        match self.gases.sets.lock() {
            Ok(mut sets) => Arc::clone(
                sets.entry((samples, format, cut, gas.ahead()))
                    .or_insert_with(build),
            ),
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
                &self.gas_modules(ctx, gas).1,
                &layout,
                "fs_join_gas",
            )
        };
        match self.gases.joins.lock() {
            Ok(mut sets) => Arc::clone(
                sets.entry((samples, ctx.working(), gas.ahead()))
                    .or_insert_with(build),
            ),
            Err(_) => build(),
        }
    }

    fn gas_base_pipeline(&self, ctx: &GpuContext, gas: &Gas) -> wgpu::RenderPipeline {
        let build = || {
            let module = &self.gas_modules(ctx, gas).0;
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
            Ok(mut map) => map
                .entry((ctx.working(), gas.ahead()))
                .or_insert_with(build)
                .clone(),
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
        let target_view = view(&target);
        let (w, h) = (below.width(), below.height());
        let soft = gas
            .ahead()
            .then(|| self.gas_front(ctx, gas, &gas.group, (w, h), Front::Base));
        let paced = Paced {
            targets: &[(&target_view, wgpu::Color::TRANSPARENT)],
            within: [0, 0, w, h],
            marches: 1,
        };
        let draw = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[0]);
            pass.set_bind_group(1, soft.as_ref().unwrap_or(&gas.group), &[]);
            pass.draw(0..6, 0..1);
        };
        if soft.is_some() {
            let mut encoder = ctx.encoder("composite-gas-base");
            draw(&mut paced.pass(&mut encoder, true));
        } else {
            self.gas_paced(ctx, &paced, draw);
        }
        target
    }

    pub(super) fn gas_paced(
        &self,
        ctx: &GpuContext,
        paced: &Paced<'_>,
        draw: impl Fn(&mut wgpu::RenderPass<'_>),
    ) {
        let ([left, top, w, h], marches) = (paced.within, paced.marches.max(1));
        let mut run = self.gases.pace.run();
        let mut fresh = true;
        if w == 0 || h == 0 {
            let mut encoder = ctx.encoder("composite-gas-base");
            drop(paced.pass(&mut encoder, true));
            return;
        }
        let (mut x, mut y, mut tall) = (0, 0, 0);
        while y < h {
            let room = run.next().min(MOST_IN_ONE) / marches;
            if x == 0 {
                let rest = u64::from(w) * u64::from(h - y);
                let side = ((room as f64).sqrt() as u32).max(16);
                tall = if room >= rest { h - y } else { side.min(h - y) };
            }
            let wide = (room / u64::from(tall)).max(16).min(u64::from(w - x)) as u32;
            let first = std::mem::take(&mut fresh);
            run.timed(ctx, u64::from(wide) * u64::from(tall) * marches, || {
                let jobs = sent((wide, tall), ctx.unified_memory, marches);
                for (k, [ax, ay, w, h]) in jobs.into_iter().enumerate() {
                    let mut encoder = ctx.encoder("composite-gas-base");
                    let mut pass = paced.pass(&mut encoder, first && k == 0);
                    pass.set_scissor_rect(left + x + ax, top + y + ay, w, h);
                    draw(&mut pass);
                    drop(pass);
                    drop(encoder);
                    ctx.flush();
                }
            });
            x += wide;
            if x >= w {
                (x, y) = (0, y + tall);
            }
        }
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
