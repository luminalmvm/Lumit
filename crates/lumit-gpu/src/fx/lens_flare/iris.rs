use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use super::tables::{float_atlas, FlareBand, GpuGlass, PackedReflectance, STAR_LEVELS};
use crate::fx::lens_blur::{bind_layout, Slot};
use crate::GpuContext;

const SIDE: u32 = 256;
const FIELDS: u32 = 8;
const TEXELS: u64 = (SIDE * SIDE) as u64;
const TEXEL_BYTES: u64 = 16;
const LAYOUT: [(u32, Slot); 8] = [
    (0, Slot::Spans),
    (1, Slot::Spans),
    (2, Slot::Spans),
    (3, Slot::StorageRw),
    (4, Slot::StorageRw),
    (5, Slot::StorageRw),
    (6, Slot::StorageRw),
    (7, Slot::Store(wgpu::TextureFormat::Rgba32Float)),
];

#[derive(Debug, Clone)]
pub struct FlareIrisData {
    pub mask: Vec<f32>,
    pub waves: Vec<f32>,
    pub pupil: Vec<f32>,
    pub pupil_side: u32,
}

pub(super) struct GpuBaked {
    glass: Arc<GpuGlass>,
    pub(super) starburst: wgpu::Texture,
    pub(super) pupil_side: u32,
    pupil: Vec<f32>,
    packed: PackedReflectance,
}

impl Deref for GpuBaked {
    type Target = GpuGlass;

    fn deref(&self) -> &GpuGlass {
        &self.glass
    }
}

impl GpuBaked {
    pub(super) fn reflectance_for(&self, ctx: &GpuContext, bands: &[FlareBand]) -> wgpu::Buffer {
        let packed = if self.pupil.is_empty() {
            &self.glass.packed
        } else {
            &self.packed
        };
        self.glass.pack(ctx, bands, &self.pupil, packed)
    }
}

pub(super) fn iris_key(glass: u64, bake: u64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (glass, bake).hash(&mut hasher);
    hasher.finish()
}

struct Workings {
    waves: wgpu::Buffer,
    pattern: wgpu::Buffer,
    light: wgpu::Buffer,
    peaks: wgpu::Buffer,
}

pub(super) struct IrisFx {
    layout: wgpu::BindGroupLayout,
    stages: [(wgpu::ComputePipeline, [u32; 3]); 5],
    halve: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    workings: Mutex<Option<Workings>>,
}

impl IrisFx {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-flare-iris"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_lens_flare_iris.wgsl").into()),
        });
        let layout = bind_layout(
            device,
            "fx-lens-flare-iris",
            &LAYOUT,
            wgpu::ShaderStages::COMPUTE,
        );
        let halve_layout = bind_layout(
            device,
            "fx-lens-flare-iris-halve",
            &[
                (8, Slot::Tex),
                (9, Slot::Store(wgpu::TextureFormat::Rgba32Float)),
            ],
            wgpu::ShaderStages::COMPUTE,
        );
        let compile = |layout: &wgpu::BindGroupLayout, entry: &str| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-lens-flare-iris-pl"),
                bind_group_layouts: &[layout],
                push_constant_ranges: &[],
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let tiles = SIDE / 8;
        let stages = [
            ("iris_rows", [SIDE, FIELDS / 2, 1]),
            ("iris_columns", [SIDE, FIELDS / 2, 1]),
            ("iris_soften", [tiles, tiles, FIELDS / 4]),
            ("iris_spread", [tiles, tiles, FIELDS / 4]),
            ("iris_finish", [tiles, tiles, FIELDS]),
        ]
        .map(|(entry, groups)| (compile(&layout, entry), groups));
        let halve = compile(&halve_layout, "iris_halve");
        Self {
            layout,
            stages,
            halve: (halve_layout, halve),
            workings: Mutex::new(None),
        }
    }

    pub(super) fn look_through(
        &self,
        ctx: &GpuContext,
        glass: Arc<GpuGlass>,
        iris: FlareIrisData,
    ) -> GpuBaked {
        use wgpu::util::DeviceExt;
        let table = |label: &str, values: &[f32]| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytemuck::cast_slice(values),
                    usage: wgpu::BufferUsages::STORAGE,
                })
        };
        let mask = table("fx-lens-flare-iris-mask", &iris.mask);
        let waves = table("fx-lens-flare-iris-waves", &iris.waves);
        let starburst = float_atlas(ctx, SIDE, SIDE * FIELDS);
        let held = self.workings.lock().ok().and_then(|mut slot| slot.take());
        let workings = held.unwrap_or_else(|| Workings::new(ctx));
        let views: Vec<_> = (0..STAR_LEVELS)
            .map(|level| {
                starburst.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let group = {
            let buffers = [
                &glass.vignette,
                &mask,
                &waves,
                &workings.waves,
                &workings.pattern,
                &workings.light,
                &workings.peaks,
            ];
            let mut entries: Vec<_> = (0u32..)
                .zip(buffers)
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&views[0]),
            });
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-lens-flare-iris"),
                layout: &self.layout,
                entries: &entries,
            })
        };
        {
            let mut encoder = ctx.encoder("fx-lens-flare-iris");
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-lens-flare-iris"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &group, &[]);
            for (pipeline, [x, y, z]) in &self.stages {
                cpass.set_pipeline(pipeline);
                cpass.dispatch_workgroups(*x, *y, *z);
            }
            cpass.set_pipeline(&self.halve.1);
            for (level, pair) in (1u32..).zip(views.windows(2)) {
                let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-lens-flare-iris-halve"),
                    layout: &self.halve.0,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: wgpu::BindingResource::TextureView(&pair[0]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: wgpu::BindingResource::TextureView(&pair[1]),
                        },
                    ],
                });
                let side = SIDE >> level;
                cpass.set_bind_group(0, &group, &[]);
                cpass.dispatch_workgroups(side.div_ceil(8), (side * FIELDS).div_ceil(8), 1);
            }
        }
        if let Ok(mut slot) = self.workings.lock() {
            if slot.is_none() {
                *slot = Some(workings);
            }
        }
        GpuBaked {
            glass,
            starburst,
            pupil_side: iris.pupil_side,
            pupil: iris.pupil,
            packed: Mutex::new(None),
        }
    }
}

impl Workings {
    fn new(ctx: &GpuContext) -> Self {
        let buffer = |label: &str, size: u64| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let fields = u64::from(FIELDS);
        Self {
            waves: buffer("fx-lens-flare-iris-rows", TEXELS * TEXEL_BYTES * fields / 2),
            pattern: buffer(
                "fx-lens-flare-iris-pattern",
                TEXELS * TEXEL_BYTES * fields / 4,
            ),
            light: buffer("fx-lens-flare-iris-light", TEXELS * TEXEL_BYTES * fields),
            peaks: buffer("fx-lens-flare-iris-peaks", 4 * fields),
        }
    }
}
