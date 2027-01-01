use crate::own_shader::OwnShaders as _;
pub mod glow;
pub mod queue;

use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use self::queue::Queue;
use super::work_texture;
use crate::GpuContext;

pub const LEVELS: u32 = 7;
const LEVEL_RIM: u32 = 2;
pub const LIGHT_SCALE: f32 = 4_294_967_296.0;
pub const MAX_SAMPLES: u32 = 4096;
pub const EXPOSURE_ISO: f32 = 800.0;
pub const EXPOSURE_FSTOP: f32 = 2.8;
pub const QUEUE_JOBS: u32 = 1 << 19;
pub const PART_JOBS: u32 = 1 << 19;

const WORDS_PER_PIXEL: u64 = 6;
const DEPTH_WORDS: u64 = 2;
pub const DEPTH_SUM: f32 = 1.0;
pub const DEPTH_COVERED: f32 = 2.0;
pub const DEPTH_VIEW: f32 = 4.0;
pub const MOTION_VIEW: f32 = 8.0;
const TAIL_WORDS: u64 = 16;
const BINS_HEAD: u64 = 16;
const PAIRS_PER_JOB: u64 = 16;
const TILE_PX: u32 = 16;
const LANES: u32 = 64;
const MOST_GROUPS: u32 = 65_535;
const ARGS_BYTES: u64 = 48;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightBatch {
    pub p0: [f32; 3],
    pub p1: [f32; 3],
    pub u0: f32,
    pub u1: f32,
    pub colour: [f32; 3],
    pub diameter: f32,
    pub weight: f32,
    pub samples: u32,
}

impl LightBatch {
    #[must_use]
    pub fn still(p: [f32; 3], colour: [f32; 3], diameter: f32, weight: f32) -> Self {
        Self::moving(p, p, colour, diameter, weight)
    }

