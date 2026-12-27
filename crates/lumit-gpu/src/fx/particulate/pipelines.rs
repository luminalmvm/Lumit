use super::*;
use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;

pub(in crate::fx) struct ParticulatePipelines {
    pub layout: wgpu::BindGroupLayout,
    pub draw_layout: wgpu::BindGroupLayout,
    pub empty_layout: wgpu::BindGroupLayout,
    pub alive: wgpu::ComputePipeline,
    pub scan: wgpu::ComputePipeline,
    pub blocks: wgpu::ComputePipeline,
    pub scatter: wgpu::ComputePipeline,
    pub draw: wgpu::RenderPipeline,
    pub blend: ParticulateBlendPipelines,
}

impl ParticulatePipelines {
    pub(in crate::fx) fn deferred(ctx: &GpuContext) -> crate::fx::OnFirstUse<Self> {
        let device = ctx.device.clone();
        let working = ctx.working();
        std::sync::LazyLock::new(Box::new(move || {
            let source = concat!(
                include_str!("../../fx_noise_core.wgsl"),
                include_str!("../../fx_blend_core.wgsl"),
                include_str!("../../fx_particulate.wgsl")
            );
            let module = device.own_shader(wgpu::ShaderModuleDescriptor {
                label: Some("fx-particulate"),
                source: wgpu::ShaderSource::Wgsl(crate::fx::at_depth(working, source).into()),
            });
            Self::new(&device, working, &module)
        }))
    }

    fn new(
        device: &wgpu::Device,
        working: wgpu::TextureFormat,
        module: &wgpu::ShaderModule,
    ) -> Self {
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-particulate-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1, true),
                storage(2, true),
                storage(3, true),
                storage(4, false),
                storage(5, false),
                storage(6, false),
                storage(7, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-particulate-draw-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT
                        .union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX.union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT.union(wgpu::ShaderStages::COMPUTE),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let empty_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-particulate-empty-layout"),
            entries: &[],
        });
        let compute_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-particulate-pl"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let draw_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-particulate-draw-pl"),
            bind_group_layouts: &[&empty_layout, &draw_layout],
            push_constant_ranges: &[],
        });

        let compute = |entry: &'static str, label: &'static str| {
            let (device, layout, module) = (device.clone(), compute_pl.clone(), module.clone());
            crate::compiling::Compiling::start(move || {
                device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            })
        };
        let alive = compute("pt_alive", "fx-particulate-alive");
        let scan = compute("pt_scan", "fx-particulate-scan");
        let blocks = compute("pt_blocks", "fx-particulate-blocks");
        let scatter = compute("pt_scatter", "fx-particulate-scatter");
        let draw = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fx-particulate-draw"),
            layout: Some(&draw_pl),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("pt_vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("pt_fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: working,

                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,

            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let blend =
            ParticulateBlendPipelines::new(device, working, module, &empty_layout, &draw_layout);
        Self {
            layout,
            draw_layout,
            empty_layout,
            alive: alive.wait(),
            scan: scan.wait(),
            blocks: blocks.wait(),
            scatter: scatter.wait(),
            draw,
            blend,
        }
    }
}

pub(in crate::fx) struct ParticulateBlendPipelines {
    pub tiles_layout: wgpu::BindGroupLayout,
    pub finish_layout: wgpu::BindGroupLayout,
    pub draw_add: wgpu::RenderPipeline,
    pub tiles: crate::fx::OnFirstUse<TilePipelines>,
    pub finish: wgpu::RenderPipeline,
}

pub(in crate::fx) struct TilePipelines {
    pub prep: wgpu::ComputePipeline,
    pub scan_block: wgpu::ComputePipeline,
    pub scan_sums: wgpu::ComputePipeline,
    pub scan_add: wgpu::ComputePipeline,
    pub emit: wgpu::ComputePipeline,
    pub hist_lo: wgpu::ComputePipeline,
    pub hist_hi: wgpu::ComputePipeline,
    pub place_lo: wgpu::ComputePipeline,
    pub place_hi: wgpu::ComputePipeline,
    pub ranges_clear: wgpu::ComputePipeline,
    pub ranges: wgpu::ComputePipeline,
    pub tile: wgpu::ComputePipeline,
}

impl ParticulateBlendPipelines {
    fn new(
        device: &wgpu::Device,
        working: wgpu::TextureFormat,
        module: &wgpu::ShaderModule,
        empty_layout: &wgpu::BindGroupLayout,
        draw_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let buffer = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let tiles_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-particulate-tiles-layout"),
            entries: &[
                buffer(0, true),
                buffer(1, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                buffer(3, false),
                buffer(4, false),
                buffer(5, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let finish_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-particulate-finish-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let tiles_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-particulate-tiles-pl"),
            bind_group_layouts: &[empty_layout, draw_layout, &tiles_layout],
            push_constant_ranges: &[],
        });
        let render = |label: &'static str,
                      layout: &wgpu::PipelineLayout,
                      vs: &'static str,
                      fs: &'static str,
                      blend: wgpu::BlendState| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: working,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,

                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let draw_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-particulate-add-pl"),
            bind_group_layouts: &[empty_layout, draw_layout],
            push_constant_ranges: &[],
        });

        let draw_add = render(
            "fx-particulate-add",
            &draw_pl,
            "pt_vs",
            "pt_fs",
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
            },
        );
        let finish_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-particulate-finish-pl"),
            bind_group_layouts: &[empty_layout, empty_layout, &finish_layout],
            push_constant_ranges: &[],
        });
        let finish = render(
            "fx-particulate-finish",
            &finish_pl,
            "pt_full_vs",
            "pt_finish",
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        );
        Self {
            tiles_layout,
            finish_layout,
            draw_add,
            tiles: TilePipelines::deferred(device, tiles_pl, module),
            finish,
        }
    }
}

impl TilePipelines {
    fn deferred(
        device: &wgpu::Device,
        layout: wgpu::PipelineLayout,
        module: &wgpu::ShaderModule,
    ) -> crate::fx::OnFirstUse<Self> {
        let device = device.clone();
        let module = module.clone();
        std::sync::LazyLock::new(Box::new(move || {
            let compute = |entry: &'static str| {
                let (device, layout, module) = (device.clone(), layout.clone(), module.clone());
                crate::compiling::Compiling::start(move || {
                    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(entry),
                        layout: Some(&layout),
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        cache: None,
                    })
                })
            };
            let started = [
                "pt_prep",
                "pt_scan_block",
                "pt_scan_sums",
                "pt_scan_add",
                "pt_emit",
                "pt_hist_lo",
                "pt_hist_hi",
                "pt_place_lo",
                "pt_place_hi",
                "pt_ranges_clear",
                "pt_ranges",
                "pt_tile",
            ]
            .map(compute);
            let [prep, scan_block, scan_sums, scan_add, emit, hist_lo, hist_hi, place_lo, place_hi, ranges_clear, ranges, tile] =
                started.map(|c| c.wait());
            Self {
                prep,
                scan_block,
                scan_sums,
                scan_add,
                emit,
                hist_lo,
                hist_hi,
                place_lo,
                place_hi,
                ranges_clear,
                ranges,
                tile,
            }
        }))
    }
}
