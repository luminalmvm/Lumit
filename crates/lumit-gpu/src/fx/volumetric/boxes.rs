use bytemuck::Zeroable;
use wgpu::util::DeviceExt;

use super::{v4, view_entry, HazeTextures, VolumeOp, MAX_VOLUMES};
use crate::fx::common::f16_bits;
use crate::fx::lighting::casters::variant;
use crate::fx::smoke::rooms_each_way;
use crate::GpuContext;

const RAMP: u32 = 256;
const RAMP_ROWS: u32 = 2 * MAX_VOLUMES as u32;
const HOTTEST: f32 = 1.5;
const GLOW_LEVELS: usize = 4;
const RISE: f32 = 0.45;
const AIR_MOST: u32 = 192;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuVolume {
    to_box: [[f32; 4]; 3],
    cells: [f32; 4],
    air: [f32; 4],
    smoke: [f32; 4],
    flame: [f32; 4],
    base: [f32; 4],
    detail: [f32; 4],
    scatter: [f32; 4],
    place: [f32; 4],
}

fn cells_of(texture: &wgpu::Texture) -> [u32; 3] {
    let size = texture.size();
    [size.width, size.height, size.depth_or_array_layers]
}

fn air_of(v: &VolumeOp) -> [u32; 3] {
    match &v.flow {
        Some(flow) => cells_of(&flow.maps[0]),
        None => cells_of(&v.fields).map(|c| c.div_ceil(2).clamp(8, AIR_MOST)),
    }
}

fn rooms_of(v: &VolumeOp) -> u32 {
    rooms_each_way(cells_of(&v.fields)).iter().product()
}

fn gpu_volumes(volumes: &[VolumeOp]) -> [GpuVolume; MAX_VOLUMES] {
    let mut out = [GpuVolume::zeroed(); MAX_VOLUMES];
    let mut rooms = 0;
    for (slot, v) in out.iter_mut().zip(volumes) {
        let l = &v.look;
        let c = l.from_box.map(glam::Vec3::from);
        let to_box = glam::Mat4::from_cols(
            c[0].extend(0.0),
            c[1].extend(0.0),
            c[2].extend(0.0),
            c[3].extend(1.0),
        )
        .inverse()
        .transpose()
        .to_cols_array_2d();
        let float = |c: [u32; 3]| c.map(|c| c as f32);
        let air = float(air_of(v));
        let turns = v.flow.as_ref().map_or(0.0, |f| f.turns);
        *slot = GpuVolume {
            to_box: [to_box[0], to_box[1], to_box[2]],
            cells: v4(float(cells_of(&v.fields)), l.thickness),
            air: v4(air, l.fade),
            smoke: v4(l.smoke, l.shadow),
            flame: [l.fire_start, l.fire_gain, l.fire_opacity, l.white_hot],
            base: v4(l.base, l.base_gain),
            detail: [
                l.detail,
                0.55 * l.detail,
                1.0 / l.detail_cells.max(1.0),
                l.clock * RISE * air[1],
            ],
            scatter: [l.forward, l.bleed, l.fill, l.fire_light],
            place: [
                rooms as f32,
                f32::from(v.flow.is_some()),
                turns,
                (turns.fract() * std::f32::consts::PI).sin(),
            ],
        };
        rooms += 2 * rooms_of(v);
    }
    out
}

fn ramps(volumes: &[VolumeOp]) -> Vec<u16> {
    const PARTS: usize = 8;
    let width = RAMP as usize * 4;
    let mut out = vec![0; width * RAMP_ROWS as usize];
    for (rows, v) in out.chunks_exact_mut(width * 2).zip(volumes) {
        let l = &v.look;
        let at = |x: f32| {
            let t = ((x.min(1.0) - 0.35) / 0.65).clamp(0.0, 1.0);
            let mix = t * t * (3.0 - 2.0 * t);
            let bright = x.max(0.0).powf(l.fire_contrast);
            let colour = [0, 1, 2]
                .map(|k| (l.fire_low[k] + (l.fire_high[k] - l.fire_low[k]) * mix) * bright);
            v4(colour, bright)
        };
        let (each, summed) = rows.split_at_mut(width);
        let mut sum = [0.0f32; 4];
        let mut x = 0.0;
        for (j, (one, total)) in each
            .chunks_exact_mut(4)
            .zip(summed.chunks_exact_mut(4))
            .enumerate()
        {
            let to = (j as f32 + 0.5) / RAMP as f32 * HOTTEST;
            let part = (to - x) / PARTS as f32;
            for k in 0..PARTS {
                let here = at(x + (k as f32 + 0.5) * part);
                for (s, h) in sum.iter_mut().zip(here) {
                    *s += h * part;
                }
            }
            x = to;
            for (o, v) in one.iter_mut().zip(at(to)) {
                *o = f16_bits(v);
            }
            for (o, v) in total.iter_mut().zip(sum) {
                *o = f16_bits(v);
            }
        }
    }
    out
}

