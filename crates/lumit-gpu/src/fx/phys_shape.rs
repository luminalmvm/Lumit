use crate::own_shader::OwnShaders as _;
use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use super::phys_draw::StatePick;
use super::phys_floor::{bind, buffer, entry, spread, FloorState, FloorTarget, PICTURE, UNIFORM};
use crate::{GpuContext};

const CELLS: u64 = 24_576;
const WORDS: u64 = 12;
const PROBES: u32 = 20;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Shape {
    pub to_cell: [[f32; 4]; 3],
    pub axis: [[f32; 4]; 3],
    pub centre: [f32; 4],
    pub size: [u32; 4],
    pub gain: [f32; 4],
    pub count: [u32; 4],
}

pub struct ShapeGlow {
    layout: wgpu::BindGroupLayout,
    state: wgpu::ComputePipeline,
    jobs: wgpu::ComputePipeline,
    list: wgpu::ComputePipeline,
    probe: wgpu::ComputePipeline,
    paint: wgpu::ComputePipeline,
    fixed: wgpu::Buffer,
    lights: wgpu::Buffer,
    probes: wgpu::Buffer,
    _held: Reservation,
}

fn sizes() -> [u64; 3] {
    [
        CELLS * WORDS * 4 + 16,
        CELLS * 32,
        u64::from(PROBES).pow(3) * 6 * 16,
    ]
}

impl ShapeGlow {
    #[must_use]
    pub fn bytes() -> u64 {
        sizes().iter().sum()
    }

    #[must_use]
    pub fn new(ctx: &GpuContext) -> Option<Self> {
        let device = &ctx.device;
        let held = ctx.ledger().reserve(Tier::Vram, Self::bytes()).ok()?;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-shape"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_phys_common.wgsl"),
                    include_str!("../fx_phys_light.wgsl"),
                    include_str!("../fx_phys_lit.wgsl"),
                    include_str!("../fx_phys_splat.wgsl"),
                    include_str!("../fx_phys_state.wgsl"),
                    include_str!("../fx_phys_shape.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-phys-shape"),
            entries: &[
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
                entry(24, buffer(false)),
                entry(29, buffer(true)),
            ],
        });
        let pipeline =
            |name: &'static str| super::phys_pipes::compile(device, &module, &[&layout], name);
        let (state, jobs, list, probe, paint) = (
            pipeline("shape_state"),
            pipeline("shape_jobs"),
            pipeline("shape_list"),
            pipeline("shape_probe"),
            pipeline("shape_paint"),
        );
        let storage = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let [fixed, lights, probes] = sizes();
        Some(Self {
            state: state.wait(),
            jobs: jobs.wait(),
            list: list.wait(),
            probe: probe.wait(),
            paint: paint.wait(),
            layout,
            fixed: storage("fx-phys-shape-fixed", fixed),
            lights: storage("fx-phys-shape-lights", lights),
            probes: storage("fx-phys-shape-probes", probes),
            _held: held,
        })
    }

    pub fn light(
        &self,
        ctx: &GpuContext,
        shape: &Shape,
        distances: &wgpu::Buffer,
        state: &FloorState<'_>,
        jobs: Option<(&wgpu::Buffer, u32)>,
        target: &FloorTarget<'_>,
    ) {
        let Some(occluder) = target.occluder else {
            return;
        };
        let init = |label, contents: &[u8], usage| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let uniform = wgpu::BufferUsages::UNIFORM;
        let look = init("fx-phys-shape-look", state.look, uniform);
        let pick = StatePick {
            first: 0,
            count: state.slots,
            ..state.pick
        };
        let pick = init("fx-phys-shape-pick", bytemuck::bytes_of(&pick), uniform);
        let none = init(
            "fx-phys-shape-nojobs",
            &[0u8; 64],
            wgpu::BufferUsages::STORAGE,
        );
        let (job_list, due) = jobs.unwrap_or((&none, 0));
        let [heat, occluder] = [state.heat, occluder].map(|t| t.create_view(&Default::default()));
        let group = |scale: f32| {
            let args = Shape {
                gain: [shape.gain[0], scale, shape.gain[2], 0.0],
                count: [due, 0, 0, 0],
                ..*shape
            };
            let args = init("fx-phys-shape-args", bytemuck::bytes_of(&args), uniform);
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-shape"),
                layout: &self.layout,
                entries: &[
                    bind(8, job_list.as_entire_binding()),
                    bind(9, target.light.as_entire_binding()),
                    bind(10, target.view.as_entire_binding()),
                    bind(13, state.state.as_entire_binding()),
                    bind(14, look.as_entire_binding()),
                    bind(15, wgpu::BindingResource::TextureView(&heat)),
                    bind(16, pick.as_entire_binding()),
                    bind(18, wgpu::BindingResource::TextureView(&occluder)),
                    bind(20, self.fixed.as_entire_binding()),
                    bind(21, self.lights.as_entire_binding()),
                    bind(22, args.as_entire_binding()),
                    bind(23, distances.as_entire_binding()),
                    bind(24, self.probes.as_entire_binding()),
                    bind(29, state.lit.as_entire_binding()),
                ],
            })
        };
        let (own, whole) = (group(shape.gain[1]), group(1.0));
        let mut enc = ctx.encoder("fx-phys-shape");
        enc.clear_buffer(&self.fixed, 0, None);
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-shape"),
            timestamp_writes: None,
        });
        let mut run = |pipeline, group, (x, y): (u32, u32)| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(x, y, 1);
        };
        if state.slots > 0 {
            run(&self.state, &own, spread(state.slots));
        }
        if due > 0 {
            run(&self.jobs, &whole, spread(due));
        }
        run(&self.list, &whole, spread(CELLS as u32));
        run(&self.probe, &whole, spread(PROBES.pow(3)));
        run(
            &self.paint,
            &whole,
            (target.w.div_ceil(8), target.h.div_ceil(8)),
        );
    }
}
