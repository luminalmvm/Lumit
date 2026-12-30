use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::Mutex;

use super::lens_blur::{bind_layout, LensBlurFx, Slot};
use super::lens_blur_rays::SCENE_LAYERS_MAX;
use crate::compiling::Compiling;

impl LensBlurFx {
    pub(super) fn new(device: &wgpu::Device, working: wgpu::TextureFormat) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-blur"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(working, include_str!("../fx_lens_blur.wgsl")).into(),
            ),
        });
        let layout = |label: &str, slots: &[(u32, Slot)], vis: wgpu::ShaderStages| {
            bind_layout(device, label, slots, vis)
        };
        let compute = |label: &'static str, entry: &'static str, slots: &[(u32, Slot)]| {
            let bgl = layout(label, slots, wgpu::ShaderStages::COMPUTE);
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[&bgl],
                push_constant_ranges: &[],
            });
            let (device, module) = (device.clone(), module.clone());
            let pipe = Compiling::start(move || {
                device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pl),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            });
            (bgl, pipe)
        };
        use wgpu::TextureFormat as F;
        let prep = compute(
            "fx-lens-blur-prep",
            "lb_prep",
            &[
                (0, Slot::Tex),
                (1, Slot::Tex),
                (2, Slot::Store(F::Rgba16Float)),
                (3, Slot::Uniform),
                (11, Slot::Spans),
            ],
        );
        let tiles = compute(
            "fx-lens-blur-tiles",
            "lb_tiles",
            &[
                (4, Slot::Tex),
                (5, Slot::Store(F::R32Float)),
                (3, Slot::Uniform),
            ],
        );
        let dilate = compute(
            "fx-lens-blur-dilate",
            "lb_dilate",
            &[
                (6, Slot::Tex),
                (5, Slot::Store(F::R32Float)),
                (3, Slot::Uniform),
            ],
        );
        let gather = compute(
            "fx-lens-blur-gather",
            "lb_gather",
            &[
                (0, Slot::Tex),
                (1, Slot::Tex),
                (4, Slot::Tex),
                (6, Slot::Tex),
                (7, Slot::Filtered),
                (8, Slot::Store(F::Rgba16Float)),
                (3, Slot::Uniform),
                (12, Slot::Uniform),
                (44, Slot::Tex),
                (45, Slot::Smooth),
                (47, Slot::Bits),
                (49, Slot::Bits),
            ],
        );
        let pack = compute(
            "fx-lens-blur-pack",
            "lb_pack",
            &[
                (0, Slot::Tex),
                (4, Slot::Tex),
                (46, Slot::Store(F::Rgba32Uint)),
                (48, Slot::Store(F::Rgba32Uint)),
                (3, Slot::Uniform),
            ],
        );
        let gather_half = {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-lens-blur-gather-half"),
                bind_group_layouts: &[&gather.0],
                push_constant_ranges: &[],
            });
            let (device, module) = (device.clone(), module.clone());
            Compiling::start(move || {
                device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("fx-lens-blur-gather-half"),
                    layout: Some(&pl),
                    module: &module,
                    entry_point: Some("lb_gather"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &std::collections::HashMap::from([("HALVED".to_owned(), 1.0)]),
                        ..Default::default()
                    },
                    cache: None,
                })
            })
        };
        let smooth = compute(
            "fx-lens-blur-smooth",
            "lb_smooth",
            &[
                (4, Slot::Tex),
                (9, Slot::Tex),
                (8, Slot::Store(F::Rgba16Float)),
                (3, Slot::Uniform),
            ],
        );
        let finish = compute(
            "fx-lens-blur-finish",
            "lb_finish",
            &[
                (0, Slot::Tex),
                (4, Slot::Tex),
                (9, Slot::Tex),
                (10, Slot::Store(working)),
                (3, Slot::Uniform),
            ],
        );
        let half_down = compute(
            "fx-lens-blur-half-down",
            "lb_half_down",
            &[
                (0, Slot::Tex),
                (4, Slot::Tex),
                (8, Slot::Store(F::Rgba16Float)),
                (2, Slot::Store(F::Rgba16Float)),
                (3, Slot::Uniform),
            ],
        );
        let half_up = compute(
            "fx-lens-blur-half-up",
            "lb_half_up",
            &[
                (0, Slot::Tex),
                (4, Slot::Tex),
                (9, Slot::Tex),
                (40, Slot::Tex),
                (41, Slot::Tex),
                (8, Slot::Store(F::Rgba16Float)),
                (3, Slot::Uniform),
            ],
        );
        let half_mip = compute(
            "fx-lens-blur-half-mip",
            "lb_half_mip",
            &[
                (9, Slot::Tex),
                (4, Slot::Tex),
                (8, Slot::Store(F::Rgba16Float)),
                (2, Slot::Store(F::Rgba16Float)),
            ],
        );
        let sprite_mask = compute(
            "fx-lens-blur-sprite-mask",
            "lb_sprite_mask",
            &[
                (0, Slot::Tex),
                (4, Slot::Tex),
                (43, Slot::Store(F::R32Float)),
                (3, Slot::Uniform),
            ],
        );
        let sprite_rows = compute(
            "fx-lens-blur-sprite-rows",
            "lb_sprite_rows",
            &[(42, Slot::Tex), (51, Slot::StorageRw)],
        );
        let sprite_count = compute(
            "fx-lens-blur-sprite-count",
            "lb_sprite_count",
            &[
                (3, Slot::Uniform),
                (12, Slot::Uniform),
                (42, Slot::Tex),
                (51, Slot::StorageRw),
                (52, Slot::StorageRw),
            ],
        );
        let ray_min1 = compute(
            "fx-lens-blur-ray-min1",
            "lb_ray_min1",
            &[
                (4, Slot::Tex),
                (16, Slot::Store(F::R32Float)),
                (15, Slot::StorageRw),
                (3, Slot::Uniform),
            ],
        );
        let ray_min2 = compute(
            "fx-lens-blur-ray-min2",
            "lb_ray_min2",
            &[
                (17, Slot::Tex),
                (18, Slot::Store(F::R32Float)),
                (3, Slot::Uniform),
            ],
        );
        let ray_setup = compute(
            "fx-lens-blur-ray-setup",
            "lb_ray_setup",
            &[
                (1, Slot::Tex),
                (3, Slot::Uniform),
                (13, Slot::Spans),
                (14, Slot::StorageRw),
                (20, Slot::Tex),
            ],
        );
        let ray_invert = compute(
            "fx-lens-blur-ray-invert",
            "lb_ray_invert",
            &[(13, Slot::Spans), (14, Slot::StorageRw)],
        );
        let ray_back = compute(
            "fx-lens-blur-ray-back",
            "lb_ray_back",
            &[
                (0, Slot::Tex),
                (3, Slot::Uniform),
                (4, Slot::Tex),
                (6, Slot::Tex),
                (22, Slot::Store(F::Rgba16Float)),
                (24, Slot::Store(F::R32Float)),
            ],
        );
        let ray_trace = compute(
            "fx-lens-blur-ray-trace",
            "lb_ray_trace",
            &[
                (0, Slot::Tex),
                (3, Slot::Uniform),
                (4, Slot::Tex),
                (12, Slot::Uniform),
                (13, Slot::Spans),
                (14, Slot::StorageRw),
                (15, Slot::StorageRw),
                (17, Slot::Tex),
                (19, Slot::Tex),
                (20, Slot::Tex),
                (21, Slot::StorageRw),
                (23, Slot::Tex),
                (25, Slot::Tex),
            ],
        );
        let mut scene_slots = vec![
            (3, Slot::Uniform),
            (12, Slot::Uniform),
            (13, Slot::Spans),
            (14, Slot::StorageRw),
            (20, Slot::Tex),
            (21, Slot::StorageRw),
            (26, Slot::Spans),
            (39, Slot::Tex),
        ];
        scene_slots.extend((0..SCENE_LAYERS_MAX as u32).map(|i| (27 + i, Slot::Tex)));
        let ray_scene = compute("fx-lens-blur-ray-scene", "lb_ray_scene", &scene_slots);
        let ray_resolve = compute(
            "fx-lens-blur-ray-resolve",
            "lb_ray_resolve",
            &[
                (0, Slot::Tex),
                (3, Slot::Uniform),
                (8, Slot::Store(F::Rgba16Float)),
                (12, Slot::Uniform),
                (21, Slot::StorageRw),
            ],
        );
        let sprite_bgl = layout(
            "fx-lens-blur-sprite",
            &[
                (0, Slot::Tex),
                (4, Slot::Tex),
                (7, Slot::Filtered),
                (3, Slot::Uniform),
                (12, Slot::Uniform),
                (42, Slot::Tex),
                (44, Slot::Tex),
                (45, Slot::Smooth),
                (50, Slot::Spans),
            ],
            wgpu::ShaderStages::VERTEX_FRAGMENT,
        );
        let sprite_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-lens-blur-sprite"),
            bind_group_layouts: &[&sprite_bgl],
            push_constant_ranges: &[],
        });
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let sprite = {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fx-lens-blur-sprite"),
                layout: Some(&sprite_pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("lb_sprite_vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("lb_sprite_fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: F::Rgba16Float,
                        blend: Some(wgpu::BlendState {
                            color: add,
                            alpha: add,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                // Never multisampled: draw order alone fixes the sum, so a frame
                // adds up the same every time.
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let depth = super::lens_blur_depth::DepthFx::new(device);
        let done = |(bgl, pipe): (wgpu::BindGroupLayout, Compiling<wgpu::ComputePipeline>)| {
            (bgl, pipe.wait())
        };
        Self {
            prep: done(prep),
            tiles: done(tiles),
            dilate: done(dilate),
            gather: done(gather),
            pack: done(pack),
            gather_half: gather_half.wait(),
            smooth: done(smooth),
            sprite: (sprite_bgl, sprite),
            smoothly: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-lens-blur-kernel"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            sprite_mask: done(sprite_mask),
            sprite_rows: done(sprite_rows),
            sprite_count: done(sprite_count),
            finish: done(finish),
            half_down: done(half_down),
            half_up: done(half_up),
            half_mip: done(half_mip),
            ray_min1: done(ray_min1),
            ray_min2: done(ray_min2),
            ray_setup: done(ray_setup),
            ray_invert: done(ray_invert),
            ray_back: done(ray_back),
            ray_trace: done(ray_trace),
            ray_scene: done(ray_scene),
            ray_resolve: done(ray_resolve),
            depth,
            cache: Mutex::new(Vec::new()),
            ray_cache: Mutex::new(Vec::new()),
        }
    }
}
