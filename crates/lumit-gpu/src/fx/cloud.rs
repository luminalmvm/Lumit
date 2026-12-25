use crate::pace::Pace;
use crate::own_shader::OwnShaders as _;
use super::environment::{self, EnvironmentLight};
use super::volumetric::lens::HazeLens;
use super::FxEngine;
use crate::{GpuContext};
use bytemuck::Zeroable;
use glam::{Mat4, Vec3};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

mod cache;
#[cfg(test)]
mod cache_tests;
pub mod map;
pub mod shade;
pub mod shutter;

pub const MAX_CLOUDS: usize = 4;

const GRIDS: [(u32, u32); 4] = [(128, 32), (256, 64), (384, 96), (512, 128)];
const STEP_SCALES: [f32; 4] = [3.0, 1.0, 0.5, 0.25];
const MARCH_CAP: f32 = 16384.0;
const PROTOTYPE_SCALE: f64 = 3000.0;
const WEATHER_TILES: f64 = 5.0;
const SPARE_BYTES: u64 = 128 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct CloudLayer {
    pub from_box: [[f32; 3]; 4],
    pub coverage: f32,
    pub cloud_size: f32,
    pub towering: f32,
    pub rounding: f32,
    pub billows: f32,
    pub hardness: f32,
    pub detail: f32,
    pub detail_size: f32,
    pub density: f32,
    pub opacity: f32,
    pub seed: u32,
    pub wind_speed: f32,
    pub wind_direction: f32,
    pub evolution: f32,
    pub time: f64,
    pub sun: Option<Sun>,
    pub sun_elevation: f32,
    pub sun_direction: f32,
    pub sky_colour: [f32; 3],
    pub sky_light: f32,
    pub silver_lining: f32,
    pub softness: f32,
    pub quality: u32,
    pub endless: bool,
    pub fade_distance: f32,
    pub blur: bool,
    pub casts: bool,
    pub accepts: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    pub to_sun: [f32; 3],
    pub colour: [f32; 3],
    pub shadow: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GasView {
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub down: [f32; 3],
    pub forward: [f32; 3],
    pub zoom: f32,
    pub comp: (f32, f32),
    pub pixel: [f32; 4],
    pub whole: [f32; 4],
    pub lens: Option<HazeLens>,
}

pub enum CloudLight<'a> {
    Draft,
    Final {
        stop: &'a dyn Fn() -> bool,
        report: &'a dyn Fn(f32),
    },
}