    #[must_use]
    pub fn moving(
        p0: [f32; 3],
        p1: [f32; 3],
        colour: [f32; 3],
        diameter: f32,
        weight: f32,
    ) -> Self {
        Self {
            p0,
            p1,
            u0: 0.0,
            u1: 1.0,
            colour,
            diameter,
            weight,
            samples: MAX_SAMPLES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub fwd: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Iris {
    pub blades: u32,
    pub angle: f32,
    pub round: f32,
    pub aspect: f32,
    pub cat_eye: f32,
    pub rim: f32,
    pub rings: f32,
    pub fringe: f32,
    pub swirl: f32,
}

impl Iris {
    pub const ROUND: Iris = Iris {
        blades: 0,
        angle: 0.0,
        round: 1.0,
        aspect: 1.0,
        cat_eye: 0.0,
        rim: 0.0,
        rings: 0.0,
        fringe: 0.0,
        swirl: 0.0,
    };

    fn shaped(&self) -> bool {
        (self.blades > 2 && self.round < 0.999)
            || self.aspect != 1.0
            || [self.cat_eye, self.rim, self.rings, self.fringe, self.swirl]
                .iter()
                .any(|v| *v != 0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawCamera {
    pub open: Pose,
    pub close: Pose,
    pub shutter: [f32; 2],
    pub f_px: f32,
    pub centre: Option<[f32; 2]>,
    pub focus: f32,
    pub coc_k: f32,
    pub psf: f32,
    pub iris: Iris,
    pub depth: [f32; 4],
    pub out: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawLight {
    pub gain: f32,
    pub lod: f32,
    pub soft: bool,
    pub feather: f32,
    pub blur_quality: u32,
    pub mix: f32,
    pub blend: u32,
    pub glow: glow::Glow,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StatePick {
    pub t: f32,
    pub open: f32,
    pub close: f32,
    pub still: f32,
    pub first: u32,
    pub count: u32,
    pub converge: u32,
    pub into_step: f32,
    pub eye: [f32; 3],
    pub ahead: f32,
    pub pieces: [u32; 4],
}

#[must_use]
pub fn exposure_gain(
    ev: f32,
    intensity: f32,
    iso: f32,
    fstop: f32,
    shutter_angle: f32,
    window: f32,
) -> f32 {
    let e = (ev + intensity).exp2() * (iso * 0.18) / (fstop * fstop * 12.5);
    if shutter_angle > 0.0 && window > 1e-9 {
        e * (shutter_angle / 360.0 / 24.0) / window
    } else {
        e
    }
}

#[must_use]
pub fn blur_step(quality: u32) -> (f32, f32) {
    let q = quality.min(3);
    let div = (1u32 << q) as f32;
    (0.4 / div, if q == 0 { 1e9 } else { 4.0 / div })
}

#[must_use]
pub fn level_dim(n: u32, level: u32) -> u32 {
    ((n + (1 << level) - 1) >> level) + if level > 0 { 2 * LEVEL_RIM } else { 0 }
}

#[must_use]
pub fn tiles(w: u32, h: u32) -> u32 {
    (0..LEVELS)
        .map(|l| level_dim(w, l).div_ceil(TILE_PX) * level_dim(h, l).div_ceil(TILE_PX))
        .sum()
}

fn pixels(w: u32, h: u32) -> u64 {
    (0..LEVELS)
        .map(|l| u64::from(level_dim(w, l)) * u64::from(level_dim(h, l)))
        .sum()
}

#[must_use]
pub fn light_words(w: u32, h: u32, depth: bool) -> u64 {
    pixels(w, h) * (WORDS_PER_PIXEL + if depth { DEPTH_WORDS } else { 0 }) + TAIL_WORDS
}

fn bins_head_words(w: u32, h: u32) -> u64 {
    BINS_HEAD + 3 * u64::from(tiles(w, h))
}

fn bins_words(w: u32, h: u32) -> u64 {
    bins_head_words(w, h) + (3 + PAIRS_PER_JOB) * u64::from(PART_JOBS)
}

fn queue_bytes() -> u64 {
    u64::from(QUEUE_JOBS) * std::mem::size_of::<LightBatch>() as u64
}

#[must_use]
pub fn light_bytes(w: u32, h: u32, depth: bool) -> u64 {
    (light_words(w, h, depth) + bins_words(w, h)) * 4 + queue_bytes()
}

#[must_use]
pub fn heat_table(ctx: &GpuContext, table: &[[f32; 3]]) -> wgpu::Texture {
    let mut rgba: Vec<f32> = table.iter().flat_map(|c| [c[0], c[1], c[2], 1.0]).collect();
    if rgba.is_empty() {
        rgba = vec![0.0; 4];
    }
    let size = wgpu::Extent3d {
        width: (rgba.len() / 4) as u32,
        height: 1,
        depth_or_array_layers: 1,
    };
    let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-phys-heat"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    ctx.queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(&rgba),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 16),
            rows_per_image: Some(1),
        },
        size,
    );
    tex
}

#[must_use]
pub fn life_table(ctx: &GpuContext, heat: &wgpu::Texture, rows: &[[f32; 4]]) -> wgpu::Texture {
    let width = heat.width();
    let size = wgpu::Extent3d {
        width,
        height: 3,
        depth_or_array_layers: 1,
    };
    ctx.charge_vram(crate::texture_bytes(heat.format(), width, 3));
    let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-phys-life"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: heat.format(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    ctx.encoder("fx-phys-life").copy_texture_to_texture(
        heat.as_image_copy(),
        tex.as_image_copy(),
        wgpu::Extent3d {
            width,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let half = rows.len() / 2;
    for (row, part) in [&rows[..half], &rows[half..]].into_iter().enumerate() {
        ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: row as u32 + 1,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(part),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(part.len() as u32 * 16),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: (part.len() as u32).min(width),
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    }
    tex
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct View {
    pos0: [f32; 4],
    right0: [f32; 4],
    up0: [f32; 4],
    fwd0: [f32; 4],
    pos1: [f32; 4],
    right1: [f32; 4],
    up1: [f32; 4],
    fwd1: [f32; 4],
    lens: [f32; 4],
    light: [f32; 4],
    step: [f32; 4],
    shutter: [f32; 4],
    size: [u32; 4],
    jobs: [u32; 4],
    iris: [f32; 4],
    bokeh: [f32; 4],
    swirl: [f32; 4],
    depth: [f32; 4],
    out: [f32; 4],
}

fn with(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

impl View {
    fn new(
        (cam, light): (&DrawCamera, &DrawLight),
        (w, h): (u32, u32),
        (first, count): (u32, u32),
        queue: Queue,
    ) -> Self {
        let (spacing, cap) = blur_step(light.blur_quality);
        let (a, b) = (&cam.open, &cam.close);
        Self {
            pos0: with(a.pos, 0.0),
            right0: with(a.right, 0.0),
            up0: with(a.up, 0.0),
            fwd0: with(a.fwd, 0.0),
            pos1: with(b.pos, 0.0),
            right1: with(b.right, 0.0),
            up1: with(b.up, 0.0),
            fwd1: with(b.fwd, 0.0),
            lens: {
                let [cx, cy] = cam.centre.unwrap_or([w as f32 * 0.5, h as f32 * 0.5]);
                [cam.f_px, cx, cy, cam.focus]
            },
            light: [cam.coc_k, cam.psf, light.gain, light.lod],
            step: [
                spacing,
                cap,
                if light.soft { 1.0 } else { -light.feather },
                light.mix,
            ],
            shutter: [
                cam.shutter[0],
                cam.shutter[1],
                queue.each as f32,
                queue.hold as f32,
            ],
            size: [w, h, LEVELS, tiles(w, h)],
            jobs: [first, count, QUEUE_JOBS, PART_JOBS],
            iris: [
                cam.iris.blades as f32,
                cam.iris.angle,
                cam.iris.round,
                cam.iris.aspect,
            ],
            bokeh: [
                cam.iris.cat_eye,
                cam.iris.rim,
                cam.iris.rings,
                cam.iris.fringe,
            ],
            swirl: [
                cam.iris.swirl,
                light.blend as f32,
                light.glow.amount,
                light.glow.white,
            ],
            depth: cam.depth,
            out: cam.out,
        }
    }
}

pub struct LightSum {
    pub w: u32,
    pub h: u32,
    pub depth: bool,
    buffer: wgpu::Buffer,
    bins: wgpu::Buffer,
    queue: wgpu::Buffer,
    args: wgpu::Buffer,
    _held: Reservation,
}

impl LightSum {
    #[must_use]
    pub fn queue(&self) -> &wgpu::Buffer {
        &self.queue
    }

    #[must_use]
    pub fn light(&self) -> &wgpu::Buffer {
        &self.buffer
    }
}

struct Lay {
    count: wgpu::ComputePipeline,
    tile: wgpu::ComputePipeline,
    direct: wgpu::ComputePipeline,
}

pub struct DrawPipelines {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    args: (wgpu::BindGroupLayout, [wgpu::ComputePipeline; 2]),
    scan: wgpu::ComputePipeline,
    place: wgpu::ComputePipeline,
    round: Lay,
    shaped: Lay,
    state: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    resolve: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    glow: glow::GlowPipes,
    blank: wgpu::Texture,
}

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

fn depth_like(ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-phys-depth"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

#[must_use]
pub fn depth_texture(ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    ctx.charge_vram(crate::texture_bytes(DEPTH_FORMAT, w, h));
    depth_like(ctx, w, h)
}

pub(super) fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

pub(super) const STORAGE: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Storage { read_only: false },
    has_dynamic_offset: false,
    min_binding_size: None,
};

pub(super) const READ: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Storage { read_only: true },
    has_dynamic_offset: false,
    min_binding_size: None,
};

pub(super) const PICTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: false },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

pub(super) const UNIFORM: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

pub(super) fn bind<'a>(
    binding: u32,
    resource: wgpu::BindingResource<'a>,
) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry { binding, resource }
}

pub(super) fn spread(groups: u32) -> (u32, u32) {
    (groups.min(MOST_GROUPS), groups.div_ceil(MOST_GROUPS))
}

impl DrawPipelines {
    #[must_use]
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let format = ctx.working();
        let source = super::at_depth(
            format,
            concat!(
                include_str!("../fx_phys_common.wgsl"),
                include_str!("../fx_phys_light.wgsl"),
                include_str!("../fx_phys_lit.wgsl"),
                include_str!("../fx_phys_splat.wgsl"),
                include_str!("../fx_blend_core.wgsl"),
                include_str!("../fx_phys_resolve.wgsl"),
                include_str!("../fx_phys_state.wgsl")
            ),
        );
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-draw"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = |name: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(name),
                entries,
            })
        };
        let pipeline = |name: &'static str, layout: &wgpu::BindGroupLayout| {
            super::phys_pipes::compile(device, &module, &[layout], name)
        };
        let splat = layout(
            "fx-phys-splat",
            &[
                entry(8, STORAGE),
                entry(9, STORAGE),
                entry(10, UNIFORM),
                entry(11, STORAGE),
                entry(18, PICTURE),
            ],
        );
        let args = layout(
            "phys_lay_args",
            &[
                entry(9, STORAGE),
                entry(10, UNIFORM),
                entry(11, STORAGE),
                entry(21, STORAGE),
            ],
        );
        let written = |format| wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        };
        let resolving = [
            entry(20, READ),
            entry(10, UNIFORM),
            entry(12, written(format)),
            entry(17, PICTURE),
            entry(18, PICTURE),
            entry(19, written(DEPTH_FORMAT)),
        ];
        let resolve = layout("phys_resolve", &resolving);
        let glow = glow::Starting::new(device, &module, &resolving);
        let state = layout(
            "phys_from_state",
            &[
                entry(8, STORAGE),
                entry(13, READ),
                entry(14, UNIFORM),
                entry(15, PICTURE),
                entry(16, UNIFORM),
                entry(29, READ),
            ],
        );
        let state_pipeline = pipeline("phys_from_state", &state);
        let resolve_pipeline = pipeline("phys_resolve", &resolve);
        let args_pipelines = ["phys_lay_args", "phys_lay_done"].map(|name| pipeline(name, &args));
        let lay = |shaped: bool| {
            let tile = if shaped {
                "phys_tile"
            } else {
                "phys_tile_round"
            };
            ["phys_bin_count", tile, "phys_lay_direct"].map(|name| {
                let set = std::iter::once(("PHYS_SHAPED".to_owned(), f64::from(shaped)));
                super::phys_pipes::compile_with(device, &module, &[&splat], name, set.collect())
            })
        };
        let (round, shaped) = (lay(false), lay(true));
        let scan = pipeline("phys_bin_scan", &splat);
        let place = pipeline("phys_bin_place", &splat);
        let built = |parts: [crate::compiling::Compiling<wgpu::ComputePipeline>; 3]| {
            let [count, tile, direct] = parts.map(|part| part.wait());
            Lay {
                count,
                tile,
                direct,
            }
        };
        Self {
            format,
            args: (args, args_pipelines.map(|p| p.wait())),
            scan: scan.wait(),
            place: place.wait(),
            round: built(round),
            shaped: built(shaped),
            state: (state, state_pipeline.wait()),
            resolve: (resolve, resolve_pipeline.wait()),
            glow: glow.wait(),
            layout: splat,
            blank: depth_like(ctx, 1, 1),
        }
    }

    #[must_use]
    pub fn light_refusal(ctx: &GpuContext, w: u32, h: u32, depth: bool) -> (u64, u64) {
        let limits = ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        let biggest = (light_words(w, h, depth) * 4).max(bins_words(w, h) * 4);
        if biggest > most {
            (biggest, most)
        } else {
            (light_bytes(w, h, depth), ctx.ledger().free(Tier::Vram))
        }
    }

    #[must_use]
    pub fn light_sum(&self, ctx: &GpuContext, w: u32, h: u32, depth: bool) -> Option<LightSum> {
        let (biggest, most) = Self::light_refusal(ctx, w, h, depth);
        if w == 0 || h == 0 || biggest > most {
            return None;
        }
        let light = light_words(w, h, depth) * 4;
        let bins = bins_words(w, h) * 4;
        let held = ctx
            .ledger()
            .reserve(Tier::Vram, light_bytes(w, h, depth))
            .ok()?;
        let buffer = |label, size, more| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | more,
                mapped_at_creation: false,
            })
        };
        Some(LightSum {
            w,
            h,
            depth,
            buffer: buffer("fx-phys-light", light, wgpu::BufferUsages::COPY_DST),
            bins: buffer("fx-phys-bins", bins, wgpu::BufferUsages::COPY_DST),
            queue: buffer("fx-phys-queue", queue_bytes(), wgpu::BufferUsages::COPY_DST),
            args: buffer("fx-phys-lay-args", ARGS_BYTES, wgpu::BufferUsages::INDIRECT),
            _held: held,
        })
    }

    #[must_use]
    pub fn jobs(&self, ctx: &GpuContext, jobs: &[LightBatch]) -> wgpu::Buffer {
        let empty = [<LightBatch as bytemuck::Zeroable>::zeroed()];
        let contents = if jobs.is_empty() { &empty[..] } else { jobs };
        ctx.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-jobs"),
                contents: bytemuck::cast_slice(contents),
                usage: wgpu::BufferUsages::STORAGE,
            })
    }

    pub fn begin(&self, ctx: &GpuContext, sum: &LightSum) {
        ctx.encoder("fx-phys-begin")
            .clear_buffer(&sum.buffer, 0, None);
    }

    #[must_use]
    pub fn view_buffer(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        queue: Queue,
    ) -> wgpu::Buffer {
        self.view(ctx, sum, (camera, light), (0, 0), queue)
    }

    fn view(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        seen: (&DrawCamera, &DrawLight),
        jobs: (u32, u32),
        queue: Queue,
    ) -> wgpu::Buffer {
        let view = View::new(seen, (sum.w, sum.h), jobs, queue);
        ctx.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-view"),
                contents: bytemuck::bytes_of(&view),
                usage: wgpu::BufferUsages::UNIFORM,
            })
    }

    fn lay_part(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        (view, camera): (&wgpu::Buffer, &DrawCamera),
        jobs: &wgpu::Buffer,
        occluder: Option<&wgpu::Texture>,
    ) {
        let lay = if camera.coc_k > 0.0 && camera.iris.shaped() {
            &self.shaped
        } else {
            &self.round
        };
        let occluder = occluder
            .unwrap_or(&self.blank)
            .create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-splat"),
            layout: &self.layout,
            entries: &[
                bind(8, jobs.as_entire_binding()),
                bind(9, sum.buffer.as_entire_binding()),
                bind(10, view.as_entire_binding()),
                bind(11, sum.bins.as_entire_binding()),
                bind(18, wgpu::BindingResource::TextureView(&occluder)),
            ],
        });
        let args = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-lay-args"),
            layout: &self.args.0,
            entries: &[
                bind(9, sum.buffer.as_entire_binding()),
                bind(10, view.as_entire_binding()),
                bind(11, sum.bins.as_entire_binding()),
                bind(21, sum.args.as_entire_binding()),
            ],
        });
        let mut enc = ctx.encoder("fx-phys-lay");
        enc.clear_buffer(&sum.bins, 0, Some(bins_head_words(sum.w, sum.h) * 4));
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-lay"),
            timestamp_writes: None,
        });
        let [sizes, done] = &self.args.1;
        let measure = |pass: &mut wgpu::ComputePass<'_>, pipe: &wgpu::ComputePipeline| {
            pass.set_bind_group(0, &args, &[]);
            pass.set_pipeline(pipe);
            pass.dispatch_workgroups(1, 1, 1);
            pass.set_bind_group(0, &group, &[]);
        };
        let sized = |pass: &mut wgpu::ComputePass<'_>, pipe: &wgpu::ComputePipeline, slot: u64| {
            pass.set_pipeline(pipe);
            pass.dispatch_workgroups_indirect(&sum.args, slot * 12);
        };
        measure(&mut pass, sizes);
        sized(&mut pass, &lay.count, 0);
        pass.set_pipeline(&self.scan);
        pass.dispatch_workgroups(1, 1, 1);
        measure(&mut pass, sizes);
        sized(&mut pass, &self.place, 1);
        sized(&mut pass, &lay.tile, 2);
        sized(&mut pass, &lay.direct, 3);
        measure(&mut pass, done);
    }

    pub fn lay(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        jobs: &wgpu::Buffer,
        count: u32,
    ) {
        self.lay_in_scene(ctx, sum, camera, light, jobs, count, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn lay_in_scene(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        jobs: &wgpu::Buffer,
        count: u32,
        occluder: Option<&wgpu::Texture>,
    ) {
        let mut first = 0;
        while first < count {
            let part = (count - first).min(PART_JOBS);
            let view = self.view(ctx, sum, (camera, light), (first, part), Queue::default());
            self.lay_part(ctx, sum, (&view, camera), jobs, occluder);
            first += part;
            if first < count {
                ctx.flush();
            }
        }
    }

    pub fn lay_queued(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        occluder: Option<&wgpu::Texture>,
        hold: u32,
    ) {
        let queue = Queue { each: 0, hold };
        let view = self.view(ctx, sum, (camera, light), (0, 0), queue);
        self.lay_part(ctx, sum, (&view, camera), &sum.queue, occluder);
    }

    #[must_use]
    pub fn resolve(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        base: &wgpu::Texture,
        depth: Option<(&wgpu::Texture, Option<&wgpu::Texture>)>,
    ) -> Option<wgpu::Texture> {
        if ctx.working() != self.format || base.width() != sum.w || base.height() != sum.h {
            return None;
        }
        let (w, h) = (sum.w, sum.h);
        let view = self.view(ctx, sum, (camera, light), (0, 0), Queue::default());
        let out = work_texture(ctx, w, h, "fx-phys-draw");
        let out_view = out.create_view(&Default::default());
        let base_view = base.create_view(&Default::default());
        let (depth, occluder) = depth.unwrap_or((&self.blank, None));
        let depth_view = depth.create_view(&Default::default());
        let occluder = occluder.unwrap_or(base).create_view(&Default::default());
        let glow = light.glow.shows(camera.depth);
        let glow = glow.then(|| self.glow.lit(ctx, sum, &view, &light.glow));
        let glow_view = glow.as_ref().map(|t| t.create_view(&Default::default()));
        let mut entries = vec![
            bind(20, sum.buffer.as_entire_binding()),
            bind(10, view.as_entire_binding()),
            bind(12, wgpu::BindingResource::TextureView(&out_view)),
            bind(17, wgpu::BindingResource::TextureView(&base_view)),
            bind(18, wgpu::BindingResource::TextureView(&occluder)),
            bind(19, wgpu::BindingResource::TextureView(&depth_view)),
        ];
        let (layout, pipe) = if let Some(wide) = &glow_view {
            entries.push(bind(23, wgpu::BindingResource::TextureView(wide)));
            entries.push(bind(24, wgpu::BindingResource::Sampler(&self.glow.smooth)));
            &self.glow.finish
        } else {
            &self.resolve
        };
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-resolve"),
            layout,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-phys-resolve");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-resolve"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        drop(pass);
        drop(enc);
        if let Some(done) = glow {
            ctx.recycle(done);
        }
        Some(out)
    }

    #[must_use]
    pub fn draw(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        jobs: &wgpu::Buffer,
        count: u32,
    ) -> Option<wgpu::Texture> {
        if ctx.working() != self.format {
            return None;
        }
        self.begin(ctx, sum);
        self.lay(ctx, sum, camera, light, jobs, count);
        let clear = super::new_work_texture(ctx, sum.w, sum.h, "fx-phys-clear");
        let out = self.resolve(ctx, sum, camera, light, &clear, None);
        ctx.recycle(clear);
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn lay_state(
        &self,
        ctx: &GpuContext,
        sum: &LightSum,
        camera: &DrawCamera,
        light: &DrawLight,
        look: &[u8],
        heat: &wgpu::Texture,
        state: &wgpu::Buffer,
        slots: u32,
        pick: StatePick,
        occluder: Option<&wgpu::Texture>,
        lit: &wgpu::Buffer,
    ) {
        let look = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-look"),
                contents: look,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let heat_view = heat.create_view(&Default::default());
        let mut first = 0;
        while first < slots {
            let part = (slots - first).min(QUEUE_JOBS);
            let picked = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-phys-pick"),
                    contents: bytemuck::bytes_of(&StatePick {
                        first,
                        count: part,
                        ..pick
                    }),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-phys-state"),
                layout: &self.state.0,
                entries: &[
                    bind(8, sum.queue.as_entire_binding()),
                    bind(13, state.as_entire_binding()),
                    bind(14, look.as_entire_binding()),
                    bind(15, wgpu::BindingResource::TextureView(&heat_view)),
                    bind(16, picked.as_entire_binding()),
                    bind(29, lit.as_entire_binding()),
                ],
            });
            {
                let mut enc = ctx.encoder("fx-phys-state");
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fx-phys-state"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.state.1);
                pass.set_bind_group(0, &group, &[]);
                let (x, y) = spread(part.div_ceil(LANES));
                pass.dispatch_workgroups(x, y, 1);
            }
            let view = self.view(ctx, sum, (camera, light), (0, part), Queue::default());
            self.lay_part(ctx, sum, (&view, camera), &sum.queue, occluder);
            first += part;
            if first < slots {
                ctx.flush();
            }
        }
    }
}