pub(super) struct BoxFx {
    pub(super) march_layout: wgpu::BindGroupLayout,
    work_layout: wgpu::BindGroupLayout,
    noise_wrap: wgpu::Sampler,
    plain: std::sync::OnceLock<BoxPipelines>,
    shaded: [std::sync::OnceLock<ShadedPipelines>; 2],
}

pub(super) struct BoxPipelines {
    rooms: wgpu::ComputePipeline,
    soft: wgpu::ComputePipeline,
    even: wgpu::ComputePipeline,
    shrink: wgpu::ComputePipeline,
    widen: wgpu::ComputePipeline,
}

pub(super) struct ShadedPipelines {
    lit: wgpu::ComputePipeline,
    pub(super) march: wgpu::ComputePipeline,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn texture(
    binding: u32,
    filterable: bool,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension,
            multisampled: false,
        },
    )
}

fn buffer(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
    )
}

impl BoxFx {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        use wgpu::BufferBindingType::{Storage, Uniform};
        use wgpu::TextureViewDimension::{D2, D3};
        let solids = |range: std::ops::RangeInclusive<u32>| range.map(|b| texture(b, true, D3));
        let march: Vec<_> = solids(1..=8)
            .chain([
                buffer(0, Uniform),
                texture(9, false, D2),
                texture(13, true, D3),
                entry(
                    14,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                buffer(16, Storage { read_only: true }),
                texture(17, true, D2),
            ])
            .collect();
        let work: Vec<_> = solids(1..=4)
            .chain([
                buffer(0, Uniform),
                buffer(11, Uniform),
                buffer(12, Uniform),
                buffer(15, Storage { read_only: false }),
                texture(17, true, D2),
                texture(18, true, D3),
                texture(19, true, D3),
                entry(
                    21,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: D3,
                    },
                ),
            ])
            .collect();
        let layout = |label, entries: &[_]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        Self {
            march_layout: layout("fx-haze-boxes-layout", &march),
            work_layout: layout("fx-haze-boxes-work", &work),
            noise_wrap: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-haze-noise-wrap"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            plain: Default::default(),
            shaded: Default::default(),
        }
    }

    pub(super) fn pipes(
        &self,
        ctx: &GpuContext,
        module: &wgpu::ShaderModule,
        wide: &wgpu::BindGroupLayout,
        many: bool,
    ) -> (&BoxPipelines, &ShadedPipelines) {
        let work = || ctx.effect_layout("fx-haze-boxes", &[wide, &self.work_layout]);
        let plain = || {
            self.plain.get_or_init(|| {
                let work = work();
                let [rooms, soft, even, shrink, widen] = crate::compiling::kernels(
                    ctx,
                    &Default::default(),
                    [
                        ("smoke_rooms", module, &work),
                        ("box_soft", module, &work),
                        ("box_even", module, &work),
                        ("box_shrink", module, &work),
                        ("box_widen", module, &work),
                    ],
                );
                BoxPipelines {
                    rooms,
                    soft,
                    even,
                    shrink,
                    widen,
                }
            })
        };
        let shaded = || {
            self.shaded[usize::from(many)].get_or_init(|| {
                let last = ctx.effect_layout("fx-haze-boxes", &[wide, &self.march_layout]);
                let [lit, march] = crate::compiling::kernels(
                    ctx,
                    &wgpu::PipelineCompilationOptions {
                        constants: &variant(many),
                        ..Default::default()
                    },
                    [
                        ("smoke_lit", module, &work()),
                        ("boxes_march", module, &last),
                    ],
                );
                ShadedPipelines { lit, march }
            })
        };
        rayon::join(plain, shaded)
    }
}

struct Field {
    cells: [u32; 3],
    view: wgpu::TextureView,
}