#[derive(Clone)]
pub struct Gas {
    pub group: wgpu::BindGroup,
    pub layout: wgpu::BindGroupLayout,
    pub shutter: bool,
    pub(crate) samples: u32,
    pub(crate) lens: Option<shutter::Lens>,
    pub whole: wgpu::BindGroup,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuCloud {
    to_deck: [[f32; 4]; 3],
    extent: [f32; 4],
    scale: [f32; 4],
    shape: [f32; 4],
    off_shape: [f32; 4],
    off_detail: [f32; 4],
    off_weather: [f32; 4],
    sun: [f32; 4],
    sun_col: [f32; 4],
    sky: [f32; 4],
    up: [f32; 4],
    light: [f32; 4],
    grid_lo: [f32; 4],
    grid_size: [f32; 4],
    cache_lo: [f32; 4],
    cache_size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuGas {
    eye: [f32; 4],
    right: [f32; 4],
    down: [f32; 4],
    forward: [f32; 4],
    px: [f32; 4],
    steps: [f32; 4],
    clouds: [GpuCloud; MAX_CLOUDS],
    shutter: [f32; 4],
    views: [[f32; 4]; 4 * (shutter::SHUTTER_MOST + 1)],
    shifts: [[f32; 4]; 4 * (shutter::SHUTTER_MOST + 1)],
}

struct Noise {
    shape: wgpu::TextureView,
    detail: wgpu::TextureView,
    weather: wgpu::TextureView,
    room: wgpu::TextureView,
    shape_room: wgpu::TextureView,
    _held: Option<lumit_budget::Reservation>,
}

struct Kept {
    key: Vec<u8>,
    view: wgpu::TextureView,
    bytes: u64,
    _held: Option<lumit_budget::Reservation>,
}

struct CloudFx {
    layout: wgpu::BindGroupLayout,
    bake_layout: wgpu::BindGroupLayout,
    bake: wgpu::ComputePipeline,
    sampler: wgpu::Sampler,
    no_grid: wgpu::TextureView,
    no_environment: environment::Fallback,
    cache: cache::Bake,
    map: map::Pack,
    shade: shade::Bake,
    grid_pace: Pace,
    fine_pace: Pace,
}

#[derive(Default)]
pub(super) struct CloudSlot {
    fx: OnceLock<CloudFx>,
    noise: OnceLock<Noise>,
    grids: Mutex<Vec<Kept>>,
    caches: Mutex<Vec<cache::Kept>>,
    maps: Mutex<Vec<map::Kept>>,
    shades: Mutex<Vec<shade::Kept>>,
    nonce: AtomicU64,
    running: Mutex<Option<cache::Running>>,
    deferred: AtomicBool,
    generation: AtomicU64,
    substitutions: AtomicU64,
}

impl CloudSlot {
    pub(super) fn set_deferred(&self, deferred: bool) {
        self.deferred.store(deferred, Ordering::Relaxed);
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    pub(super) fn substitutions(&self) -> u64 {
        self.substitutions.load(Ordering::Relaxed)
    }

    pub(super) fn drop_grids(&mut self) {
        if let Ok(grids) = self.grids.get_mut() {
            grids.clear();
        }
        if let Ok(caches) = self.caches.get_mut() {
            caches.clear();
        }
        if let Ok(maps) = self.maps.get_mut() {
            maps.clear();
        }
        if let Ok(shades) = self.shades.get_mut() {
            shades.clear();
        }
        if let Ok(running) = self.running.get_mut() {
            *running = None;
        }
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 3],
    dimension: wgpu::TextureDimension,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: size[2],
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn entry(
    binding: u32,
    stages: wgpu::ShaderStages,
    ty: wgpu::BindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty,
        count: None,
    }
}

fn sampled(dim: wgpu::TextureViewDimension) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: dim,
        multisampled: false,
    }
}

fn loaded(dim: wgpu::TextureViewDimension) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: dim,
        multisampled: false,
    }
}

fn written(dim: wgpu::TextureViewDimension) -> wgpu::BindingType {
    wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format: wgpu::TextureFormat::Rgba16Float,
        view_dimension: dim,
    }
}

fn field_entries(stages: wgpu::ShaderStages) -> Vec<wgpu::BindGroupLayoutEntry> {
    use wgpu::TextureViewDimension as D;
    vec![
        entry(
            0,
            stages,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        entry(1, stages, sampled(D::D3)),
        entry(2, stages, sampled(D::D3)),
        entry(3, stages, sampled(D::D2)),
        entry(
            4,
            stages,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
        entry(16, stages, cache::storage(true)),
    ]
}

pub(crate) fn shader_source(head: &str, tail: &str) -> String {
    format!(
        "{head}\n{}\n{}\n{}\n{tail}",
        include_str!("../environment_core.wgsl"),
        include_str!("../cloud_core.wgsl"),
        include_str!("../cloud_bindings.wgsl"),
    )
}

impl CloudFx {
    fn new(device: &wgpu::Device) -> Self {
        use wgpu::TextureViewDimension as D;
        let frag = wgpu::ShaderStages::FRAGMENT;
        let mut entries = field_entries(frag);
        entries.extend((5..=8).map(|b| entry(b, frag, sampled(D::D3))));
        entries.extend(environment::layout(9, frag));
        entries.push(entry(13, frag, loaded(D::D2)));
        entries.push(entry(14, frag, loaded(D::D3)));
        entries.push(entry(15, frag, sampled(D::D3)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-gas"),
            entries: &entries,
        });
        let mut bake_entries = field_entries(wgpu::ShaderStages::COMPUTE);
        bake_entries.push(entry(20, wgpu::ShaderStages::COMPUTE, written(D::D3)));
        let bake_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-bake"),
            entries: &bake_entries,
        });
        let source =
            shader_source("", include_str!("../cloud_bake.wgsl")).replace("@group(1)", "@group(0)");
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("cloud-bake"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-bake"),
            bind_group_layouts: &[&bake_layout],
            push_constant_ranges: &[],
        });
        let bake = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloud-bake"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("gas_bake"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cloud-wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let no_grid = texture(
            device,
            "cloud-no-grid",
            [1, 1, 1],
            wgpu::TextureDimension::D3,
        )
        .create_view(&Default::default());
        Self {
            layout,
            bake_layout,
            bake,
            sampler,
            no_grid,
            no_environment: environment::Fallback::new(device),
            cache: cache::Bake::new(device),
            map: map::Pack::new(device),
            shade: shade::Bake::new(device),
            grid_pace: Pace::patchy(1 << 16),
            fine_pace: Pace::starting_at(16),
        }
    }
}

