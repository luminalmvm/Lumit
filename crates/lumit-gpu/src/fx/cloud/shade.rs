use super::{
    bake_key, deck, entry, field_entries, gpu_cloud, map, shader_source, trim, written, CloudFx,
    CloudLayer, GpuGas, Noise, MAX_CLOUDS,
};
use crate::fx::lighting::{LightingKind, LightingLight};
use crate::fx::FxEngine;
use crate::pace::{tiles, Pace};
use crate::{own_shader::OwnShaders as _, pipeline_cache::DevicePipelines as _, GpuContext};
use bytemuck::Zeroable;
use glam::Vec3;
use wgpu::util::DeviceExt;

const SIDES: [u32; 4] = [512, 1024, 1024, 2048];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuShade {
    to_deck: [[f32; 4]; 3],
    high: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuShades {
    across: [f32; 4],
    down: [f32; 4],
    sun: [f32; 4],
    clouds: [GpuShade; MAX_CLOUDS],
}

#[derive(Clone)]
pub struct CloudShades {
    texture: wgpu::Texture,
    uniform: wgpu::Buffer,
    axis: [f32; 3],
}

impl CloudShades {
    pub(crate) fn bound(&self) -> (&wgpu::Texture, &wgpu::Buffer) {
        (&self.texture, &self.uniform)
    }

    pub(crate) fn shades(&self, l: &LightingLight) -> bool {
        l.kind == LightingKind::Parallel && l.axis == self.axis
    }
}

pub(crate) fn none(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cloud-shades-none"),
        size: std::mem::size_of::<GpuShades>() as u64,
        usage: wgpu::BufferUsages::UNIFORM,
        mapped_at_creation: false,
    })
}

pub(super) struct Kept {
    key: Vec<u8>,
    texture: wgpu::Texture,
    bytes: u64,
    _held: Option<lumit_budget::Reservation>,
}

pub(super) struct Bake {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    pace: Pace,
}

impl Bake {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let comp = wgpu::ShaderStages::COMPUTE;
        let mut entries = field_entries(comp);
        entries.push(entry(
            20,
            comp,
            written(wgpu::TextureViewDimension::D2Array),
        ));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-shade"),
            entries: &entries,
        });
        let source = shader_source("", include_str!("../../cloud_shade.wgsl"))
            .replace("@group(1)", "@group(0)");
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("cloud-shade"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-shade"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloud-shade"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("gas_shade_bake"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            layout,
            pipeline,
            pace: Pace::patchy(1 << 16),
        }
    }
}

impl CloudLayer {
    pub fn casts_shadow(&self) -> bool {
        self.casts && self.sun.is_some_and(|s| s.shadow > 0.0)
    }

    pub(super) fn marks(&self) -> u32 {
        u32::from(self.casts_shadow()) | u32::from(self.accepts) << 4 | u32::from(self.hidden) << 8
    }
}

struct Frame {
    corner: Vec3,
    across: Vec3,
    down: Vec3,
    width: f32,
}

fn frame(sun: Vec3, receivers: &[[f32; 3]], casters: &[&CloudLayer]) -> Option<Frame> {
    let up = if sun.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
    let across = sun.cross(up).try_normalize()?;
    let down = across.cross(sun);
    let fit = |points: &mut dyn Iterator<Item = Vec3>| {
        points
            .filter(|p| p.is_finite())
            .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
                let q = [p.dot(across), p.dot(down)];
                (
                    [lo[0].min(q[0]), lo[1].min(q[1])],
                    [hi[0].max(q[0]), hi[1].max(q[1])],
                )
            })
    };
    let (mut lo, mut hi) = fit(&mut receivers.iter().map(|p| Vec3::from(*p)));
    if !casters.iter().any(|c| c.endless) {
        let (blo, bhi) = fit(&mut casters.iter().flat_map(|c| {
            let [x, y, z, o] = c.from_box.map(Vec3::from);
            (0..8).map(move |k| {
                let on = |bit: usize, v: Vec3| if k & bit == 0 { Vec3::ZERO } else { v };
                o + on(1, x) + on(2, y) + on(4, z)
            })
        }));
        for k in 0..2 {
            lo[k] = lo[k].max(blo[k]);
            hi[k] = hi[k].min(bhi[k]);
        }
    }
    if hi[0] <= lo[0] && hi[1] <= lo[1] || hi[0] < lo[0] || hi[1] < lo[1] {
        return None;
    }
    let width = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.02 + 2.0;
    let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    Some(Frame {
        corner: across * (mid[0] - width * 0.5) + down * (mid[1] - width * 0.5),
        across,
        down,
        width,
    })
}

