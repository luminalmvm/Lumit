mod pieces;

use crate::own_shader::OwnShaders as _;
use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use super::phys_draw::queue::Queue;
use super::phys_draw::{
    bind, depth_texture, entry, spread, DrawCamera, DrawLight, DrawPipelines, LightSum, StatePick,
    PICTURE, READ, STORAGE, UNIFORM,
};
use super::phys_floor::FloorState;
use crate::GpuContext;

pub type Texel = [f32; 2];

pub struct FlakeBatch {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    costs: wgpu::ComputePipeline,
    blank: wgpu::Texture,
    shapes: Option<(u32, wgpu::Buffer, Reservation)>,
}

impl FlakeBatch {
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
                include_str!("../fx_phys_flake.wgsl")
            ),
        );
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-flake"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("phys_flakes"),
            entries: &[
                entry(9, STORAGE),
                entry(10, UNIFORM),
                entry(13, READ),
                entry(14, UNIFORM),
                entry(15, PICTURE),
                entry(16, UNIFORM),
                entry(18, PICTURE),
                entry(29, READ),
                entry(30, READ),
                entry(31, PICTURE),
                entry(32, STORAGE),
            ],
        });
        let pipeline = super::phys_pipes::compile(device, &module, &[&layout], "phys_flakes");
        let costs = super::phys_pipes::compile(device, &module, &[&layout], "phys_flake_costs");
        Self {
            layout,
            pipeline: pipeline.wait(),
            costs: costs.wait(),
            blank: depth_texture(ctx, 1, 1),
            shapes: None,
        }
    }

    fn ready(&mut self, ctx: &GpuContext, family: u32, make: impl FnOnce(u32) -> Vec<Texel>) {
        if self.shapes.as_ref().is_some_and(|(f, ..)| *f == family) {
            return;
        }
        self.shapes = None;
        let texels = make(family);
        let bytes: &[u8] = bytemuck::cast_slice(&texels);
        let Ok(held) = ctx.ledger().reserve(Tier::Vram, bytes.len() as u64) else {
            ctx.refuse_frame(bytes.len() as u64, ctx.ledger().free(Tier::Vram));
            return;
        };
        let buffer = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-flake-shapes"),
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE,
            });
        self.shapes = Some((family, buffer, held));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn lay(
        &mut self,
        ctx: &GpuContext,
        (pipes, sum): (&DrawPipelines, &LightSum),
        camera: &DrawCamera,
        light: &DrawLight,
        from: &FloorState<'_>,
        (occluder, sprite): (Option<&wgpu::Texture>, Option<&wgpu::Texture>),
        (family, make): (u32, impl FnOnce(u32) -> Vec<Texel>),
    ) {
        self.ready(ctx, family, make);
        let Some((_, shapes, _)) = self.shapes.as_ref() else {
            return;
        };
        let view = pipes.view_buffer(ctx, sum, camera, light, Queue::default());
        let look = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-look"),
                contents: from.look,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let heat = from.heat.create_view(&Default::default());
        let occluder = occluder
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let sprite = sprite
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let chunks = from.slots.div_ceil(pieces::CHUNK);
        let costs = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-flake-costs"),
            size: u64::from(chunks.max(1)) * 8,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let run = |pass: &mut wgpu::ComputePass<'_>, pick: StatePick, groups| {
            let picked = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-phys-pick"),
                    contents: bytemuck::bytes_of(&pick),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-flakes"),
                layout: &self.layout,
                entries: &[
                    bind(9, sum.light().as_entire_binding()),
                    bind(10, view.as_entire_binding()),
                    bind(13, from.state.as_entire_binding()),
                    bind(14, look.as_entire_binding()),
                    bind(15, wgpu::BindingResource::TextureView(&heat)),
                    bind(16, picked.as_entire_binding()),
                    bind(18, wgpu::BindingResource::TextureView(&occluder)),
                    bind(29, from.lit.as_entire_binding()),
                    bind(30, shapes.as_entire_binding()),
                    bind(31, wgpu::BindingResource::TextureView(&sprite)),
                    bind(32, costs.as_entire_binding()),
                ],
            });
            pass.set_bind_group(0, &group, &[]);
            let (x, y) = spread(groups);
            pass.dispatch_workgroups(x, y, 1);
        };
        let whole = pieces::Piece {
            first: 0,
            count: from.slots,
            bands: 1,
            skip: 0,
            groups: from.slots,
        };
        let jobs = if cfg!(target_arch = "wasm32") {
            vec![vec![whole]]
        } else {
            let read = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-phys-flake-costs"),
                size: costs.size(),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            {
                let mut enc = ctx.encoder("fx-phys-flake-costs");
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fx-phys-flake-costs"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.costs);
                run(&mut pass, whole.of(from.pick), chunks);
                drop(pass);
                enc.copy_buffer_to_buffer(&costs, 0, &read, 0, costs.size());
            }
            ctx.flush();
            let Some(costs) = crate::device::read_buffer::<[f32; 2]>(ctx, "flakes", &read) else {
                return;
            };
            pieces::jobs(&costs, from.slots, pieces::budget(ctx))
        };
        for (at, job) in jobs.iter().enumerate() {
            if at > 0 {
                ctx.flush();
                ctx.device.poll(wgpu::Maintain::Wait);
                if crate::stop::stopping() {
                    crate::stop::cut_short(true);
                    return;
                }
            }
            let mut enc = ctx.encoder("fx-phys-flakes");
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-phys-flakes"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            for piece in job {
                run(&mut pass, piece.of(from.pick), piece.groups);
            }
        }
    }
}

