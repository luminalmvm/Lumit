use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use super::kept::{Kept, KeptPool};
use super::phys_pipes::{PhysCollider, PhysColliders, MOST_COLLIDERS};
use crate::compiling::Compiling;
use crate::GpuContext;

pub mod flow;
mod reshape;

pub const CELL_BYTES: u64 = 112;
const GROW_BY: i32 = 16;
pub const DETAIL_CELLS: [u32; 4] = [64, 128, 200, 320];
pub const RELAX_ROUNDS: u32 = 40;
pub const RELAX_OMEGA: f32 = 1.7;

const AIR_BYTES: u64 = 16;
const UNIFORM_STEP: u64 = 256;
const LANES: u32 = 256;
const MOST_GROUPS: u32 = 65_535;
const AIR_SPECIFIC_HEAT: f32 = 1005.0;
const FORCES_BYTES: usize = 624;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Solve {
    Fast,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSize {
    pub cells: [u32; 3],
    pub h: f32,
}

impl GridSize {
    #[must_use]
    pub fn new(size: [f32; 3], detail: u32, quality: f32) -> Option<Self> {
        let size = size.map(f32::abs);
        let longest = size[0].max(size[1]).max(size[2]);
        let across = ((detail as f32 * quality) as i32).max(8);
        let h = longest / across as f32;
        if !(h.is_finite() && h > 0.0) {
            return None;
        }
        let cells = size.map(|s| ((s / h).round() as i32).max(4) as u32);
        Some(Self { cells, h })
    }

    #[must_use]
    pub fn cell_count(&self) -> u64 {
        self.cells.iter().map(|c| u64::from(*c)).product()
    }

    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.cell_count() * CELL_BYTES
    }

    fn half(&self) -> u64 {
        self.cell_count().div_ceil(2)
    }

    #[must_use]
    pub fn fitted(
        &self,
        origin: [f32; 3],
        set: [f32; 3],
        [lo, hi]: [[f32; 3]; 2],
    ) -> Option<(Self, [i32; 3])> {
        let h = self.h;
        let extent = (0..3).map(|i| hi[i] - lo[i]).fold(0.0f32, f32::max);
        let margin = (h * 4.0).max(extent * 0.05);
        let mut cells = self.cells;
        let mut by = [0i32; 3];
        for i in 0..3 {
            let was = self.cells[i] as i32;
            let low = (lo[i] - margin).min(origin[i]);
            let high = (hi[i] + margin).max(was as f32 * h + origin[i]);
            let most = self.most(set, i);
            let need = ((high - low) / h - 0.001).ceil() as i32;
            let n = if need > was {
                ((need + GROW_BY - 1) / GROW_BY * GROW_BY)
                    .min(most)
                    .max(was)
            } else {
                was
            };
            cells[i] = n as u32;
            by[i] = (((low - origin[i]) / h).floor() as i32).clamp(was - n, 0);
        }
        (cells != self.cells || by != [0; 3]).then_some((Self { cells, h }, by))
    }

    fn most(&self, set: [f32; 3], i: usize) -> i32 {
        (set[i].abs() * 1.5 / self.h).ceil() as i32
    }

    #[must_use]
    pub fn full(&self, set: [f32; 3]) -> bool {
        (0..3).all(|i| self.cells[i] as i32 >= self.most(set, i))
    }
}

#[must_use]
pub fn follow_shift(size: &GridSize, origin: [f32; 3], centre: [f32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|i| {
        let want = centre[i] - size.cells[i] as f32 * size.h * 0.5;
        ((want - origin[i]) / size.h).round() as i32
    })
}

#[must_use]
pub fn sub_steps(hz: f32, dt: f32) -> u32 {
    ((hz.max(10.0) * dt - 1e-4).ceil() as i32).max(1) as u32
}

