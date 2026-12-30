use lumit_gpu::fx::timewarp::IN_BETWEEN;
use lumit_gpu::own_shader::OwnShaders;
use lumit_gpu::GpuContext;
use wgpu::util::DeviceExt;

use crate::gpu::FlowError;
use crate::{Fallback, FlowEngine, FlowSettings, OcclusionMode};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Depth {
    Eight,
    Sixteen,
    Float,
}

impl Depth {
    fn words(self) -> u32 {
        match self {
            Depth::Eight => 1,
            Depth::Sixteen => 2,
            Depth::Float => 4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Missed {
    NoRoom,
    NoCard,
}

pub struct Pair {
    size: (u32, u32),
    depth: Depth,
    frames: [wgpu::Buffer; 2],
    motion: Motion,
    _held: Option<lumit_budget::Reservation>,
}

#[derive(Clone)]
struct Motion {
    both: wgpu::Texture,
    masks: wgpu::Buffer,
}

impl Motion {
    fn bytes(&self) -> u64 {
        u64::from(self.both.width()) * u64::from(self.both.height()) * 20
    }
}

type Seen = ([u128; 2], (u32, u32), wgpu::TextureFormat, FlowSettings);

const SEEN: usize = 2;

const SEEN_SHARE: u64 = 8;

struct Kept<T>(Vec<(Seen, T, lumit_budget::Reservation)>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Clone> Kept<T> {
    fn find(&self, seen: Option<Seen>) -> Option<T> {
        let held = self.0.iter().find(|s| Some(s.0) == seen);
        held.map(|s| s.1.clone())
    }

    fn keep(&mut self, ctx: &GpuContext, seen: Seen, made: &T, bytes: u64) {
        let most = ctx.ledger().budget(lumit_budget::Tier::Vram) / SEEN_SHARE;
        if ctx.vram_pressure().should_trim() || bytes > most {
            return;
        }
        let used = |kept: &Self| kept.0.iter().map(|s| s.2.bytes()).sum::<u64>();
        while !self.0.is_empty() && (self.0.len() >= SEEN || used(self) + bytes > most) {
            self.0.remove(0);
        }
        if let Some(held) = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes) {
            self.0.push((seen, made.clone(), held));
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    fw: u32,
    fh: u32,
    phi: f32,
    occ_mode: u32,
    fallback: u32,
    hud_on: u32,
    words: u32,
    pad: [u32; 3],
}

struct Kernels {
    layout: wgpu::BindGroupLayout,
    prep: wgpu::ComputePipeline,
    hud: wgpu::ComputePipeline,
    post: wgpu::ComputePipeline,
    blend: wgpu::ComputePipeline,
}

struct Canvas {
    bytes: u64,
    out: wgpu::Buffer,
    staging: wgpu::Buffer,
    _held: Option<lumit_budget::Reservation>,
}

struct Room {
    size: (u32, u32),
    frames: [wgpu::Buffer; 2],
    out: wgpu::Buffer,
    _held: Option<lumit_budget::Reservation>,
}

pub(crate) fn warm(ctx: &GpuContext) {
    drop(Kernels::build(ctx, FRAMES, buffer(READ), buffer(WRITE)));
}

const ROW: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT / 4;

#[derive(Default)]
pub(crate) struct Between {
    frames: Option<Kernels>,
    pictures: Option<(wgpu::TextureFormat, Kernels)>,
    canvas: Option<Canvas>,
    room: Option<Room>,
    seen: Kept<Motion>,
    settled: Kept<(wgpu::Texture, wgpu::Texture)>,
}

impl Between {
    pub(crate) fn let_go(&mut self) {
        self.canvas = None;
        self.room = None;
        self.seen.0.clear();
        self.settled.0.clear();
    }
}

const CORE: &str = include_str!("between.wgsl");
const FRAMES: &str = include_str!("between_frames.wgsl");
const PICTURES: &str = include_str!("between_pictures.wgsl");

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn buffer(ty: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

const READ: wgpu::BufferBindingType = wgpu::BufferBindingType::Storage { read_only: true };
const WRITE: wgpu::BufferBindingType = wgpu::BufferBindingType::Storage { read_only: false };
const PICTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: false },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

fn format_name(format: wgpu::TextureFormat) -> Option<&'static str> {
    match format {
        wgpu::TextureFormat::Rgba8Unorm => Some("rgba8unorm"),
        wgpu::TextureFormat::Rgba16Float => Some("rgba16float"),
        wgpu::TextureFormat::Rgba32Float => Some("rgba32float"),
        _ => None,
    }
}

impl Kernels {
    fn new(ctx: &GpuContext, picture: Option<wgpu::TextureFormat>) -> Result<Self, FlowError> {
        let unpainted = || FlowError::Pipeline("no such working format".into());
        let (front, source, answer) = match picture {
            None => (FRAMES.to_owned(), buffer(READ), buffer(WRITE)),
            Some(format) => {
                let name = format_name(format).ok_or_else(unpainted)?;
                let answer = wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                };
                (PICTURES.replace("rgba16float", name), PICTURE, answer)
            }
        };
        ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let made = Self::build(ctx, &front, source, answer);
        match pollster::block_on(ctx.device.pop_error_scope()) {
            Some(e) => Err(FlowError::Pipeline(e.to_string())),
            None => Ok(made),
        }
    }

    fn build(
        ctx: &GpuContext,
        front: &str,
        source: wgpu::BindingType,
        answer: wgpu::BindingType,
    ) -> Self {
        let device = &ctx.device;
        let shader = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("flow-between"),
            source: wgpu::ShaderSource::Wgsl(format!("{front}\n{CORE}\n{IN_BETWEEN}").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flow-between"),
            entries: &[
                entry(0, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, source),
                entry(2, source),
                entry(3, PICTURE),
                entry(4, buffer(WRITE)),
                entry(5, buffer(WRITE)),
                entry(6, answer),
            ],
        });
        let pipelines = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flow-between"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let [prep, hud, post, blend] = lumit_gpu::compiling::kernels(
            ctx,
            &Default::default(),
            ["syn_prep", "syn_hud", "syn_post", "syn_blend"].map(|n| (n, &shader, &pipelines)),
        );
        Self {
            prep,
            hud,
            post,
            blend,
            layout,
        }
    }

    fn bind(
        &self,
        ctx: &GpuContext,
        params: &Params,
        [a, b, answer]: [wgpu::BindingResource<'_>; 3],
        motion: &Motion,
        rough: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let uniform = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("flow-between-params"),
                contents: bytemuck::bytes_of(params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let both = motion.both.create_view(&Default::default());
        let resources = [
            uniform.as_entire_binding(),
            a,
            b,
            wgpu::BindingResource::TextureView(&both),
            rough.as_entire_binding(),
            motion.masks.as_entire_binding(),
            answer,
        ];
        let entries: Vec<_> = (0u32..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("flow-between"),
            layout: &self.layout,
            entries: &entries,
        })
    }

    fn mask(&self, pass: &mut wgpu::ComputePass<'_>, bind: &wgpu::BindGroup, over: (u32, u32)) {
        pass.set_bind_group(0, bind, &[]);
        for step in [&self.prep, &self.hud, &self.post] {
            pass.set_pipeline(step);
            pass.dispatch_workgroups(over.0.div_ceil(8), over.1.div_ceil(8), 1);
        }
    }

    fn paint(&self, pass: &mut wgpu::ComputePass<'_>, bind: &wgpu::BindGroup, over: (u32, u32)) {
        pass.set_bind_group(0, bind, &[]);
        pass.set_pipeline(&self.blend);
        pass.dispatch_workgroups(over.0.div_ceil(8), over.1.div_ceil(8), 1);
    }
}

fn params(
    size: (u32, u32),
    both: &wgpu::Texture,
    words: u32,
    phi: f32,
    set: &FlowSettings,
) -> Params {
    Params {
        w: size.0,
        h: size.1,
        fw: both.width(),
        fh: both.height(),
        phi,
        occ_mode: match set.occlusion {
            OcclusionMode::VisibleOnly => 0,
            OcclusionMode::Blend => 1,
        },
        fallback: match set.fallback {
            Fallback::Blend => 0,
            Fallback::Nearest => 1,
        },
        hud_on: u32::from(set.hud_guard),
        words,
        pad: [0; 3],
    }
}

fn pass<'e>(encoder: &'e mut wgpu::CommandEncoder) -> wgpu::ComputePass<'e> {
    encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("flow-between"),
        timestamp_writes: None,
    })
}

