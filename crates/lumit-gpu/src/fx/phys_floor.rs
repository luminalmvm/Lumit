use crate::own_shader::OwnShaders as _;
use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use super::phys_draw::StatePick;
use super::phys_pipes::PhysCollider;
use crate::{GpuContext};

pub const SIDE: u32 = 1024;
const WORDS: u64 = 14;
const LEVELS: u32 = 8;
const LANES: u32 = 64;
const COARSE: u64 = 600_000;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Surface {
    pub u: [f32; 4],
    pub v: [f32; 4],
    pub kind: u32,
    pub seed: u32,
    pub invert: u32,
    pub mode: u32,
    pub puddles: f32,
    pub black: f32,
    pub white: f32,
    pub floor: f32,
    pub mean: f32,
    pub pad: [f32; 3],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FloorPlane {
    pub origin: [f32; 3],
    pub cell: f32,
    pub u: [f32; 3],
    pub soft: f32,
    pub v: [f32; 3],
    pub gain: f32,
    pub n: [f32; 3],
    pub scale: f32,
    pub count: u32,
    pub level: u32,
    pub own: i32,
    pub shadows: u32,
}

pub struct FloorState<'a> {
    pub look: &'a [u8],
    pub heat: &'a wgpu::Texture,
    pub state: &'a wgpu::Buffer,
    pub slots: u32,
    pub pick: StatePick,
    pub lit: &'a wgpu::Buffer,
}

pub struct FloorTarget<'a> {
    pub light: &'a wgpu::Buffer,
    pub view: &'a wgpu::Buffer,
    pub w: u32,
    pub h: u32,
    pub occluder: Option<&'a wgpu::Texture>,
}

pub struct FloorGlow {
    layout: wgpu::BindGroupLayout,
    reading: wgpu::BindGroupLayout,
    ground: wgpu::BindGroupLayout,
    state: wgpu::ComputePipeline,
    jobs: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    coarse: wgpu::ComputePipeline,
    shade: wgpu::ComputePipeline,
    average: wgpu::ComputePipeline,
    fixed: wgpu::Buffer,
    mean: wgpu::Buffer,
    levels: wgpu::Buffer,
    blank: wgpu::Texture,
    _held: Reservation,
}

fn cells_above_zero() -> u64 {
    (1..LEVELS).map(|l| u64::from(SIDE >> l).pow(2)).sum()
}

fn fixed_bytes() -> u64 {
    u64::from(SIDE) * u64::from(SIDE) * WORDS * 4
}

fn level_bytes() -> u64 {
    cells_above_zero() * 32 + COARSE * 16
}

pub(super) fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

pub(super) fn buffer(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

pub(super) const UNIFORM: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

pub(super) const PICTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: false },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

pub(super) fn bind<'a>(
    binding: u32,
    resource: wgpu::BindingResource<'a>,
) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry { binding, resource }
}

pub(super) fn spread(threads: u32) -> (u32, u32) {
    let g = threads.div_ceil(LANES).max(1);
    (g.min(65_535), g.div_ceil(65_535))
}

pub(super) fn mask_words(masks: &[u8]) -> Vec<u32> {
    let mut words: Vec<u32> = masks
        .chunks(4)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0u32, |w, (k, &b)| w | (u32::from(b) << (8 * k)))
        })
        .collect();
    if words.is_empty() {
        words.push(0);
    }
    words
}

impl FloorGlow {
    #[must_use]
    pub fn bytes() -> u64 {
        fixed_bytes() + level_bytes()
    }