impl Noise {
    fn new(ctx: &GpuContext) -> Self {
        use wgpu::TextureDimension as T;
        use wgpu::TextureViewDimension as D;
        let device = &ctx.device;
        let bytes = crate::texture_bytes(wgpu::TextureFormat::Rgba16Float, 128, 128) * 128
            + crate::texture_bytes(wgpu::TextureFormat::Rgba16Float, 32, 32) * 32
            + crate::texture_bytes(wgpu::TextureFormat::Rgba16Float, 512, 512)
            + crate::texture_bytes(wgpu::TextureFormat::Rgba16Float, 128, 512)
            + crate::texture_bytes(wgpu::TextureFormat::Rgba16Float, 32, 32) * 32;
        let held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
        if held.is_none() {
            ctx.charge_vram(bytes);
        }
        let shape = texture(device, "cloud-shape", [128; 3], T::D3);
        let detail = texture(device, "cloud-detail", [32; 3], T::D3);
        let weather = texture(device, "cloud-weather", [512, 512, 1], T::D2);
        let room = texture(device, "cloud-room", [128, 512, 1], T::D2);
        let shape_room = texture(device, "cloud-shape-room", [32; 3], T::D3);
        let views = [&shape, &detail, &weather, &room, &shape_room]
            .map(|t| t.create_view(&Default::default()));
        let comp = wgpu::ShaderStages::COMPUTE;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-noise"),
            entries: &[
                entry(0, comp, written(D::D3)),
                entry(1, comp, written(D::D3)),
                entry(2, comp, written(D::D2)),
            ],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud-noise"),
            layout: &layout,
            entries: &[0u32, 1, 2].map(|b| wgpu::BindGroupEntry {
                binding: b,
                resource: wgpu::BindingResource::TextureView(&views[b as usize]),
            }),
        });
        let room_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-room"),
            entries: &[
                entry(3, comp, loaded(D::D2)),
                entry(4, comp, written(D::D2)),
                entry(5, comp, loaded(D::D3)),
                entry(6, comp, written(D::D3)),
            ],
        });
        let room_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud-room"),
            layout: &room_layout,
            entries: &[(3, 2), (4, 3), (5, 0), (6, 4)].map(|(b, v)| wgpu::BindGroupEntry {
                binding: b,
                resource: wgpu::BindingResource::TextureView(&views[v]),
            }),
        });
        let module = device.own_shader(wgpu::include_wgsl!("../cloud_noise.wgsl"));
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-noise"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let room_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-room"),
            bind_group_layouts: &[&room_layout],
            push_constant_ranges: &[],
        });
        let make_in = |e: &str, pl: &wgpu::PipelineLayout| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(e),
                layout: Some(pl),
                module: &module,
                entry_point: Some(e),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let make = |e: &str| make_in(e, &pl);
        let rooms = [
            make_in("gen_room", &room_pl),
            make_in("gen_shape_room", &room_pl),
        ];
        let passes = [
            (make("gen_shape"), [32, 32, 32]),
            (make("gen_detail"), [8, 8, 8]),
            (make("gen_weather"), [64, 64, 1]),
        ];
        {
            let mut encoder = ctx.encoder("cloud-noise");
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cloud-noise"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &group, &[]);
            for (pipeline, [x, y, z]) in &passes {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(*x, *y, *z);
            }
            pass.set_bind_group(0, &room_group, &[]);
            for (pipeline, [x, y, z]) in rooms.iter().zip([[16, 64, 1], [8, 8, 8]]) {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(x, y, z);
            }
        }
        let [shape, detail, weather, room, shape_room] = views;
        Self {
            shape,
            detail,
            weather,
            room,
            shape_room,
            _held: held,
        }
    }
}