fn storage(ctx: &GpuContext, label: &str, size: u64, more: wgpu::BufferUsages) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::STORAGE | more,
        mapped_at_creation: false,
    })
}

fn kept(ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("flow-between-motion"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn masks(ctx: &GpuContext, both: &wgpu::Texture) -> wgpu::Buffer {
    let size = u64::from(both.width()) * u64::from(both.height()) * 4;
    storage(ctx, "flow-between-masks", size, wgpu::BufferUsages::empty())
}

impl Pair {
    #[must_use]
    pub fn bytes(&self) -> u64 {
        pair_bytes(self.size, self.depth, &self.motion.both)
    }
}

fn frame_bytes((w, h): (u32, u32), depth: Depth) -> u64 {
    u64::from(w) * u64::from(h) * u64::from(depth.words()) * 4
}

fn pair_bytes(size: (u32, u32), depth: Depth, both: &wgpu::Texture) -> u64 {
    frame_bytes(size, depth) * 2 + u64::from(both.width()) * u64::from(both.height()) * 20
}

impl FlowEngine {
    pub fn pair_of_frames(
        &mut self,
        a: &[u8],
        b: &[u8],
        (w, h): (usize, usize),
        depth: Depth,
        set: &FlowSettings,
    ) -> Result<Pair, Missed> {
        let made = match self.gpu.as_mut() {
            None => return Err(Missed::NoCard),
            Some(gpu) => gpu.pair_of_frames(&mut self.between, [a, b], (w, h), depth, set),
        };
        self.or_missed(made)
    }

    pub fn paint(&mut self, pair: &Pair, phi: f32, set: &FlowSettings) -> Result<Vec<u8>, Missed> {
        let made = match self.gpu.as_ref() {
            None => return Err(Missed::NoCard),
            Some(gpu) => gpu.paint(&mut self.between, pair, phi, set),
        };
        self.or_missed(made)
    }

    pub fn between_pictures(
        &mut self,
        ctx: &GpuContext,
        (a, b): (&wgpu::Texture, &wgpu::Texture),
        names: Option<[u128; 2]>,
        phi: f32,
        set: &FlowSettings,
    ) -> Option<wgpu::Texture> {
        let made =
            self.gpu
                .as_mut()?
                .between_pictures(ctx, &mut self.between, ([a, b], names), phi, set);
        self.or_starved(ctx, made)
    }

    pub fn settled_between(
        &mut self,
        ctx: &GpuContext,
        (a, b): (&wgpu::Texture, &wgpu::Texture),
        names: Option<[u128; 2]>,
        set: &FlowSettings,
    ) -> Option<(wgpu::Texture, wgpu::Texture)> {
        let seen = names.map(|n| (n, (a.width(), a.height()), a.format(), *set));
        if let Some(held) = self.between.settled.find(seen) {
            return Some(held);
        }
        let made = self.settled_textures(ctx, a, b, set)?;
        if let Some(seen) = seen {
            let one =
                |t: &wgpu::Texture| lumit_gpu::texture_bytes(t.format(), t.width(), t.height());
            let bytes = one(&made.0) + one(&made.1);
            self.between.settled.keep(ctx, seen, &made, bytes);
        }
        Some(made)
    }

    #[must_use]
    pub fn takes_video(width: u32) -> bool {
        width > 0 && width.is_multiple_of(ROW)
    }

    pub fn between_video(
        &mut self,
        ctx: &GpuContext,
        frames: [&wgpu::Texture; 2],
        names: [u128; 2],
        phi: f32,
        set: &FlowSettings,
    ) -> Option<wgpu::Texture> {
        let made =
            self.gpu
                .as_mut()?
                .between_video(ctx, &mut self.between, (frames, names), phi, set);
        self.or_starved(ctx, made)
    }

    pub(crate) fn or_starved<T>(
        &mut self,
        ctx: &GpuContext,
        made: Result<T, FlowError>,
    ) -> Option<T> {
        if matches!(made, Err(FlowError::Refused)) {
            ctx.starve();
        }
        self.or_missed(made).ok()
    }

    pub(crate) fn or_missed<T>(&mut self, made: Result<T, FlowError>) -> Result<T, Missed> {
        made.map_err(|e| match e {
            FlowError::NoRoom => Missed::NoRoom,
            FlowError::DimensionMismatch | FlowError::Refused => Missed::NoCard,
            _ => {
                self.gpu = None;
                Missed::NoCard
            }
        })
    }
}

impl crate::gpu::GpuFlow {
    fn pair_of_frames(
        &mut self,
        between: &mut Between,
        frames: [&[u8]; 2],
        (w, h): (usize, usize),
        depth: Depth,
        set: &FlowSettings,
    ) -> Result<Pair, FlowError> {
        let bytes = w * h * depth.words() as usize * 4;
        let limits = self.ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        if bytes as u64 > most || frames.iter().any(|f| f.len() < bytes) {
            return Err(FlowError::DimensionMismatch);
        }
        let Some(at) = self.plan_of((w, h), set)? else {
            return Err(FlowError::DimensionMismatch);
        };
        let held = self.reserve((bytes * 2 + at.0 * at.1 * 20) as u64)?;
        let ctx = &self.ctx;
        for scope in [
            wgpu::ErrorFilter::OutOfMemory,
            wgpu::ErrorFilter::Validation,
        ] {
            ctx.device.push_error_scope(scope);
        }
        let frames = frames.map(|px| {
            let buf = storage(
                ctx,
                "flow-between-frame",
                bytes as u64,
                wgpu::BufferUsages::COPY_DST,
            );
            if let Some(px) = px.get(..bytes) {
                ctx.queue.write_buffer(&buf, 0, px);
            }
            buf
        });
        let made = self.settle_frames(between, &frames, ((w, h), at), depth, set);
        let faults = [(); 2].map(|()| pollster::block_on(ctx.device.pop_error_scope()));
        crate::gpu::refused(faults)?;
        Ok(Pair {
            size: (w as u32, h as u32),
            depth,
            frames,
            motion: made?,
            _held: held,
        })
    }

    fn settle_frames(
        &self,
        between: &mut Between,
        frames: &[wgpu::Buffer; 2],
        ((w, h), at): ((usize, usize), (usize, usize)),
        depth: Depth,
        set: &FlowSettings,
    ) -> Result<Motion, FlowError> {
        let ctx = &self.ctx;
        let both = kept(ctx, at.0 as u32, at.1 as u32);
        let settling = self.settling(ctx, &both)?;
        let motion = Motion {
            masks: masks(ctx, &both),
            both,
        };
        let kernels = match between.frames.take() {
            Some(kernels) => kernels,
            None => Kernels::new(ctx, None)?,
        };
        let kernels = between.frames.insert(kernels);
        let words = depth.words();
        let params = params((w as u32, h as u32), &motion.both, words, 0.0, set);
        let [a, b] = frames;
        let (pipelines, plan) = self.card()?;
        let bind = kernels.bind(
            ctx,
            &params,
            [
                a.as_entire_binding(),
                b.as_entire_binding(),
                pipelines.spare().as_entire_binding(),
            ],
            &motion,
            plan.rough(),
        );
        let lumas = self.frame_lumas(frames, (w, h), at, words)?;
        let mut encoder = ctx.encoder("flow-between");
        self.record_frame_lumas(&mut encoder, &lumas, at);
        self.record_solve(&mut encoder);
        self.record_settling(&mut encoder, settling);
        kernels.mask(&mut pass(&mut encoder), &bind, (params.fw, params.fh));
        drop(encoder);
        Ok(motion)
    }

    fn paint(
        &self,
        between: &mut Between,
        pair: &Pair,
        phi: f32,
        set: &FlowSettings,
    ) -> Result<Vec<u8>, FlowError> {
        let ctx = &self.ctx;
        let words = pair.depth.words();
        let bytes = frame_bytes(pair.size, pair.depth);
        if between.canvas.as_ref().is_none_or(|c| c.bytes != bytes) {
            between.canvas = None;
            let held = self.reserve(bytes * 2)?;
            between.canvas = Some(crate::gpu::watched(ctx, || Canvas {
                bytes,
                out: storage(ctx, "flow-between-out", bytes, wgpu::BufferUsages::COPY_SRC),
                staging: ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("flow-between-staging"),
                    size: bytes,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                _held: held,
            })?);
        }
        let (Some(kernels), Some(canvas)) = (between.frames.as_ref(), between.canvas.as_ref())
        else {
            return Err(FlowError::Pipeline("nothing to paint with".into()));
        };
        let params = params(pair.size, &pair.motion.both, words, phi, set);
        let [a, b] = &pair.frames;
        let bind = kernels.bind(
            ctx,
            &params,
            [
                a.as_entire_binding(),
                b.as_entire_binding(),
                canvas.out.as_entire_binding(),
            ],
            &pair.motion,
            self.spare(),
        );
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("flow-between"),
            });
        kernels.paint(&mut pass(&mut encoder), &bind, pair.size);
        encoder.copy_buffer_to_buffer(&canvas.out, 0, &canvas.staging, 0, bytes);
        let submitted = ctx.queue.submit([encoder.finish()]);
        let slice = canvas.staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device
            .poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
        rx.recv()
            .map_err(|e| FlowError::Readback(e.to_string()))?
            .map_err(|e| FlowError::Readback(e.to_string()))?;
        ctx.readable()
            .map_err(|e| FlowError::Readback(e.to_string()))?;
        let pixels = slice.get_mapped_range().to_vec();
        canvas.staging.unmap();
        Ok(pixels)
    }

    fn between_pictures(
        &mut self,
        ctx: &GpuContext,
        between: &mut Between,
        ([a, b], names): ([&wgpu::Texture; 2], Option<[u128; 2]>),
        phi: f32,
        set: &FlowSettings,
    ) -> Result<wgpu::Texture, FlowError> {
        let Some(at) = self.plan_for(a, b, set)? else {
            return Err(FlowError::DimensionMismatch);
        };
        let size = (a.width(), a.height());
        let kernels = match between.pictures.take() {
            Some((format, kernels)) if format == ctx.working() => kernels,
            _ => Kernels::new(ctx, Some(ctx.working()))?,
        };
        let (_, kernels) = between.pictures.insert((ctx.working(), kernels));
        let seen = names.map(|n| (n, size, a.format(), *set));
        let held = between.seen.find(seen);
        let measure = held.is_none();
        let motion = held.unwrap_or_else(|| {
            let both = lumit_gpu::fx::common::flow_texture(ctx, at.0 as u32, at.1 as u32);
            Motion {
                masks: masks(ctx, &both),
                both,
            }
        });
        let out = lumit_gpu::fx::common::work_picture(ctx, size.0, size.1);
        let [va, vb, vo] = [a, b, &out].map(|t| t.create_view(&Default::default()));
        let params = params(size, &motion.both, 0, phi, set);
        let view = wgpu::BindingResource::TextureView;
        let bind = kernels.bind(
            ctx,
            &params,
            [view(&va), view(&vb), view(&vo)],
            &motion,
            self.card()?.1.rough(),
        );
        let measuring = match measure {
            true => Some((
                self.luma_binds(a, b, at)?,
                self.settling(ctx, &motion.both)?,
            )),
            false => None,
        };
        let mut encoder = ctx.encoder("flow-between");
        if let Some((lumas, settling)) = measuring {
            self.record_luma(&mut encoder, &lumas, at);
            self.record_solve(&mut encoder);
            self.record_settling(&mut encoder, settling);
        }
        {
            let mut pass = pass(&mut encoder);
            if measure {
                kernels.mask(&mut pass, &bind, (params.fw, params.fh));
            }
            kernels.paint(&mut pass, &bind, size);
        }
        drop(encoder);
        ctx.flush_paced();
        if let Some(seen) = seen.filter(|_| measure) {
            between.seen.keep(ctx, seen, &motion, motion.bytes());
        }
        Ok(out)
    }

    fn room(&self, between: &mut Between, size: (u32, u32)) -> Result<(), FlowError> {
        if between.room.as_ref().is_some_and(|r| r.size == size) {
            return Ok(());
        }
        between.room = None;
        let bytes = frame_bytes(size, Depth::Eight);
        let held = self.reserve(bytes * 3)?;
        let ctx = &self.ctx;
        let frame = || {
            storage(
                ctx,
                "flow-between-frame",
                bytes,
                wgpu::BufferUsages::COPY_DST,
            )
        };
        between.room = Some(crate::gpu::watched(ctx, || Room {
            size,
            frames: [frame(), frame()],
            out: storage(ctx, "flow-between-out", bytes, wgpu::BufferUsages::COPY_SRC),
            _held: held,
        })?);
        Ok(())
    }

    fn between_video(
        &mut self,
        ctx: &GpuContext,
        between: &mut Between,
        ([a, b], names): ([&wgpu::Texture; 2], [u128; 2]),
        phi: f32,
        set: &FlowSettings,
    ) -> Result<wgpu::Texture, FlowError> {
        let size = (a.width(), a.height());
        let limits = ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        if size != (b.width(), b.height())
            || [a, b]
                .iter()
                .any(|t| t.format() != wgpu::TextureFormat::Rgba8UnormSrgb)
            || !FlowEngine::takes_video(size.0)
            || frame_bytes(size, Depth::Eight) > most
        {
            return Err(FlowError::DimensionMismatch);
        }
        let whole = (size.0 as usize, size.1 as usize);
        let Some(at) = self.plan_of(whole, set)? else {
            return Err(FlowError::DimensionMismatch);
        };
        self.room(between, size)?;
        let kernels = match between.frames.take() {
            Some(kernels) => kernels,
            None => Kernels::new(ctx, None)?,
        };
        let kernels = between.frames.insert(kernels);
        let Some(room) = between.room.as_ref() else {
            return Err(FlowError::NoRoom);
        };
        let seen = (names, size, a.format(), *set);
        let held = between.seen.find(Some(seen));
        let measure = held.is_none();
        let (params, motion, bind, measuring, out) = crate::gpu::watched(ctx, || {
            let motion = held.unwrap_or_else(|| {
                let both = kept(ctx, at.0 as u32, at.1 as u32);
                Motion {
                    masks: masks(ctx, &both),
                    both,
                }
            });
            let words = Depth::Eight.words();
            let params = params(size, &motion.both, words, phi, set);
            let [fa, fb] = &room.frames;
            let bind = kernels.bind(
                ctx,
                &params,
                [
                    fa.as_entire_binding(),
                    fb.as_entire_binding(),
                    room.out.as_entire_binding(),
                ],
                &motion,
                self.card()?.1.rough(),
            );
            let measuring = match measure {
                true => Some((
                    self.frame_lumas(&room.frames, whole, at, words)?,
                    self.settling(ctx, &motion.both)?,
                )),
                false => None,
            };
            let out = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("flow-between-video"),
                size: a.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: a.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            Ok::<_, FlowError>((params, motion, bind, measuring, out))
        })??;
        let laid = |buffer| wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.0 * 4),
                rows_per_image: None,
            },
        };
        let mut encoder = ctx.encoder("flow-between");
        for (picture, buffer) in [a, b].into_iter().zip(&room.frames) {
            encoder.copy_texture_to_buffer(picture.as_image_copy(), laid(buffer), a.size());
        }
        if let Some((lumas, settling)) = measuring {
            self.record_frame_lumas(&mut encoder, &lumas, at);
            self.record_solve(&mut encoder);
            self.record_settling(&mut encoder, settling);
        }
        {
            let mut pass = pass(&mut encoder);
            if measure {
                kernels.mask(&mut pass, &bind, (params.fw, params.fh));
            }
            kernels.paint(&mut pass, &bind, size);
        }
        encoder.copy_buffer_to_texture(laid(&room.out), out.as_image_copy(), a.size());
        drop(encoder);
        ctx.flush_paced();
        if measure {
            between.seen.keep(ctx, seen, &motion, motion.bytes());
        }
        Ok(out)
    }
}
