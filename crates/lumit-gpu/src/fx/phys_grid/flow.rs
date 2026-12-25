use crate::own_shader::OwnShaders as _;
use wgpu::util::DeviceExt;

use super::AirWork;
use crate::{GpuContext};

pub const FLOW_STEPS: u32 = 24;
const MOST_SEEDS: u64 = 40_000;
const LANES: u32 = 128;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FlowPass {
    pub origin: [f32; 4],
    pub cell: [f32; 4],
    pub seeds: [u32; 4],
    pub grid: [f32; 4],
    pub cells: [u32; 4],
    pub detail: [f32; 4],
    pub at: [f32; 4],
    pub axis: [f32; 4],
    pub hash: [u32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowSeeds {
    pub origin: [f32; 3],
    pub cell: [f32; 3],
    pub count: [u32; 3],
}

#[must_use]
pub fn flow_seeds([lo, hi]: [[f32; 3]; 2], density: f32) -> FlowSeeds {
    let extent = [0, 1, 2].map(|i| hi[i] - lo[i]);
    let least = (extent.into_iter().fold(0.0f32, f32::max) * 0.05).max(0.001);
    let extent = extent.map(|e| e.max(least));
    let k = (density * 2400.0 / (extent[0] * extent[1] * extent[2])).cbrt();
    let mut count = extent.map(|e| ((e * k).round() as i32).max(1) as u32);
    while count.iter().map(|c| u64::from(*c)).product::<u64>() > MOST_SEEDS {
        count = count.map(|c| (c / 2).max(1));
    }
    FlowSeeds {
        origin: lo,
        cell: [0, 1, 2].map(|i| extent[i] / count[i] as f32),
        count,
    }
}

impl AirWork {
    #[must_use]
    pub fn reach(&self) -> [[f32; 3]; 2] {
        let far = [0, 1, 2].map(|i| self.size.cells[i] as f32 * self.size.h + self.origin[i]);
        [self.origin, far]
    }
}

pub struct FlowPipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

pub struct FlowDraw<'a> {
    pub light: &'a wgpu::Buffer,
    pub view: &'a wgpu::Buffer,
    pub wind: &'a [u8],
    pub derived: &'a [u8],
    pub air: Option<&'a AirWork>,
}

fn entry(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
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

impl FlowPipeline {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        use wgpu::BufferBindingType as B;
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-flow"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../../fx_phys_common.wgsl"),
                    include_str!("../../fx_phys_splat.wgsl"),
                    include_str!("../../fx_phys_air.wgsl"),
                    include_str!("../../fx_phys_flow.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-flow"),
            entries: &[
                entry(0, B::Storage { read_only: true }),
                entry(1, B::Uniform),
                entry(2, B::Uniform),
                entry(3, B::Uniform),
                entry(9, B::Storage { read_only: false }),
                entry(10, B::Uniform),
            ],
        });
        let pipeline =
            crate::fx::phys_pipes::compile(device, &module, &[&layout], "phys_flow").wait();
        Self { layout, pipeline }
    }

    pub fn draw(&self, ctx: &GpuContext, args: &FlowPass, d: &FlowDraw<'_>) {
        use wgpu::BufferUsages as U;
        let seeds = args.seeds[0]
            .saturating_mul(args.seeds[1])
            .saturating_mul(args.seeds[2]);
        if seeds == 0 || args.seeds[3] == 0 {
            return;
        }
        let init = |label, contents: &[u8], usage| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let still = init("fx-phys-flow-still", &[0u8; 16], U::STORAGE);
        let air = d.air.map_or(&still, AirWork::air_now);
        let args_buffer = init("fx-phys-flow-args", bytemuck::bytes_of(args), U::UNIFORM);
        let wind = init("fx-phys-flow-wind", d.wind, U::UNIFORM);
        let forces = init("fx-phys-flow-forces", d.derived, U::UNIFORM);
        let bound = [
            (0, air),
            (1, &args_buffer),
            (2, &wind),
            (3, &forces),
            (9, d.light),
            (10, d.view),
        ];
        let entries = bound.map(|(binding, b)| wgpu::BindGroupEntry {
            binding,
            resource: b.as_entire_binding(),
        });
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-flow"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-phys-flow");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-flow"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(seeds.div_ceil(LANES), 1, 1);
    }
}
