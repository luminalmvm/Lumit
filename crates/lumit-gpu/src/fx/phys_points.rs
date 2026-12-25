use crate::own_shader::OwnShaders as _;
use lumit_budget::Tier;
use wgpu::util::DeviceExt;

use super::phys_draw::{bind, entry, spread, StatePick, PICTURE, READ, STORAGE, UNIFORM};
use super::phys_pipes::LANES;
use crate::{GpuContext};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PhysPoint {
    pub pos: [f32; 3],
    pub speed: [f32; 3],
    pub age: f32,
    pub life: f32,
    pub rgb: [f32; 3],
    pub diameter: f32,
    pub alive: f32,
    pub id: u32,
}

pub struct PhysPoints {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

fn out_bytes(slots: u32) -> u64 {
    u64::from(slots.max(1)) * std::mem::size_of::<PhysPoint>() as u64
}

impl PhysPoints {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-points"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../fx_phys_common.wgsl"),
                    include_str!("../fx_phys_light.wgsl"),
                    include_str!("../fx_phys_lit.wgsl"),
                    include_str!("../fx_phys_splat.wgsl"),
                    include_str!("../fx_phys_state.wgsl"),
                    include_str!("../fx_phys_points.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("phys_points"),
            entries: &[
                entry(8, STORAGE),
                entry(13, READ),
                entry(14, UNIFORM),
                entry(15, PICTURE),
                entry(16, UNIFORM),
                entry(29, READ),
            ],
        });
        let pipeline =
            super::phys_pipes::compile(device, &module, &[&layout], "phys_points").wait();
        Self { layout, pipeline }
    }

    #[must_use]
    pub fn refusal(ctx: &GpuContext, slots: u32) -> (u64, u64) {
        let limits = ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        let bytes = out_bytes(slots);
        if bytes > most {
            (bytes, most)
        } else {
            (bytes * 2, ctx.ledger().free(Tier::Vram))
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn read(
        &self,
        ctx: &GpuContext,
        look: &[u8],
        heat: &wgpu::Texture,
        state: &wgpu::Buffer,
        slots: u32,
        pick: StatePick,
        lit: &wgpu::Buffer,
    ) -> Option<Vec<PhysPoint>> {
        use wgpu::BufferUsages as U;
        let (wanted, most) = Self::refusal(ctx, slots);
        if slots == 0 || wanted > most {
            return None;
        }
        let _held = ctx.ledger().reserve(Tier::Vram, wanted).ok()?;
        let bytes = out_bytes(slots);
        let buffer = |label, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let out = buffer("fx-phys-points", U::STORAGE | U::COPY_SRC);
        let staging = buffer("fx-phys-points-read", U::MAP_READ | U::COPY_DST);
        let uniform = |label, contents: &[u8]| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: U::UNIFORM,
                })
        };
        let look = uniform("fx-phys-points-look", look);
        let pick = uniform(
            "fx-phys-points-pick",
            bytemuck::bytes_of(&StatePick {
                first: 0,
                count: slots,
                ..pick
            }),
        );
        let heat_view = heat.create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-points"),
            layout: &self.layout,
            entries: &[
                bind(8, out.as_entire_binding()),
                bind(13, state.as_entire_binding()),
                bind(14, look.as_entire_binding()),
                bind(15, wgpu::BindingResource::TextureView(&heat_view)),
                bind(16, pick.as_entire_binding()),
                bind(29, lit.as_entire_binding()),
            ],
        });
        {
            let mut enc = ctx.encoder("fx-phys-points");
            {
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fx-phys-points"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &group, &[]);
                let (x, y) = spread(slots.div_ceil(LANES));
                pass.dispatch_workgroups(x, y, 1);
            }
            enc.copy_buffer_to_buffer(&out, 0, &staging, 0, bytes);
        }
        ctx.flush();
        crate::device::read_buffer(ctx, ("phys-points", slots), &staging)
    }
}
