use crate::own_shader::OwnShaders as _;
use wgpu::util::DeviceExt;

use super::phys_draw::queue::Queue;
use super::phys_draw::{
    bind, depth_texture, entry, spread, DrawCamera, DrawLight, DrawPipelines, LightSum, StatePick,
    PICTURE, QUEUE_JOBS, READ, STORAGE, UNIFORM,
};
use super::phys_floor::FloorState;
use crate::GpuContext;

pub struct RibbonDraw {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    blank: wgpu::Texture,
}

impl RibbonDraw {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let source = super::at_depth(
            ctx.working(),
            concat!(
                include_str!("../fx_phys_common.wgsl"),
                include_str!("../fx_phys_light.wgsl"),
                include_str!("../fx_phys_lit.wgsl"),
                include_str!("../fx_phys_splat.wgsl"),
                include_str!("../fx_phys_state.wgsl"),
                include_str!("../fx_phys_ribbon.wgsl")
            ),
        );
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-ribbon"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("phys_ribbons"),
            entries: &[
                entry(8, STORAGE),
                entry(9, STORAGE),
                entry(10, UNIFORM),
                entry(13, READ),
                entry(14, UNIFORM),
                entry(15, PICTURE),
                entry(16, UNIFORM),
                entry(18, PICTURE),
                entry(29, READ),
            ],
        });
        let pipeline = super::phys_pipes::compile(device, &module, &[&layout], "phys_ribbons");
        Self {
            layout,
            pipeline: pipeline.wait(),
            blank: depth_texture(ctx, 1, 1),
        }
    }

    pub fn lay(
        &self,
        ctx: &GpuContext,
        (pipes, sum): (&DrawPipelines, &LightSum),
        camera: &DrawCamera,
        light: &DrawLight,
        from: &FloorState<'_>,
        (occluder, history): (Option<&wgpu::Texture>, u32),
    ) {
        let view = pipes.view_buffer(ctx, sum, camera, light, Queue::default());
        let look = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-look"),
                contents: from.look,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let heat = from.heat.create_view(&Default::default());
        let hide = occluder
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let mut first = 0;
        while first < from.slots {
            let part = (from.slots - first).min((QUEUE_JOBS / (3 * history.max(1))).max(1));
            let picked = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-phys-pick"),
                    contents: bytemuck::bytes_of(&StatePick {
                        first,
                        count: part,
                        ..from.pick
                    }),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-ribbons"),
                layout: &self.layout,
                entries: &[
                    bind(8, sum.queue().as_entire_binding()),
                    bind(9, sum.light().as_entire_binding()),
                    bind(10, view.as_entire_binding()),
                    bind(13, from.state.as_entire_binding()),
                    bind(14, look.as_entire_binding()),
                    bind(15, wgpu::BindingResource::TextureView(&heat)),
                    bind(16, picked.as_entire_binding()),
                    bind(18, wgpu::BindingResource::TextureView(&hide)),
                    bind(29, from.lit.as_entire_binding()),
                ],
            });
            {
                let mut enc = ctx.encoder("fx-phys-ribbons");
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fx-phys-ribbons"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &group, &[]);
                let (x, y) = spread(part.div_ceil(64));
                pass.dispatch_workgroups(x, y, 1);
            }
            pipes.lay_queued(ctx, sum, camera, light, occluder, 0);
            first += part;
            if first < from.slots {
                ctx.flush();
            }
        }
    }
}