impl FxEngine {
    pub fn cloud_shades(
        &self,
        ctx: &GpuContext,
        (clouds, maps): (&[CloudLayer], &[Option<map::CloudMap>]),
        receivers: &[[f32; 3]],
        scale: f32,
    ) -> Option<CloudShades> {
        let casting: Vec<(usize, &CloudLayer)> = clouds
            .iter()
            .enumerate()
            .filter(|(_, c)| c.casts_shadow() && deck(c).is_some())
            .take(MAX_CLOUDS)
            .collect();
        let sun = casting.first()?.1.sun?;
        let to_sun = Vec3::from(sun.to_sun).try_normalize()?;
        let casters: Vec<&CloudLayer> = casting.iter().map(|c| c.1).collect();
        let f = frame(to_sun, receivers, &casters)?;
        let best = casters.iter().map(|c| c.quality as usize).max()?;
        let side = ((SIDES[best.min(SIDES.len() - 1)] as f32 * scale) as u32)
            .next_power_of_two()
            .clamp(256, 2048);
        let mut shades = GpuShades::zeroed();
        shades.across = (f.across / f.width)
            .extend(-f.corner.dot(f.across) / f.width)
            .to_array();
        shades.down = (f.down / f.width)
            .extend(-f.corner.dot(f.down) / f.width)
            .to_array();
        shades.sun = to_sun.extend(casters.len() as f32).to_array();
        let mut key = bytemuck::bytes_of(&[shades.across, shades.down, shades.sun]).to_vec();
        key.extend(side.to_le_bytes());
        let mut made = Vec::with_capacity(casting.len());
        for (slot, (k, c)) in casting.iter().enumerate() {
            let map = maps.get(*k).and_then(Option::as_ref);
            let (cloud, _, _) = gpu_cloud(c, map.is_some())?;
            let [x, h, z, endless] = cloud.extent;
            shades.clouds[slot] = GpuShade {
                to_deck: cloud.to_deck,
                high: [x, (0.3 + 0.7 * cloud.shape[0] + 1e-3) * h, z, endless],
            };
            key.extend(bake_key(&cloud, map));
            let mut one = GpuGas::zeroed();
            one.eye = f.corner.extend(0.0).to_array();
            one.right = (f.across * f.width).extend(0.0).to_array();
            one.down = (f.down * f.width).extend(0.0).to_array();
            one.forward = to_sun.extend(0.0).to_array();
            one.px = [0.0, 0.0, slot as f32, side as f32];
            one.clouds[0] = cloud;
            made.push((one, map));
        }
        Some(CloudShades {
            texture: self.cloud_shade_map(ctx, key, side, &mut made),
            uniform: ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("cloud-shades"),
                    contents: bytemuck::bytes_of(&shades),
                    usage: wgpu::BufferUsages::UNIFORM,
                }),
            axis: sun.to_sun.map(|v| -v),
        })
    }

    fn cloud_shade_map(
        &self,
        ctx: &GpuContext,
        key: Vec<u8>,
        side: u32,
        clouds: &mut [(GpuGas, Option<&map::CloudMap>)],
    ) -> wgpu::Texture {
        let kept = self.cloud.shades.lock().ok().and_then(|kept| {
            let found = kept.iter().find(|k| k.key == key)?;
            Some(found.texture.clone())
        });
        if let Some(texture) = kept {
            return texture;
        }
        let fx = self.cloud.fx.get_or_init(|| CloudFx::new(&ctx.device));
        let noise = self.cloud.noise.get_or_init(|| Noise::new(ctx));
        let bytes = crate::texture_bytes(FORMAT, side, side) * clouds.len() as u64;
        let held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
        if held.is_none() {
            ctx.charge_vram(bytes);
        }
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cloud-shades"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: clouds.len() as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let mut run = fx.shade.pace.run();
        for (one, map) in clouds {
            let uniform = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("cloud-shade"),
                    contents: bytemuck::bytes_of(one),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                });
            let seen = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cloud-shade"),
                layout: &fx.shade.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    seen(1, &noise.shape),
                    seen(2, &noise.detail),
                    seen(3, &noise.weather),
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&fx.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 16,
                        resource: map.map_or(&fx.map.none, |m| &m.buffer).as_entire_binding(),
                    },
                    seen(20, &view),
                ],
            });
            for [x, y, w, h] in tiles((side, side), fx.shade.pace.each(ctx.unified_memory, 1)) {
                one.px[0] = x as f32;
                one.px[1] = y as f32;
                run.timed(ctx, u64::from(w) * u64::from(h), || {
                    ctx.queue.write_buffer(&uniform, 0, bytemuck::bytes_of(one));
                    let mut encoder = ctx.encoder("cloud-shade");
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("cloud-shade"),
                        timestamp_writes: None,
                    });
                    pass.set_pipeline(&fx.shade.pipeline);
                    pass.set_bind_group(0, &group, &[]);
                    pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                });
            }
        }
        if let Ok(mut kept) = self.cloud.shades.lock() {
            trim(&mut kept, |k| (false, k.bytes));
            kept.push(Kept {
                key,
                texture: texture.clone(),
                bytes,
                _held: held,
            });
        }
        texture
    }
}