impl Field {
    fn new(ctx: &GpuContext, label: &str, cells: [u32; 3]) -> Self {
        use wgpu::TextureUsages as U;
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: cells[0],
                height: cells[1],
                depth_or_array_layers: cells[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: U::TEXTURE_BINDING | U::STORAGE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self { cells, view }
    }

    fn groups(&self) -> [u32; 3] {
        self.cells.map(|c| c.div_ceil(4))
    }
}

pub(super) struct Scratch {
    air: [u32; 3],
    even: Option<Field>,
    soft: Field,
    shrunk: Vec<Field>,
    widened: Vec<Field>,
    atlas: Field,
}

impl Scratch {
    fn new(ctx: &GpuContext, air: [u32; 3], gas: Option<[u32; 3]>) -> Self {
        let mut sizes = Vec::new();
        let mut at = air;
        while sizes.len() < GLOW_LEVELS {
            at = at.map(|c| (c / 2).max(1));
            sizes.push(at);
            if at.iter().any(|c| *c < 4) {
                break;
            }
        }
        let field = |label: &'static str| move |c: &[u32; 3]| Field::new(ctx, label, *c);
        Self {
            air,
            even: gas.map(|cells| Field::new(ctx, "fx-haze-even", cells)),
            soft: Field::new(ctx, "fx-haze-soft", air),
            shrunk: sizes.iter().map(field("fx-haze-shrunk")).collect(),
            widened: sizes[..sizes.len() - 1]
                .iter()
                .map(field("fx-haze-widened"))
                .collect(),
            atlas: Field::new(ctx, "fx-haze-lit", [air[0], air[1], air[2] * 3]),
        }
    }

    fn glow(&self) -> &wgpu::TextureView {
        self.widened
            .first()
            .or(self.shrunk.last())
            .map_or(&self.soft.view, |f| &f.view)
    }
}

pub(super) struct Spare {
    out: Field,
    empty: Field,
    held: std::sync::Mutex<Vec<Scratch>>,
}

impl Spare {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        Self {
            out: Field::new(ctx, "fx-haze-spare", [1; 3]),
            empty: Field::new(ctx, "fx-haze-no-box", [1; 3]),
            held: Default::default(),
        }
    }

    fn take(&self, ctx: &GpuContext, v: &VolumeOp) -> Scratch {
        let air = air_of(v);
        let gas = v.flow.as_ref().map(|_| cells_of(&v.fields));
        self.held
            .lock()
            .ok()
            .and_then(|mut held| {
                let at = held
                    .iter()
                    .position(|s| s.air == air && s.even.as_ref().map(|f| f.cells) == gas)?;
                Some(held.swap_remove(at))
            })
            .unwrap_or_else(|| Scratch::new(ctx, air, gas))
    }

    fn give_back(&self, boxes: Vec<Scratch>) {
        if let Ok(mut held) = self.held.lock() {
            held.splice(0..0, boxes);
            held.truncate(MAX_VOLUMES);
        }
    }
}

pub(super) struct Boxes {
    pub(super) march: wgpu::BindGroup,
    held: Vec<Scratch>,
    rooms: wgpu::Buffer,
    passes: Vec<(Kind, wgpu::BindGroup, [u32; 3])>,
}

#[derive(Clone, Copy)]
enum Kind {
    Rooms,
    Soft,
    Even,
    Shrink,
    Widen,
    Lit,
}

fn whole(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: b.as_entire_binding(),
    }
}