pub const SPRITE_MOST: u32 = 2048;

pub struct SpriteMips {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl SpriteMips {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-sprite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../fx_phys_sprite.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("phys_sprite_down"),
            entries: &[
                entry(0, PICTURE),
                entry(
                    1,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
                entry(2, UNIFORM),
            ],
        });
        let pipeline =
            super::phys_pipes::compile(device, &module, &[&layout], "phys_sprite_down").wait();
        Self { layout, pipeline }
    }

    #[must_use]
    pub fn plan(w: u32, h: u32) -> (u32, [u32; 2], u32, u64) {
        let step = w.max(h).div_ceil(SPRITE_MOST).max(1);
        let size = [w.div_ceil(step).max(1), h.div_ceil(step).max(1)];
        let levels = 32 - size[0].max(size[1]).leading_zeros();
        let bytes = (0..levels)
            .map(|k| u64::from((size[0] >> k).max(1)) * u64::from((size[1] >> k).max(1)) * 8)
            .sum();
        (step, size, levels, bytes)
    }

    #[must_use]
    pub fn make(
        &self,
        ctx: &GpuContext,
        from: &wgpu::Texture,
    ) -> Option<(wgpu::Texture, Reservation)> {
        let (step, [w, h], levels, bytes) = Self::plan(from.width(), from.height());
        let held = ctx.ledger().reserve(Tier::Vram, bytes).ok()?;
        let out = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-phys-sprite"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let level = |k: u32| {
            out.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: k,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mut enc = ctx.encoder("fx-phys-sprite");
        for k in 0..levels {
            let input = if k == 0 {
                from.create_view(&Default::default())
            } else {
                level(k - 1)
            };
            let output = level(k);
            let by = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-phys-sprite-step"),
                    contents: bytemuck::cast_slice(&[if k == 0 { step } else { 2 }, 0, 0, 0]),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-sprite"),
                layout: &self.layout,
                entries: &[
                    bind(0, wgpu::BindingResource::TextureView(&input)),
                    bind(1, wgpu::BindingResource::TextureView(&output)),
                    bind(2, by.as_entire_binding()),
                ],
            });
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-phys-sprite"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((w >> k).max(1).div_ceil(8), (h >> k).max(1).div_ceil(8), 1);
        }
        drop(enc);
        Some((out, held))
    }
}