fn trim<T>(kept: &mut Vec<T>, about: impl Fn(&T) -> (bool, u64)) {
    kept.sort_by_key(|k| about(k).0);
    let mut spare: u64 = kept.iter().map(&about).filter(|a| !a.0).map(|a| a.1).sum();
    let mut drop = 0;
    for (_, bytes) in kept.iter().map(&about).take_while(|a| !a.0) {
        if spare <= SPARE_BYTES {
            break;
        }
        spare -= bytes;
        drop += 1;
    }
    kept.drain(..drop);
}

fn unit_hash(seed: u32, salt: u32) -> f64 {
    let mut v = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453)
        ^ salt.wrapping_mul(2_654_435_761);
    v = ((v >> ((v >> 28) + 4)) ^ v).wrapping_mul(277_803_737);
    v = (v >> 22) ^ v;
    f64::from(v) / 4_294_967_296.0
}

fn seed_offset(seed: u32, texels: u32, salt: u32) -> [f64; 3] {
    [0, 1, 2]
        .map(|k| (unit_hash(seed, salt * 3 + k) * f64::from(texels)).floor() / f64::from(texels))
}

fn wrapped(v: [f64; 3]) -> [f32; 4] {
    [
        v[0].rem_euclid(1.0) as f32,
        v[1].rem_euclid(1.0) as f32,
        v[2].rem_euclid(1.0) as f32,
        0.0,
    ]
}

fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

struct Deck {
    to_deck: Mat4,
    extent: [f32; 3],
    up_world: Vec3,
}

fn deck(c: &CloudLayer) -> Option<Deck> {
    let [ax, ay, az, corner] = c.from_box.map(Vec3::from);
    let extent = [ax.length(), ay.length(), az.length()];
    if extent.iter().any(|e| !e.is_finite() || *e <= 1e-3) {
        return None;
    }
    let ex = ax / extent[0];
    let up = -ay / extent[1];
    let ez = az / extent[2];
    let origin = corner + ay;
    let rotate = Mat4::from_cols(
        ex.extend(0.0),
        up.extend(0.0),
        ez.extend(0.0),
        glam::Vec4::W,
    )
    .transpose();
    Some(Deck {
        to_deck: rotate * Mat4::from_translation(-origin),
        extent,
        up_world: up,
    })
}