impl Boxes {
    pub(super) fn new(
        ctx: &GpuContext,
        fx: &BoxFx,
        textures: &HazeTextures,
        volumes: &[VolumeOp],
        no_shadow: Option<&wgpu::Texture>,
    ) -> Self {
        let device = &ctx.device;
        let uniform = |label, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };
        let vbuf = uniform("fx-haze-volumes", bytemuck::bytes_of(&gpu_volumes(volumes)));
        let ramp = device
            .create_texture_with_data(
                &ctx.queue,
                &wgpu::TextureDescriptor {
                    label: Some("fx-haze-ramps"),
                    size: wgpu::Extent3d {
                        width: RAMP,
                        height: RAMP_ROWS,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(&ramps(volumes)),
            )
            .create_view(&Default::default());
        let count: u32 = volumes.iter().map(|v| 2 * rooms_of(v)).sum();
        let rooms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-haze-rooms"),
            size: u64::from(count.max(2)) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let fields: Vec<wgpu::TextureView> = volumes
            .iter()
            .map(|v| v.fields.create_view(&Default::default()))
            .collect();
        let held: Vec<Scratch> = volumes
            .iter()
            .map(|v| textures.spare.take(ctx, v))
            .collect();
        let none = &textures.spare.empty.view;
        let refused = no_shadow.map(|t| t.create_view(&Default::default()));
        let mut entries = vec![
            whole(0, &vbuf),
            view_entry(9, refused.as_ref().unwrap_or(&textures.takes_all)),
            view_entry(
                13,
                if volumes.is_empty() {
                    none
                } else {
                    textures.noise(ctx)
                },
            ),
            wgpu::BindGroupEntry {
                binding: 14,
                resource: wgpu::BindingResource::Sampler(&fx.noise_wrap),
            },
            whole(16, &rooms),
            view_entry(17, &ramp),
        ];
        for (k, binding) in (1u32..=4).enumerate() {
            let even = held.get(k).and_then(|s| s.even.as_ref()).map(|f| &f.view);
            entries.push(view_entry(binding, even.or(fields.get(k)).unwrap_or(none)));
            let lit = held.get(k).map_or(none, |s| &s.atlas.view);
            entries.push(view_entry(binding + 4, lit));
        }
        let march = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-haze-boxes"),
            layout: &fx.march_layout,
            entries: &entries,
        });
        let mut passes = Vec::new();
        let mut last = Vec::new();
        for (k, ((v, s), field)) in volumes.iter().zip(&held).zip(&fields).enumerate() {
            let slabs = [0, 1, 2].map(|slab| {
                uniform(
                    "fx-haze-which",
                    bytemuck::cast_slice(&[k as u32, slab, 0, 0]),
                )
            });
            let from = uniform(
                "fx-haze-from",
                bytemuck::cast_slice(&v.look.from_box.map(|c| v4(c, 0.0))),
            );
            let group = |which: &wgpu::Buffer,
                         one: &wgpu::TextureView,
                         two: &wgpu::TextureView,
                         out: &Field,
                         boxes: bool| {
                let mut entries = vec![
                    whole(0, &vbuf),
                    whole(11, which),
                    whole(12, &from),
                    whole(15, &rooms),
                    view_entry(17, &ramp),
                    view_entry(18, one),
                    view_entry(19, two),
                    view_entry(21, &out.view),
                ];
                for (k, binding) in (1u32..=4).enumerate() {
                    let soft = held.get(k).filter(|_| boxes);
                    entries.push(view_entry(binding, soft.map_or(none, |s| &s.soft.view)));
                }
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-haze-boxes-work"),
                    layout: &fx.work_layout,
                    entries: &entries,
                })
            };
            if v.flow.is_none() {
                let size = cells_of(&v.fields).map(|c| c.div_ceil(4));
                let bind = group(&slabs[0], field, none, &textures.spare.out, false);
                passes.push((Kind::Rooms, bind, size));
            }
            if let (Some(flow), Some(even)) = (&v.flow, &s.even) {
                let bind = group(&slabs[0], field, none, even, false);
                passes.push((Kind::Even, bind, even.groups()));
                for (slab, map) in slabs[1..].iter().zip(&flow.maps) {
                    let map = map.create_view(&Default::default());
                    let bind = group(slab, &map, none, &s.atlas, false);
                    passes.push((Kind::Even, bind, s.soft.groups()));
                }
            }
            let mut add = |kind, one, two, out: &Field| {
                passes.push((kind, group(&slabs[0], one, two, out, false), out.groups()));
            };
            add(Kind::Soft, field, none, &s.soft);
            let mut from = &s.soft.view;
            for out in &s.shrunk {
                add(Kind::Shrink, from, none, out);
                from = &out.view;
            }
            for (own, out) in s.shrunk.iter().zip(&s.widened).rev() {
                add(Kind::Widen, &own.view, from, out);
                from = &out.view;
            }
            let bind = group(&slabs[0], field, s.glow(), &s.atlas, true);
            last.push((Kind::Lit, bind, s.soft.groups()));
        }
        passes.extend(last);
        Self {
            march,
            held,
            rooms,
            passes,
        }
    }

    pub(super) fn prepare(
        &self,
        enc: &mut wgpu::CommandEncoder,
        (pipes, shaded): (&BoxPipelines, &ShadedPipelines),
        scene: &wgpu::BindGroup,
        volumes: &[VolumeOp],
    ) {
        let mut at = 0;
        for v in volumes {
            let size = u64::from(rooms_of(v)) * 4;
            if let Some(flow) = &v.flow {
                enc.copy_buffer_to_buffer(&flow.rooms, size, &self.rooms, at, size * 2);
            }
            at += size * 2;
        }
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-haze-lit"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, scene, &[]);
        for (kind, bind, [x, y, z]) in &self.passes {
            pass.set_pipeline(match kind {
                Kind::Rooms => &pipes.rooms,
                Kind::Soft => &pipes.soft,
                Kind::Even => &pipes.even,
                Kind::Shrink => &pipes.shrink,
                Kind::Widen => &pipes.widen,
                Kind::Lit => &shaded.lit,
            });
            pass.set_bind_group(1, bind, &[]);
            pass.dispatch_workgroups(*x, *y, *z);
        }
    }

    pub(super) fn give_back(self, textures: &HazeTextures) {
        textures.spare.give_back(self.held);
    }
}