#[must_use]
pub fn up_of(rise_axis: [f32; 3], gravity: [f32; 3]) -> [f32; 3] {
    let unit = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        (l > 0.0).then(|| v.map(|c| c / l))
    };
    unit(rise_axis)
        .or_else(|| unit(gravity).map(|g| g.map(|c| -c)))
        .unwrap_or([0.0, 1.0, 0.0])
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirSettings {
    pub hz: f32,
    pub density: f32,
    pub ambient: f32,
    pub gravity: f32,
    pub buoyancy: f32,
    pub up: [f32; 3],
    pub floor: Option<f32>,
    pub source: f32,
    pub source_window: [f32; 2],
    pub source_radius: f32,
    pub source_flicker: f32,
    pub wake: f32,
    pub blast: f32,
    pub blast_radius: f32,
    pub blast_time: f32,
    pub cooling: f32,
    pub damping: f32,
    pub stir: f32,
    pub stir_scale: f32,
    pub stir_evolve: f32,
    pub stir_decay: f32,
    pub settle_secs: f32,
    pub start_agitation: f32,
    pub swirl: f32,
    pub push: f32,
    pub heat: f32,
    pub forces: f32,
    pub obstacle_push: f32,
    pub solve: Solve,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirFrame {
    pub t: f32,
    pub dt: f32,
    pub start: f32,
    pub emitter: [[f32; 3]; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AirStep {
    pub cells: [u32; 4],
    pub origin: [f32; 4],
    pub up: [f32; 4],
    pub wind: [f32; 4],
    pub start: [f32; 4],
    pub finish: [f32; 4],
    pub moving: [f32; 4],
    pub heat: [f32; 4],
    pub wake: [f32; 4],
    pub stir: [f32; 4],
    pub mass: [f32; 4],
    pub seeds: [u32; 4],
    pub scene: [f32; 4],
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AirScene<'a> {
    pub derived: &'a [u8],
    pub cards: &'a [PhysCollider],
    pub masks: &'a [u8],
}

#[must_use]
pub fn air_steps(
    grid: &GridSize,
    origin: [f32; 3],
    settings: &AirSettings,
    frame: &AirFrame,
    wind: impl Fn(f32, [f32; 3]) -> [f32; 3],
) -> Vec<AirStep> {
    let s = settings;
    let h = grid.h;
    let count = sub_steps(s.hz, frame.dt);
    let dts = frame.dt / count as f32;
    let m_cell = s.density.max(0.05) * h * h * h;
    let [a, b] = frame.emitter;
    let moving = if frame.dt > 0.0 {
        let inv = 1.0 / frame.dt;
        [0, 1, 2].map(|i| (b[i] - a[i]) * inv)
    } else {
        [0.0; 3]
    };
    let source_radius = s.source_radius.max(h * 0.5);
    let wake_radius = s.source_radius.max(h);
    let blast_radius = s.blast_radius.max(h);
    let blast = if s.blast > 0.0 {
        s.blast * 3.0 / blast_radius
    } else {
        0.0
    };
    let g = if s.gravity > 0.0 { s.gravity } else { 9.81 };
    let beta = g * s.buoyancy / s.ambient.max(50.0);
    let inv_scale = 1.0 / s.stir_scale.max(0.01);
    let deposit = u32::from(s.push > 0.0 || s.heat > 0.0);
    let centre = [0, 1, 2].map(|i| grid.cells[i] as f32 * h * 0.5 + origin[i]);
    let t0 = frame.start;
    (0..count)
        .map(|i| {
            let t = i as f32 * dts + frame.t;
            let source = if t < s.source_window[0] || s.source_window[1] < t {
                0.0
            } else {
                s.source
            };
            let mut stir = s.stir;
            if s.stir_decay > 0.0 && t0 < t {
                stir *= (-(t - t0) / s.stir_decay).exp();
            }
            if s.settle_secs > 0.0 {
                stir *= (-(t - t0).max(0.0) / s.settle_secs).exp() * s.start_agitation + 1.0;
            }
            let mut burst = 0.0;
            if blast > 0.0 && t0 < t + dts {
                let e = (-(t - t0).max(0.0) / s.blast_time.max(0.001)).exp();
                if e > 0.01 {
                    burst = e * blast;
                }
            }
            let w = wind(dts * 0.5 + t, centre);
            AirStep {
                cells: [
                    grid.cells[0],
                    grid.cells[1],
                    grid.cells[2],
                    u32::from(s.floor.is_some()),
                ],
                origin: [origin[0], origin[1], origin[2], h],
                up: [s.up[0], s.up[1], s.up[2], s.floor.unwrap_or(0.0)],
                wind: [w[0], w[1], w[2], dts],
                start: [a[0], a[1], a[2], t],
                finish: [b[0], b[1], b[2], source],
                moving: [moving[0], moving[1], moving[2], source_radius],
                heat: [beta, s.cooling, s.damping, s.source_flicker],
                wake: [s.wake, wake_radius, burst, blast_radius],
                stir: [stir, inv_scale, s.stir_evolve, s.swirl],
                mass: [m_cell, m_cell * AIR_SPECIFIC_HEAT, s.push, RELAX_OMEGA],
                seeds: [s.seed, deposit * u32::from(i == 0), 0, 0],
                scene: [s.forces, s.obstacle_push, frame.dt * 0.5 + frame.t, 0.0],
            }
        })
        .collect()
}

struct Passes {
    sources: wgpu::BindGroup,
    curl: wgpu::BindGroup,
    confine: wgpu::BindGroup,
    forward: wgpu::BindGroup,
    back: wgpu::BindGroup,
    maccormack: wgpu::BindGroup,
    divergence: wgpu::BindGroup,
    gradient: wgpu::BindGroup,
    obstacles: wgpu::BindGroup,
}

struct Solver {
    pack_pressure: wgpu::BindGroup,
    pack_divergence: wgpu::BindGroup,
    relax: wgpu::BindGroup,
    unpack: wgpu::BindGroup,
}

pub struct AirWork {
    pub size: GridSize,
    pub origin: [f32; 3],
    air: [wgpu::Buffer; 3],
    pressure: wgpu::Buffer,
    divergence: wgpu::Buffer,
    deposit: wgpu::Buffer,
    front: usize,
    sets: [Passes; 2],
    solver: Solver,
    _held: Reservation,
}

impl AirWork {
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.size.bytes()
    }

    fn state_bytes(&self) -> u64 {
        self.size.cell_count() * (AIR_BYTES + 4)
    }

    #[must_use]
    pub fn deposit(&self) -> &wgpu::Buffer {
        &self.deposit
    }

    #[must_use]
    pub fn air_now(&self) -> &wgpu::Buffer {
        if self.front == 0 {
            &self.air[0]
        } else {
            &self.air[2]
        }
    }
}

type Pass = (wgpu::BindGroupLayout, wgpu::ComputePipeline);

pub struct AirPipelines {
    step_layout: wgpu::BindGroupLayout,
    scene_layout: wgpu::BindGroupLayout,
    sources: Pass,
    obstacles: (wgpu::BindGroupLayout, [wgpu::ComputePipeline; 2]),
    curl: Pass,
    confine: Pass,
    forward: Pass,
    back: Pass,
    maccormack: Pass,
    divergence: Pass,
    gradient: Pass,
    pack: Pass,
    unpack: Pass,
    regrid: Pass,
    bounds: Pass,
    relax: (wgpu::BindGroupLayout, [wgpu::ComputePipeline; 2]),
}

fn entry_of(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn buffer_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    entry_of(binding, wgpu::BufferBindingType::Storage { read_only })
}

impl AirPipelines {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-grid"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_phys_common.wgsl"),
                    include_str!("../fx_phys_air.wgsl"),
                    include_str!("../fx_phys_limbs.wgsl"),
                    include_str!("../fx_phys_grid.wgsl")
                )
                .into(),
            ),
        });
        let step_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-grid-step"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-grid-scene"),
            entries: &[
                entry_of(0, wgpu::BufferBindingType::Uniform),
                entry_of(1, wgpu::BufferBindingType::Uniform),
                buffer_entry(2, true),
            ],
        });
        let layout = |label: &str, read: &[u32], written: &[u32]| {
            let entries: Vec<_> = read
                .iter()
                .map(|b| buffer_entry(*b, true))
                .chain(written.iter().map(|b| buffer_entry(*b, false)))
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let pipeline_in = |entry: &'static str, layouts: &[&wgpu::BindGroupLayout]| {
            super::phys_pipes::compile(device, &module, layouts, entry)
        };
        let pipeline = |entry: &'static str, layout: &wgpu::BindGroupLayout| {
            pipeline_in(entry, &[layout, &step_layout])
        };
        let pass = |entry: &'static str, read: &[u32], written: &[u32]| {
            let l = layout(entry, read, written);
            let p = pipeline(entry, &l);
            (l, p)
        };
        let done =
            |(l, p): (wgpu::BindGroupLayout, Compiling<wgpu::ComputePipeline>)| (l, p.wait());
        let sources = layout("air_sources", &[], &[3, 9]);
        let obstacles = layout("air_obstacles", &[], &[3]);
        let relax_layout = layout("air_relax", &[6], &[5]);
        let bounds = layout("air_bounds", &[7], &[8]);
        let scened = |entry: &'static str, l: &wgpu::BindGroupLayout| {
            pipeline_in(entry, &[l, &step_layout, &scene_layout])
        };
        let source = scened("air_sources", &sources);
        let mid = scened("air_obstacles_mid", &obstacles);
        let end = scened("air_obstacles_end", &obstacles);
        let relax = [
            pipeline("air_relax_red", &relax_layout),
            pipeline("air_relax_black", &relax_layout),
        ];
        let bounds_pipeline = pipeline_in("air_bounds", &[&bounds]);
        let curl = pass("air_curl", &[0], &[3]);
        let confine = pass("air_confine", &[1], &[3]);
        let forward = pass("air_advect_forward", &[0, 1], &[3]);
        let back = pass("air_advect_back", &[0, 1], &[3]);
        let maccormack = pass("air_maccormack", &[0, 1], &[3]);
        let divergence = pass("air_divergence", &[0], &[5]);
        let gradient = pass("air_gradient", &[4], &[3]);
        let pack = pass("air_pack", &[4], &[5]);
        let unpack = pass("air_unpack", &[4], &[5]);
        let regrid = pass("air_regrid", &[0, 4], &[3, 5]);
        Self {
            sources: (sources, source.wait()),
            obstacles: (obstacles, [mid.wait(), end.wait()]),
            curl: done(curl),
            confine: done(confine),
            forward: done(forward),
            back: done(back),
            maccormack: done(maccormack),
            divergence: done(divergence),
            gradient: done(gradient),
            pack: done(pack),
            unpack: done(unpack),
            regrid: done(regrid),
            bounds: (bounds, bounds_pipeline.wait()),
            relax: (relax_layout, relax.map(Compiling::wait)),
            step_layout,
            scene_layout,
        }
    }

    #[must_use]
    pub fn work(&self, ctx: &GpuContext, size: GridSize, origin: [f32; 3]) -> Option<AirWork> {
        use wgpu::BufferUsages as U;
        let n = size.cell_count();
        let limits = ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        if n == 0 || n * 32 > most || n > u64::from(u32::MAX) {
            return None;
        }
        let held = ctx.ledger().reserve(Tier::Vram, size.bytes()).ok()?;
        let buffer = |label, bytes, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let state = U::STORAGE | U::COPY_DST | U::COPY_SRC;
        let air = ["fx-phys-air", "fx-phys-air-forward", "fx-phys-air-back"]
            .map(|label| buffer(label, n * AIR_BYTES, state));
        let curl = buffer("fx-phys-curl", n * AIR_BYTES, U::STORAGE);
        let pressure = buffer("fx-phys-pressure", n * 4, state);
        let divergence = buffer("fx-phys-divergence", n * 4, U::STORAGE | U::COPY_SRC);
        let deposit = buffer("fx-phys-deposit", n * 32, U::STORAGE | U::COPY_DST);
        let packed = size.half() * 2 * 4;
        let packed_pressure = buffer("fx-phys-pressure-packed", packed, U::STORAGE);
        let packed_divergence = buffer("fx-phys-divergence-packed", packed, U::STORAGE);
        let group = |layout: &wgpu::BindGroupLayout, buffers: &[(u32, &wgpu::Buffer)]| {
            let entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
                .iter()
                .map(|(binding, b)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: b.as_entire_binding(),
                })
                .collect();
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-grid-pass"),
                layout,
                entries: &entries,
            })
        };
        let set = |now: &wgpu::Buffer, carried: &wgpu::Buffer, next: &wgpu::Buffer| Passes {
            sources: group(&self.sources.0, &[(3, now), (9, &deposit)]),
            curl: group(&self.curl.0, &[(0, now), (3, &curl)]),
            confine: group(&self.confine.0, &[(1, &curl), (3, now)]),
            forward: group(&self.forward.0, &[(0, now), (1, now), (3, carried)]),
            back: group(&self.back.0, &[(0, now), (1, carried), (3, next)]),
            maccormack: group(&self.maccormack.0, &[(0, now), (1, carried), (3, next)]),
            divergence: group(&self.divergence.0, &[(0, next), (5, &divergence)]),
            gradient: group(&self.gradient.0, &[(4, &pressure), (3, next)]),
            obstacles: group(&self.obstacles.0, &[(3, next)]),
        };
        let [a, b, c] = &air;
        let sets = [set(a, b, c), set(c, b, a)];
        let solver = Solver {
            pack_pressure: group(&self.pack.0, &[(4, &pressure), (5, &packed_pressure)]),
            pack_divergence: group(&self.pack.0, &[(4, &divergence), (5, &packed_divergence)]),
            relax: group(
                &self.relax.0,
                &[(6, &packed_divergence), (5, &packed_pressure)],
            ),
            unpack: group(&self.unpack.0, &[(4, &packed_pressure), (5, &pressure)]),
        };
        Some(AirWork {
            size,
            origin,
            air,
            pressure,
            divergence,
            deposit,
            front: 0,
            sets,
            solver,
            _held: held,
        })
    }

    pub fn clear(&self, ctx: &GpuContext, work: &mut AirWork) {
        work.front = 0;
        let mut enc = ctx.encoder("fx-phys-grid-clear");
        enc.clear_buffer(&work.air[0], 0, None);
        enc.clear_buffer(&work.pressure, 0, None);
        enc.clear_buffer(&work.deposit, 0, None);
    }

    pub fn clear_deposit(&self, ctx: &GpuContext, work: &AirWork) {
        ctx.encoder("fx-phys-grid-clear")
            .clear_buffer(&work.deposit, 0, None);
    }

    #[must_use]
    pub fn keep(
        &self,
        ctx: &GpuContext,
        work: &AirWork,
        (pool, most): (&KeptPool, u64),
    ) -> Option<Kept> {
        let kept = pool.take(ctx, work.state_bytes(), most)?;
        self.copy_out(ctx, work, (kept.buffer(), kept.at()));
        Some(kept)
    }

    pub fn restore(
        &self,
        ctx: &GpuContext,
        work: &mut AirWork,
        (from, at, len): (&wgpu::Buffer, u64, u64),
    ) {
        if len != work.state_bytes() {
            return;
        }
        work.front = 0;
        let air = work.pressure.size() * 4;
        let mut enc = ctx.encoder("fx-phys-grid-restore");
        enc.copy_buffer_to_buffer(from, at, &work.air[0], 0, air);
        enc.copy_buffer_to_buffer(from, at + air, &work.pressure, 0, work.pressure.size());
        enc.clear_buffer(&work.deposit, 0, None);
    }

    #[must_use]
    pub fn read(&self, ctx: &GpuContext, work: &AirWork) -> Option<Vec<u8>> {
        use wgpu::BufferUsages as U;
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-grid-read"),
            size: work.state_bytes(),
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        self.copy_out(ctx, work, (&staging, 0));
        ctx.flush();
        crate::device::read_buffer(ctx, ("phys-grid", work.size.cells[0]), &staging)
    }

    fn copy_out(&self, ctx: &GpuContext, work: &AirWork, (to, at): (&wgpu::Buffer, u64)) {
        let air = work.pressure.size() * 4;
        let mut enc = ctx.encoder("fx-phys-grid-copy");
        enc.copy_buffer_to_buffer(work.air_now(), 0, to, at, air);
        enc.copy_buffer_to_buffer(&work.pressure, 0, to, at + air, work.pressure.size());
    }

    fn step_group(&self, ctx: &GpuContext, bytes: &[u8]) -> wgpu::BindGroup {
        let uniforms = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-grid-steps"),
                contents: bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-grid-steps"),
            layout: &self.step_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniforms,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<AirStep>() as u64),
                }),
            }],
        })
    }

    fn scene_group(&self, ctx: &GpuContext, scene: &AirScene<'_>) -> wgpu::BindGroup {
        let init = |label, contents: &[u8], usage| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let mut derived = scene.derived.to_vec();
        derived.resize(derived.len().max(FORCES_BYTES).next_multiple_of(16), 0);
        let mut cards = PhysColliders::default();
        for (to, c) in cards.list.iter_mut().zip(scene.cards) {
            *to = *c;
        }
        cards.count = scene.cards.len().min(MOST_COLLIDERS) as u32;
        let mut words = vec![0u32; scene.masks.len().div_ceil(4).max(1)];
        for (i, b) in scene.masks.iter().enumerate() {
            if let Some(w) = words.get_mut(i / 4) {
                *w |= u32::from(*b) << ((i % 4) * 8);
            }
        }
        use wgpu::BufferUsages as U;
        let buffers = [
            init("fx-phys-grid-forces", &derived, U::UNIFORM),
            init("fx-phys-grid-cards", bytemuck::bytes_of(&cards), U::UNIFORM),
            init(
                "fx-phys-grid-masks",
                bytemuck::cast_slice(&words),
                U::STORAGE,
            ),
        ];
        let entries: Vec<_> = (0u32..)
            .zip(&buffers)
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-grid-scene"),
            layout: &self.scene_layout,
            entries: &entries,
        })
    }

    pub fn steps(
        &self,
        ctx: &GpuContext,
        work: &mut AirWork,
        steps: &[AirStep],
        scene: &AirScene<'_>,
        solve: Solve,
    ) {
        if steps.is_empty() {
            return;
        }
        let rounds = match solve {
            Solve::Fast => RELAX_ROUNDS,
            Solve::Exact => RELAX_ROUNDS * 4,
        };
        let scene_group = self.scene_group(ctx, scene);
        let hits = !scene.cards.is_empty();
        let half = work.size.half();
        let n = work.size.cell_count();
        let mut bytes = vec![0u8; steps.len() * UNIFORM_STEP as usize];
        for (slot, step) in bytes.chunks_exact_mut(UNIFORM_STEP as usize).zip(steps) {
            let mut step = *step;
            step.seeds[2] = half as u32;
            step.seeds[3] = n as u32;
            if let Some(to) = slot.get_mut(..std::mem::size_of::<AirStep>()) {
                to.copy_from_slice(bytemuck::bytes_of(&step));
            }
        }
        let step_group = self.step_group(ctx, &bytes);
        let [x, y, z] = [
            work.size.cells[0].div_ceil(8),
            work.size.cells[1].div_ceil(8),
            work.size.cells[2].div_ceil(4),
        ];
        let lanes = u32::try_from(half.div_ceil(u64::from(LANES))).unwrap_or(u32::MAX);
        let line = [lanes.min(MOST_GROUPS), lanes.div_ceil(MOST_GROUPS)];
        let swirl = steps.iter().map(|s| s.stir[3] > 0.0).collect::<Vec<_>>();
        let mut front = work.front;
        let mut enc = ctx.encoder("fx-phys-grid-steps");
        for (k, swirls) in swirl.into_iter().enumerate() {
            let set = &work.sets[usize::from(front != 0)];
            let solver = &work.solver;
            let offset = [k as u32 * UNIFORM_STEP as u32];
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-phys-grid-step"),
                timestamp_writes: None,
            });
            pass.set_bind_group(1, &step_group, &offset);
            pass.set_bind_group(2, &scene_group, &[]);
            let mut grid = |pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bind, &[]);
                pass.dispatch_workgroups(x, y, z);
            };
            grid(&self.sources.1, &set.sources);
            if swirls {
                grid(&self.curl.1, &set.curl);
                grid(&self.confine.1, &set.confine);
            }
            grid(&self.forward.1, &set.forward);
            grid(&self.back.1, &set.back);
            grid(&self.maccormack.1, &set.maccormack);
            if hits {
                grid(&self.obstacles.1[0], &set.obstacles);
            }
            grid(&self.divergence.1, &set.divergence);
            let mut flat = |pipeline: &wgpu::ComputePipeline, bind: &wgpu::BindGroup| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bind, &[]);
                pass.dispatch_workgroups(line[0], line[1], 1);
            };
            flat(&self.pack.1, &solver.pack_pressure);
            flat(&self.pack.1, &solver.pack_divergence);
            for _ in 0..rounds {
                for colour in &self.relax.1 {
                    flat(colour, &solver.relax);
                }
            }
            flat(&self.unpack.1, &solver.unpack);
            pass.set_pipeline(&self.gradient.1);
            pass.set_bind_group(0, &set.gradient, &[]);
            pass.dispatch_workgroups(x, y, z);
            if hits {
                pass.set_pipeline(&self.obstacles.1[1]);
                pass.set_bind_group(0, &set.obstacles, &[]);
                pass.dispatch_workgroups(x, y, z);
            }
            front = 2 - front;
        }
        work.front = front;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn settings() -> AirSettings {
        AirSettings {
            hz: 60.0,
            density: 1.2,
            ambient: 293.0,
            gravity: 9.81,
            buoyancy: 1.0,
            up: up_of([0.0; 3], [0.0, -9.81, 0.0]),
            floor: Some(0.05),
            source: 300.0,
            source_window: [0.0, 0.25],
            source_radius: 0.1,
            source_flicker: 0.5,
            wake: 0.0,
            blast: 0.0,
            blast_radius: 0.0,
            blast_time: 0.0,
            cooling: 0.2,
            damping: 0.1,
            stir: 1.0,
            stir_scale: 0.3,
            stir_evolve: 1.0,
            stir_decay: 0.0,
            settle_secs: 0.0,
            start_agitation: 0.0,
            swirl: 0.35,
            push: 0.0,
            heat: 0.0,
            forces: 0.0,
            obstacle_push: 1.0,
            solve: Solve::Fast,
            seed: 7,
        }
    }

    fn heat_height(bytes: &[u8], size: &GridSize, origin: [f32; 3]) -> f32 {
        let [nx, ny, _] = size.cells.map(|c| c as usize);
        let air = &bytes[..size.cell_count() as usize * 16];
        let (mut sum, mut moment) = (0.0f64, 0.0f64);
        for (i, cell) in air.chunks_exact(16).enumerate() {
            let w = f32::from_le_bytes(cell[12..16].try_into().unwrap());
            assert!(w.is_finite());
            let y = origin[1] + size.h * (((i / nx) % ny) as f32 + 0.5);
            sum += f64::from(w);
            moment += f64::from(w) * f64::from(y);
        }
        assert!(sum > 0.0, "the source heated the air");
        (moment / sum) as f32
    }

    #[test]
    fn the_same_steps_come_to_the_same_bytes_and_heat_rises() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let pipes = AirPipelines::new(&ctx);
        let size = GridSize::new([1.0, 1.5, 1.0], 32, 1.0).unwrap();
        let side = size.cells[0] as f32 * size.h;
        let origin = [-side * 0.5, 0.0, -side * 0.5];
        let mut work = pipes.work(&ctx, size, origin).unwrap();
        let air = settings();
        let emitter = [0.0, 0.3, 0.0];
        let walk = |work: &mut AirWork, from: usize, to: usize| {
            for k in from..to {
                let frame = AirFrame {
                    t: k as f32 / 30.0,
                    dt: 1.0 / 30.0,
                    start: 0.0,
                    emitter: [emitter; 2],
                };
                let steps = air_steps(&size, origin, &air, &frame, |_, _| [0.05, 0.0, 0.0]);
                pipes.steps(&ctx, work, &steps, &AirScene::default(), Solve::Fast);
            }
        };
        pipes.clear(&ctx, &mut work);
        walk(&mut work, 0, 12);
        let pool = crate::fx::kept::KeptPool::default();
        let kept = pipes.keep(&ctx, &work, (&pool, u64::MAX)).unwrap();
        let early = pipes.read(&ctx, &work).unwrap();
        walk(&mut work, 12, 24);
        let first = pipes.read(&ctx, &work).unwrap();
        pipes.clear(&ctx, &mut work);
        walk(&mut work, 0, 24);
        assert!(first == pipes.read(&ctx, &work).unwrap(), "from empty");
        pipes.restore(&ctx, &mut work, kept.slice());
        walk(&mut work, 12, 24);
        assert!(
            first == pipes.read(&ctx, &work).unwrap(),
            "from a kept state"
        );

        let low = [origin[0] - 0.3, 0.2, 0.0];
        let (wider, by) = size.fitted(origin, [1.0, 1.5, 1.0], [low, low]).unwrap();
        assert!(by[0] < 0 && wider.cells[0] > size.cells[0]);
        let grown = pipes.grown(&ctx, &work, wider, by).unwrap();
        let moved = pipes.read(&ctx, &grown).unwrap();
        let [nx, ny, nz] = size.cells.map(|c| c as i32);
        let [mx, my, _] = wider.cells.map(|c| c as i32);
        for (k, j, i) in
            (0..nz).flat_map(|k| (0..ny).flat_map(move |j| (0..nx).map(move |i| (k, j, i))))
        {
            let was = (((k * ny + j) * nx + i) * 16) as usize;
            let now = ((((k - by[2]) * my + (j - by[1])) * mx + (i - by[0])) * 16) as usize;
            assert!(
                first[was..was + 16] == moved[now..now + 16],
                "cell {i} {j} {k} kept"
            );
        }

        let before = heat_height(&early, &size, origin);
        let after = heat_height(&first, &size, origin);
        assert!(
            before > emitter[1] && after > before + 2.0 * size.h,
            "heat rose: {before} then {after}"
        );
    }
}