fn gpu_cloud(c: &CloudLayer, mapped: bool) -> Option<(GpuCloud, GpuCloud, [u32; 2])> {
    let d = deck(c)?;
    let size = finite(c.cloud_size, 3000.0).max(1.0);
    let s = f64::from(size) / PROTOTYPE_SCALE;
    let sf = s as f32;
    let detail_size = finite(c.detail_size, 400.0).max(1.0);
    let weather_size = size * 8.0;
    let quality = (c.quality as usize).min(GRIDS.len() - 1);
    let (nx, ny) = GRIDS[quality];
    let opacity = finite(c.opacity, 1.0).clamp(0.0, 1.0);
    let sigma = 0.04 / sf * finite(c.density, 50.0).max(0.0) / 50.0 * opacity;
    let blown = shutter::blown(c, c.time);
    let turned = f64::from(finite(c.evolution, 0.0)) * 0.01 * f64::from(size) / 3f64.sqrt();
    let offsets = |blown: [f64; 3], varied: bool| {
        let looked = |scale: f64, texels: u32, salt: u32| {
            let o = seed_offset(c.seed, texels, salt);
            wrapped([0, 1, 2].map(|k| o[k] + (blown[k] + turned) / scale))
        };
        let wo = seed_offset(c.seed, 512, 3);
        let [x, y, z, _] = looked(f64::from(size), 128, 1);
        [
            [x, y, z, 1.0 + 6.0 * finite(c.hardness, 0.5).clamp(0.0, 1.0)],
            looked(f64::from(detail_size), 32, 2),
            [
                (wo[0] + 0.31 + blown[0] / f64::from(weather_size)).rem_euclid(WEATHER_TILES)
                    as f32,
                (wo[1] + 0.17 + blown[2] / f64::from(weather_size)).rem_euclid(WEATHER_TILES)
                    as f32,
                0.0,
                f32::from(u8::from(varied)),
            ],
        ]
    };
    let rounding = finite(c.rounding, 0.6).clamp(0.0, 1.0);
    let [off_shape, mut off_detail, off_weather] = offsets(blown, true);
    off_detail[3] = rounding;
    let sun_deck = match c.sun {
        Some(s) => d
            .to_deck
            .transform_vector3(Vec3::from(s.to_sun))
            .normalize_or_zero(),
        None => {
            let el = finite(c.sun_elevation, 20.0).to_radians();
            let az = finite(c.sun_direction, 20.0).to_radians();
            Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos())
        }
    };
    let sun_deck = if sun_deck == Vec3::ZERO {
        Vec3::Y
    } else {
        sun_deck
    };
    let sun_col = match c.sun {
        Some(s) => s
            .colour
            .map(|v| finite(v, 0.0).max(0.0) * std::f32::consts::PI),
        None => [std::f32::consts::PI; 3],
    };
    let sky_light = finite(c.sky_light, 100.0).max(0.0) / 100.0;
    let fade = finite(c.fade_distance, 0.0).max(0.0);
    let reach = if fade > 0.0 { fade } else { 64.0 * size };
    let [x, h, z] = d.extent;
    let (span, lo) = if c.endless {
        let across = f64::from(size) * 8.0;
        let at = |b: f64| (-b).rem_euclid(across) as f32;
        (
            [across as f32, h, across as f32],
            [at(blown[0]), 0.0, at(blown[2])],
        )
    } else {
        ([x, h, z], [0.0; 3])
    };
    let coverage = finite(c.coverage, 0.5).clamp(0.0, 1.0);
    let rows = d.to_deck.transpose().to_cols_array_2d();
    let mut cloud = GpuCloud {
        to_deck: [rows[0], rows[1], rows[2]],
        extent: [x, h, z, f32::from(u8::from(c.endless))],
        scale: [
            size,
            detail_size,
            weather_size,
            coverage + (0.35 + 0.3 * rounding) * coverage * (1.0 - coverage),
        ],
        shape: [
            finite(c.towering, 0.5).clamp(0.0, 1.0),
            finite(c.billows, 0.6).clamp(0.0, 1.0),
            finite(c.detail, 0.35).clamp(0.0, 1.0),
            sigma,
        ],
        off_shape,
        off_detail,
        off_weather,
        sun: [
            sun_deck.x,
            sun_deck.y,
            sun_deck.z,
            finite(c.silver_lining, 50.0).clamp(0.0, 100.0) / 50.0,
        ],
        sun_col: [
            sun_col[0],
            sun_col[1],
            sun_col[2],
            finite(c.softness, 100.0).clamp(0.0, 100.0) / 100.0,
        ],
        sky: [
            c.sky_colour[0].max(0.0) * sky_light,
            c.sky_colour[1].max(0.0) * sky_light,
            c.sky_colour[2].max(0.0) * sky_light,
            sky_light,
        ],
        up: [d.up_world.x, d.up_world.y, d.up_world.z, fade],
        light: [12.0 * sf, 6.0 * sf, reach, 0.0],
        grid_lo: [lo[0], lo[1], lo[2], ny as f32],
        grid_size: [span[0], span[1], span[2], nx as f32],
        cache_lo: [lo[0], lo[1], lo[2], cache::CELLS[1] as f32],
        cache_size: [span[0], span[1], span[2], 0.0],
    };
    let mut bake = cloud;
    if mapped {
        cloud.off_weather[2] = 1.0;
        bake.off_weather[2] = f32::from(u8::from(!c.endless));
    }
    if c.endless {
        [bake.off_shape, bake.off_detail, bake.off_weather] = offsets([0.0; 3], false);
        bake.off_detail[3] = rounding;
        bake.grid_lo = [0.0, 0.0, 0.0, ny as f32];
        bake.cache_lo = [0.0, 0.0, 0.0, cache::CELLS[1] as f32];
    }
    bake.light[2] = 64.0 * size;
    bake.cache_size[3] = cache::CELLS[0] as f32;
    Some((cloud, bake, [nx, ny]))
}

