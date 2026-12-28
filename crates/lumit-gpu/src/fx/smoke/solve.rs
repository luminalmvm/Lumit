use crate::own_shader::OwnShaders as _;
use std::collections::HashMap;
use std::sync::OnceLock;

use wgpu::util::DeviceExt;

use super::pipes::buffer_entry;
use super::UNIFORM_STEP;
use crate::GpuContext;

const LEAST: u32 = 8;
const LEAST_ROUNDS: f32 = 5.0;
const LEAST_OVER: f32 = 1.5;
const CYCLES: [usize; 2] = [2, 3];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Level {
    cells: [u32; 4],
    other: [u32; 4],
    low: [f32; 4],
    high: [f32; 4],
}

fn levels(cells: [u32; 3]) -> Vec<[u32; 4]> {
    let mut out = vec![[cells[0], cells[1], cells[2], 0]];
    while let Some(&[x, y, z, at]) = out.last() {
        if x.max(y).max(z) <= LEAST {
            break;
        }
        out.push([x.div_ceil(2), y.div_ceil(2), z.div_ceil(2), at + x * y * z]);
    }
    out
}

pub(super) fn cells_held(cells: [u32; 3]) -> u64 {
    levels(cells)
        .iter()
        .map(|l| u64::from(l[0]) * u64::from(l[1]) * u64::from(l[2]))
        .sum()
}

fn level(all: &[[u32; 4]], k: usize, other: [u32; 4]) -> Level {
    let wide = (1u32 << k) as f32;
    let (full, here) = (all[0], all[k]);
    let low = 2.0 * wide / (wide + 1.0);
    let high = |axis: usize| {
        let middle = (here[axis] as f32 - 0.5) * wide - 0.5;
        wide / (full[axis] as f32 - middle).max(wide * 0.25)
    };
    Level {
        cells: here,
        other,
        low: [low, low, low, LEAST_OVER],
        high: [high(0), 0.0, high(2), LEAST_ROUNDS],
    }
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

struct Kernels {
    red: wgpu::ComputePipeline,
    black: wgpu::ComputePipeline,
    down: wgpu::ComputePipeline,
    up: wgpu::ComputePipeline,
    least: wgpu::ComputePipeline,
    faces: wgpu::ComputePipeline,
}

pub(super) struct SolvePipelines {
    module: wgpu::ShaderModule,
    buffers: wgpu::BindGroupLayout,
    level: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    kernels: [OnceLock<Kernels>; 2],
}

impl SolvePipelines {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-smoke-solve"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../fx_smoke_solve.wgsl").into()),
        });
        let buffers = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-smoke-solve"),
            entries: &[
                buffer_entry(0, false),
                buffer_entry(1, false),
                buffer_entry(2, false),
                buffer_entry(3, true),
            ],
        });
        let level = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-smoke-solve-level"),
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
        let layout = ctx.effect_layout("fx-smoke-solve", &[&buffers, &level]);
        Self {
            module,
            buffers,
            level,
            layout,
            kernels: Default::default(),
        }
    }

    pub(super) fn plain(&self, ctx: &GpuContext) {
        self.kernels(ctx, false);
    }

    #[cfg(any(
        target_os = "macos",
        all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
    ))]
    pub(super) fn build(&self, ctx: &GpuContext) {
        self.kernels(ctx, false);
        self.kernels(ctx, true);
    }

    fn kernels(&self, ctx: &GpuContext, solids: bool) -> &Kernels {
        self.kernels[usize::from(solids)].get_or_init(|| {
            let constants = HashMap::from([("SOLIDS".to_owned(), f64::from(u8::from(solids)))]);
            let [red, black, down, up, least, faces] = crate::compiling::kernels(
                ctx,
                &wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    zero_initialize_workgroup_memory: false,
                },
                [
                    "solve_red",
                    "solve_black",
                    "solve_down",
                    "solve_up",
                    "solve_least",
                    "solve_faces",
                ]
                .map(|entry| (entry, &self.module, &self.layout)),
            );
            Kernels {
                red,
                black,
                down,
                up,
                least,
                faces,
            }
        })
    }
}

