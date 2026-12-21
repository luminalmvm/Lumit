use super::engine::{deferred, Pipeline};

pub(super) struct ParticulatePipelines {
    pub layout: wgpu::BindGroupLayout,
    pub draw_layout: wgpu::BindGroupLayout,
    pub empty_layout: wgpu::BindGroupLayout,
    pub alive: Pipeline,
    pub scan: Pipeline,
    pub blocks: Pipeline,
    pub scatter: Pipeline,
    pub draw: wgpu::RenderPipeline,
    pub blend: ParticulateBlendPipelines,
}

impl ParticulatePipelines {
    pub(super) fn new(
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
        // The draw's own group. The stream is bound **read-only** here: a
        // vertex stage may not write, and it has nothing to write anyway.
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
                // The picture the points were thrown at, read in the
                // **vertex** stage by Scatter's rejection. Every
                // other caller binds its own input here and never looks.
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
        // The draw's bindings live at `@group(1)` because the compute half
        // already owns `@group(0)` in the same module, and one module is what
        // keeps the kernel and its twin in one file.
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
        // These four use the same module and layout. Each is compiled
        // when the corresponding pass first runs.
        let compute = |entry: &'static str, label: &'static str| {
            let (device, layout, module) = (device.clone(), compute_pl.clone(), module.clone());
            deferred(move || {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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
        let draw = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                    // Premultiplied `over`, the same blend the compositor's
                    // Normal uses: the particle's own colour, and what was
                    // there kept by however much it did not cover.
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            // **Never multisampled.** An fp16 blend into a multisample
            // target is where the physical flare's nondeterminism came
            // from, and a particle field is that same shape at scale.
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
            alive,
            scan,
            blocks,
            scatter,
            draw,
            blend,
        }
    }
}

pub(super) struct ParticulateBlendPipelines {
    pub tiles_layout: wgpu::BindGroupLayout,
    pub finish_layout: wgpu::BindGroupLayout,
    pub draw_add: wgpu::RenderPipeline,
    pub tiles: TilePipelines,
    pub finish: wgpu::RenderPipeline,
}

pub(super) struct TilePipelines {
    pub prep: Pipeline,
    pub scan_block: Pipeline,
    pub scan_sums: Pipeline,
    pub scan_add: Pipeline,
    pub emit: Pipeline,
    pub hist_lo: Pipeline,
    pub hist_hi: Pipeline,
    pub place_lo: Pipeline,
    pub place_hi: Pipeline,
    pub ranges_clear: Pipeline,
    pub ranges: Pipeline,
    pub tile: Pipeline,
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
        let compute = |entry: &'static str| {
            let (device, layout, module) = (device.clone(), tiles_pl.clone(), module.clone());
            deferred(move || {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            })
        };
        let render = |label: &'static str,
                      layout: &wgpu::PipelineLayout,
                      vs: &'static str,
                      fs: &'static str,
                      blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                // Never multisampled, for the draw's own reason.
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
        // Add: the colours sum, and the coverage is the union, as the W3C
        // formula gives for it, so no particle reads what is already there.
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
            tiles: TilePipelines {
                prep: compute("pt_prep"),
                scan_block: compute("pt_scan_block"),
                scan_sums: compute("pt_scan_sums"),
                scan_add: compute("pt_scan_add"),
                emit: compute("pt_emit"),
                hist_lo: compute("pt_hist_lo"),
                hist_hi: compute("pt_hist_hi"),
                place_lo: compute("pt_place_lo"),
                place_hi: compute("pt_place_hi"),
                ranges_clear: compute("pt_ranges_clear"),
                ranges: compute("pt_ranges"),
                tile: compute("pt_tile"),
            },
            finish,
        }
    }
}