fn bake_key(cloud: &GpuCloud, map: Option<&map::CloudMap>) -> Vec<u8> {
    let mut masked = *cloud;
    masked.sun[3] = 0.0;
    masked.sun_col = [0.0; 4];
    masked.sky = [0.0; 4];
    masked.up = [0.0; 4];
    masked.light[2] = 0.0;
    masked.light[3] = 0.0;
    let mut key = bytemuck::bytes_of(&masked).to_vec();
    if let Some(map) = map {
        key.extend(map.name.to_le_bytes());
    }
    key
}

impl FxEngine {
    pub fn cloud_gas(
        &self,
        ctx: &GpuContext,
        (view, samples): (&GasView, &[(GasView, f64)]),
        (clouds, maps): (&[CloudLayer], &[Option<map::CloudMap>]),
        environment: Option<&EnvironmentLight>,
        light: &CloudLight<'_>,
    ) -> Option<Gas> {
        let mut gpu = GpuGas::zeroed();
        let mut bakes = Vec::with_capacity(MAX_CLOUDS);
        let mut sizes = Vec::with_capacity(MAX_CLOUDS);
        let mut mapped = Vec::with_capacity(MAX_CLOUDS);
        let mut drawn = Vec::with_capacity(MAX_CLOUDS);
        let mut used = Vec::with_capacity(MAX_CLOUDS);
        let mut count = 0usize;
        let mut steps = [f32::MAX, f32::MAX];
        for (k, c) in clouds.iter().enumerate() {
            if count == MAX_CLOUDS {
                break;
            }
            let map = maps.get(k).and_then(Option::as_ref);
            let Some((cloud, bake, n)) = gpu_cloud(c, map.is_some()) else {
                continue;
            };
            drawn.push(map);
            used.push(c);
            mapped.push(map.filter(|_| !c.endless));
            let sf = cloud.scale[0] / PROTOTYPE_SCALE as f32;
            let q = STEP_SCALES[(c.quality as usize).min(STEP_SCALES.len() - 1)];
            steps = [steps[0].min(6.0 * sf * q), steps[1].min(0.004 * q)];
            gpu.clouds[count] = cloud;
            bakes.push(bake);
            sizes.push(n);
            count += 1;
        }
        if count == 0 {
            return None;
        }
        let fx = self.cloud.fx.get_or_init(|| CloudFx::new(&ctx.device));
        let noise = self.cloud.noise.get_or_init(|| Noise::new(ctx));
        [gpu.eye, gpu.right, gpu.down, gpu.forward] = shutter::view_rows(view, count);
        let moving = shutter::fill(&mut gpu, samples, &used);
        let marks = used.iter().enumerate().map(|(k, c)| c.marks() << k);
        gpu.shutter[2] = marks.sum::<u32>() as f32;
        gpu.shutter[3] = used[0].sun.map_or(0.0, |s| s.shadow.clamp(0.0, 1.0));
        gpu.px = view.pixel;
        gpu.steps = [
            steps[0],
            steps[1],
            (f64::from(steps[1]).ln_1p() / std::f64::consts::LN_2) as f32,
            MARCH_CAP,
        ];
        let grids: Vec<wgpu::TextureView> = (0..count)
            .map(|k| self.cloud_grid(ctx, fx, noise, (&bakes[k], mapped[k]), sizes[k]))
            .collect();
        for cloud in gpu.clouds[..count].iter_mut().chain(bakes.iter_mut()) {
            cloud.light[3] = 1.0;
        }
        if let Ok(mut kept) = self.cloud.grids.lock() {
            let keys: Vec<Vec<u8>> = bakes
                .iter()
                .zip(&mapped)
                .map(|(b, m)| bake_key(b, *m))
                .collect();
            trim(&mut kept, |k| (keys.contains(&k.key), k.bytes));
        }
        let made = self.cloud_caches(
            ctx,
            fx,
            noise,
            (&bakes, &mapped),
            &used.iter().map(|c| c.hidden).collect::<Vec<_>>(),
            &grids,
            environment,
            light,
        )?;
        for (cloud, made) in gpu.clouds[..count].iter_mut().zip(&made) {
            if made.is_some() {
                cloud.cache_size[3] = cache::CELLS[0] as f32;
            }
        }
        let cached = self.cloud_cache_view(ctx, &made);
        let joined = self.cloud_map_join(ctx, &drawn);
        let uniform = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("cloud-gas"),
                contents: bytemuck::bytes_of(&gpu),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let views = environment.map(|e| environment::Views::of(ctx, e));
        let env = views
            .as_ref()
            .unwrap_or(&fx.no_environment.views)
            .entries(9, &fx.no_environment);
        let light = |k: usize| grids.get(k).unwrap_or(&fx.no_grid);
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&noise.shape),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&noise.detail),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&noise.weather),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&fx.sampler),
            },
        ];
        entries.extend((0..MAX_CLOUDS).map(|k| wgpu::BindGroupEntry {
            binding: 5 + k as u32,
            resource: wgpu::BindingResource::TextureView(light(k)),
        }));
        entries.extend(env);
        entries.push(wgpu::BindGroupEntry {
            binding: 13,
            resource: wgpu::BindingResource::TextureView(&noise.room),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 14,
            resource: wgpu::BindingResource::TextureView(&noise.shape_room),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 15,
            resource: wgpu::BindingResource::TextureView(cached.as_ref().unwrap_or(&fx.no_grid)),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 16,
            resource: joined.as_ref().unwrap_or(&fx.map.none).as_entire_binding(),
        });
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud-gas"),
            layout: &fx.layout,
            entries: &entries,
        });
        let whole = if view.whole == view.pixel {
            group.clone()
        } else {
            gpu.px = view.whole;
            let uniform = wgpu::util::DeviceExt::create_buffer_init(
                &ctx.device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("cloud-gas-whole"),
                    contents: bytemuck::bytes_of(&gpu),
                    usage: wgpu::BufferUsages::UNIFORM,
                },
            );
            entries[0] = wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            };
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cloud-gas-whole"),
                layout: &fx.layout,
                entries: &entries,
            })
        };
        Some(Gas {
            group,
            layout: fx.layout.clone(),
            shutter: moving,
            lens: shutter::lens(view, &used),
            samples: gpu.shutter[0].max(1.0) as u32,
            whole,
        })
    }

    fn cloud_grid(
        &self,
        ctx: &GpuContext,
        fx: &CloudFx,
        noise: &Noise,
        (cloud, map): (&GpuCloud, Option<&map::CloudMap>),
        [nx, ny]: [u32; 2],
    ) -> wgpu::TextureView {
        let key = bake_key(cloud, map);
        let found = self
            .cloud
            .grids
            .lock()
            .ok()
            .and_then(|kept| kept.iter().find(|k| k.key == key).map(|k| k.view.clone()));
        if let Some(view) = found {
            return view;
        }
        let bytes = crate::texture_bytes(wgpu::TextureFormat::Rgba16Float, nx, ny) * u64::from(nx);
        let held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
        if held.is_none() {
            ctx.charge_vram(bytes);
        }
        let grid = texture(
            &ctx.device,
            "cloud-light-grid",
            [nx, ny, nx],
            wgpu::TextureDimension::D3,
        );
        let view = grid.create_view(&Default::default());
        let mut one = GpuGas::zeroed();
        one.clouds[0] = *cloud;
        let uniform = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("cloud-bake"),
                contents: bytemuck::bytes_of(&one),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud-bake"),
            layout: &fx.bake_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&noise.shape),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&noise.detail),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&noise.weather),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&fx.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: map.map_or(&fx.map.none, |m| &m.buffer).as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 20,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        let mut run = fx.grid_pace.run();
        let layer = u64::from(nx) * u64::from(ny);
        let mut z = 0;
        while z < nx {
            let deep =
                ((run.next().min(1 << 18) / layer).min(u64::from(nx - z)) as u32 / 4 * 4).max(4);
            one.shutter[1] = z as f32;
            run.timed(ctx, u64::from(deep) * layer, || {
                ctx.queue
                    .write_buffer(&uniform, 0, bytemuck::bytes_of(&one));
                let mut encoder = ctx.encoder("cloud-bake");
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("cloud-bake"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&fx.bake);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(nx.div_ceil(4), ny.div_ceil(4), deep.div_ceil(4));
            });
            z += deep;
        }
        if let Ok(mut kept) = self.cloud.grids.lock() {
            kept.push(Kept {
                key,
                view: view.clone(),
                bytes,
                _held: held,
            });
        }
        view
    }
}