pub(super) struct Solve {
    levels: Vec<[u32; 4]>,
    buffers: wgpu::BindGroup,
    level: wgpu::BindGroup,
    solids: bool,
}

impl Solve {
    pub(super) fn new(
        ctx: &GpuContext,
        pipes: &SolvePipelines,
        cells: [u32; 3],
        (pressure, spread, solid): (&wgpu::Buffer, &wgpu::Buffer, &wgpu::Buffer),
        solids: bool,
    ) -> Self {
        let levels = levels(cells);
        let mut bytes = vec![0u8; 2 * levels.len() * UNIFORM_STEP as usize];
        let each = (0..levels.len())
            .map(|k| level(&levels, k, levels.get(k + 1).copied().unwrap_or([0; 4])))
            .chain((0..levels.len()).map(|k| {
                let finer = k.checked_sub(1).and_then(|f| levels.get(f));
                level(&levels, k, finer.copied().unwrap_or([0; 4]))
            }));
        for (slot, level) in bytes.chunks_exact_mut(UNIFORM_STEP as usize).zip(each) {
            slot[..std::mem::size_of::<Level>()].copy_from_slice(bytemuck::bytes_of(&level));
        }
        let uniform = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-smoke-solve-levels"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let faces = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-smoke-solve-faces"),
            size: if solids { cells_held(cells) * 4 } else { 4 },
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let buffers = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-smoke-solve"),
            layout: &pipes.buffers,
            entries: &[
                entry(0, pressure),
                entry(1, spread),
                entry(2, &faces),
                entry(3, solid),
            ],
        });
        let level = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-smoke-solve-levels"),
            layout: &pipes.level,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniform,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<Level>() as u64),
                }),
            }],
        });
        Self {
            levels,
            buffers,
            level,
            solids,
        }
    }

    pub(super) fn open_faces(
        &self,
        ctx: &GpuContext,
        pipes: &SolvePipelines,
        pass: &mut wgpu::ComputePass<'_>,
    ) {
        if !self.solids {
            return;
        }
        pass.set_pipeline(&pipes.kernels(ctx, true).faces);
        pass.set_bind_group(0, &self.buffers, &[]);
        for (k, l) in self.levels.iter().enumerate() {
            let at = (self.levels.len() + k) as u32 * UNIFORM_STEP as u32;
            pass.set_bind_group(1, &self.level, &[at]);
            pass.dispatch_workgroups(l[0].div_ceil(4), l[1].div_ceil(4), l[2].div_ceil(4));
        }
    }

    pub(super) fn run(
        &self,
        ctx: &GpuContext,
        pipes: &SolvePipelines,
        pass: &mut wgpu::ComputePass<'_>,
        solids: bool,
    ) {
        let k = pipes.kernels(ctx, self.solids && solids);
        pass.set_bind_group(0, &self.buffers, &[]);
        let mut go = |pipe: &wgpu::ComputePipeline, at: usize, groups: [u32; 3]| {
            pass.set_pipeline(pipe);
            pass.set_bind_group(1, &self.level, &[at as u32 * UNIFORM_STEP as u32]);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
        };
        let half = |l: &[u32; 4]| [l[0].div_ceil(8), l[1].div_ceil(4), l[2].div_ceil(4)];
        let whole = |l: &[u32; 4]| [l[0].div_ceil(4), l[1].div_ceil(4), l[2].div_ceil(4)];
        let least = self.levels.len() - 1;
        if least > 0 {
            go(&k.red, 0, half(&self.levels[0]));
        }
        for _ in 0..CYCLES[usize::from(least > 3)] {
            for at in 0..least {
                let l = &self.levels[at];
                if at > 0 {
                    go(&k.red, at, half(l));
                }
                go(&k.black, at, half(l));
                go(&k.down, at, whole(&self.levels[at + 1]));
            }
            go(&k.least, least, [1, 1, 1]);
            for at in (0..least).rev() {
                let l = &self.levels[at];
                go(&k.up, at, half(l));
                go(&k.black, at, half(l));
                go(&k.red, at, half(l));
            }
        }
    }
}