    #[must_use]
    pub fn new(ctx: &GpuContext) -> Option<Self> {
        let device = &ctx.device;
        let held = ctx.ledger().reserve(Tier::Vram, Self::bytes()).ok()?;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-floor"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_phys_common.wgsl"),
                    include_str!("../fx_phys_light.wgsl"),
                    include_str!("../fx_phys_lit.wgsl"),
                    include_str!("../fx_phys_splat.wgsl"),
                    include_str!("../fx_phys_state.wgsl"),
                    include_str!("../fx_phys_floor.wgsl"),
                    include_str!("../fx_phys_surface.wgsl")
                )
                .into(),
            ),
        });
        let entries = [
            entry(8, buffer(false)),
            entry(9, buffer(false)),
            entry(10, UNIFORM),
            entry(13, buffer(true)),
            entry(14, UNIFORM),
            entry(15, PICTURE),
            entry(16, UNIFORM),
            entry(18, PICTURE),
            entry(20, buffer(false)),
            entry(21, buffer(false)),
            entry(22, UNIFORM),
            entry(23, buffer(true)),
            entry(24, buffer(true)),
            entry(25, UNIFORM),
            entry(29, buffer(true)),
        ];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-floor"),
            entries: &entries,
        });
        let reading = entries.map(|e| {
            if e.binding == 20 {
                entry(34, buffer(true))
            } else {
                e
            }
        });
        let reading = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-floor-read"),
            entries: &reading,
        });
        let ground = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-floor-surface"),
            entries: &[entry(25, UNIFORM), entry(27, buffer(false))],
        });
        let pipeline = |name: &'static str, layout: &wgpu::BindGroupLayout| {
            super::phys_pipes::compile(device, &module, &[layout], name)
        };
        let (state, jobs, reduce, coarse, shade) = (
            pipeline("phys_floor_state", &layout),
            pipeline("phys_floor_jobs", &layout),
            pipeline("phys_floor_sum", &reading),
            pipeline("phys_floor_spread", &reading),
            pipeline("phys_floor_paint", &reading),
        );
        let average =
            super::phys_pipes::compile(device, &module, &[&ground], "phys_surface_average");
        let storage = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let blank = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-phys-floor-blank"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Some(Self {
            state: state.wait(),
            jobs: jobs.wait(),
            reduce: reduce.wait(),
            coarse: coarse.wait(),
            shade: shade.wait(),
            average: average.wait(),
            layout,
            reading,
            ground,
            mean: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-phys-floor-mean"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            fixed: storage("fx-phys-floor-fixed", fixed_bytes()),
            levels: storage("fx-phys-floor-levels", level_bytes()),
            blank,
            _held: held,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn light(
        &self,
        ctx: &GpuContext,
        plane: &FloorPlane,
        surface: &Surface,
        state: &FloorState<'_>,
        jobs: Option<(&wgpu::Buffer, u32)>,
        cards: &[PhysCollider],
        masks: &[u8],
        target: &FloorTarget<'_>,
    ) {
        let device = &ctx.device;
        let init = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let uniform = wgpu::BufferUsages::UNIFORM;
        let storage = wgpu::BufferUsages::STORAGE;
        let look = init("fx-phys-floor-look", state.look, uniform);
        let pick = init(
            "fx-phys-floor-pick",
            bytemuck::bytes_of(&StatePick {
                first: 0,
                count: state.slots,
                ..state.pick
            }),
            uniform,
        );
        let none = [PhysCollider::default()];
        let card_list = init(
            "fx-phys-floor-cards",
            bytemuck::cast_slice(if cards.is_empty() { &none } else { cards }),
            storage,
        );
        let mask_list = init(
            "fx-phys-floor-masks",
            bytemuck::cast_slice(&mask_words(masks)),
            storage,
        );
        let empty = init("fx-phys-floor-nojobs", &[0u8; 64], storage);
        let ground = init(
            "fx-phys-floor-surface",
            bytemuck::bytes_of(surface),
            uniform | wgpu::BufferUsages::COPY_DST,
        );
        let (job_list, batch_count) = jobs.unwrap_or((&empty, 0));
        let heat = state.heat.create_view(&Default::default());
        let occluder = target
            .occluder
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let group = |args: &wgpu::Buffer, reads: bool| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-floor"),
                layout: if reads { &self.reading } else { &self.layout },
                entries: &[
                    bind(8, job_list.as_entire_binding()),
                    bind(9, target.light.as_entire_binding()),
                    bind(10, target.view.as_entire_binding()),
                    bind(13, state.state.as_entire_binding()),
                    bind(14, look.as_entire_binding()),
                    bind(15, wgpu::BindingResource::TextureView(&heat)),
                    bind(16, pick.as_entire_binding()),
                    bind(18, wgpu::BindingResource::TextureView(&occluder)),
                    bind(if reads { 34 } else { 20 }, self.fixed.as_entire_binding()),
                    bind(21, self.levels.as_entire_binding()),
                    bind(22, args.as_entire_binding()),
                    bind(23, card_list.as_entire_binding()),
                    bind(24, mask_list.as_entire_binding()),
                    bind(25, ground.as_entire_binding()),
                    bind(29, state.lit.as_entire_binding()),
                ],
            })
        };
        let args = |level: u32, count: u32, scale: f32, reads: bool| {
            group(
                &init(
                    "fx-phys-floor-args",
                    bytemuck::bytes_of(&FloorPlane {
                        level,
                        count,
                        scale,
                        ..*plane
                    }),
                    uniform,
                ),
                reads,
            )
        };
        let deposit = args(0, 0, plane.scale, false);
        let deposit_jobs = args(0, batch_count, 1.0, false);
        let shade = args(0, cards.len() as u32, plane.scale, true);
        let reduce: Vec<wgpu::BindGroup> =
            (1..LEVELS).map(|l| args(l, 0, plane.scale, true)).collect();
        let mut enc = ctx.encoder("fx-phys-floor");
        enc.clear_buffer(&self.fixed, 0, None);
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-floor"),
            timestamp_writes: None,
        });
        if state.slots > 0 {
            let (x, y) = spread(state.slots);
            pass.set_pipeline(&self.state);
            pass.set_bind_group(0, &deposit, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
        if batch_count > 0 {
            let (x, y) = spread(batch_count);
            pass.set_pipeline(&self.jobs);
            pass.set_bind_group(0, &deposit_jobs, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
        pass.set_pipeline(&self.reduce);
        for (l, g) in (1..LEVELS).zip(&reduce) {
            let n = (SIDE >> l).div_ceil(8);
            pass.set_bind_group(0, g, &[]);
            pass.dispatch_workgroups(n, n, 1);
        }
        if plane.own < 0 && surface.kind != 0 && surface.floor > 0.0 {
            let mean = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-floor-surface"),
                layout: &self.ground,
                entries: &[
                    bind(25, ground.as_entire_binding()),
                    bind(27, self.mean.as_entire_binding()),
                ],
            });
            pass.set_pipeline(&self.average);
            pass.set_bind_group(0, &mean, &[]);
            pass.dispatch_workgroups(1, 1, 1);
            drop(pass);
            enc.copy_buffer_to_buffer(&self.mean, 0, &ground, 64, 4);
            pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-phys-floor-shade"),
                timestamp_writes: None,
            });
        }
        if plane.shadows == 0 {
            pass.set_pipeline(&self.coarse);
            pass.set_bind_group(0, &shade, &[]);
            pass.dispatch_workgroups(target.w.div_ceil(32) + 1, target.h.div_ceil(32) + 1, 1);
        }
        pass.set_pipeline(&self.shade);
        pass.set_bind_group(0, &shade, &[]);
        pass.dispatch_workgroups(target.w.div_ceil(8), target.h.div_ceil(8), 1);
    }
}
