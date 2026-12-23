//! GPU frame synthesis (docs/impl/optical-flow.md §3) — the other half of the
//! fast path.
//!
//! In plain terms: `gpu.rs` works out *how everything moved*; this takes that
//! answer and paints the in-between frame with it. Both endpoints get dragged
//! along their motion to where they would be at the requested moment, then
//! blended, with pixels that only exist in one of the two frames taken from
//! that one alone.
//!
//! It is deliberately not held to the bit-parity `gpu.rs` is. docs/08 §3.1 pins
//! the contract as "vector-field tolerance, then bit-tolerant synthesis": the
//! field is the measurement, and this is a resample of it. That latitude is
//! what lets the flow stay at its working resolution here rather than being
//! upsampled to frame size first — which on the CPU path was most of the cost,
//! and bought nothing, since a bilinear read of a bilinearly-upsampled field is
//! a bilinear read of the field.

use crate::steady::CardPair;
use crate::{FlowField, FlowSettings};
use lumit_gpu::GpuContext;

use crate::gpu::FlowError;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SynthParams {
    w: u32,
    h: u32,
    fw: u32,
    fh: u32,
    phi: f32,
    occ_mode: u32,
    fallback: u32,
    hud_on: u32,
}

/// Buffers for one frame/field size, kept between calls.
///
/// A 1080p synthesis allocates about 100 MB across seven buffers; doing that per
/// frame costs more than the compute does. Sizes only change when the source or
/// the flow resolution does, so the set is rebuilt then and reused otherwise.
struct Buffers {
    size: (usize, usize, Samples),
    fa: wgpu::Buffer,
    fb: wgpu::Buffer,
    out: wgpu::Buffer,
    staging: wgpu::Buffer,
    _held: Option<lumit_budget::Reservation>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Samples {
    Byte,
    Wide,
    Float,
}

impl Samples {
    fn bytes_per_px(self) -> usize {
        match self {
            Samples::Byte => 4,
            Samples::Wide => 8,
            Samples::Float => 16,
        }
    }
}

#[derive(Clone, Copy)]
enum Frames {
    Buffers(Samples),
    Pictures(wgpu::TextureFormat),
}

struct Masks {
    size: (usize, usize),
    params: wgpu::Buffer,
    aux: wgpu::Buffer,
    aux2: wgpu::Buffer,
    _held: Option<lumit_budget::Reservation>,
}

struct Kernels {
    layout: wgpu::BindGroupLayout,
    prep: wgpu::ComputePipeline,
    hud: wgpu::ComputePipeline,
    post: wgpu::ComputePipeline,
    blend: wgpu::ComputePipeline,
}

pub struct GpuSynth {
    ctx: GpuContext,
    kernels: [std::cell::OnceCell<Kernels>; 4],
    buffers: std::cell::RefCell<Option<Buffers>>,
    masks: std::cell::RefCell<Option<Masks>>,
    pub(crate) stop: Option<fn() -> bool>,
    pub(crate) may_yield: bool,
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn picture_format(ctx: &GpuContext) -> wgpu::TextureFormat {
    if ctx
        .device
        .features()
        .contains(wgpu::Features::FLOAT32_FILTERABLE)
    {
        wgpu::TextureFormat::Rgba32Float
    } else {
        lumit_gpu::WORKING_FORMAT
    }
}

impl Kernels {
    fn new(ctx: &GpuContext, from: Frames) -> Self {
        let frames = match from {
            Frames::Buffers(Samples::Byte) => include_str!("synth_bytes.wgsl").to_owned(),
            Frames::Buffers(Samples::Wide) => include_str!("synth_wide.wgsl").to_owned(),
            Frames::Buffers(Samples::Float) => include_str!("synth_floats.wgsl").to_owned(),
            Frames::Pictures(wgpu::TextureFormat::Rgba32Float) => {
                include_str!("synth_pictures.wgsl").replace("rgba16float", "rgba32float")
            }
            Frames::Pictures(_) => include_str!("synth_pictures.wgsl").to_owned(),
        };
        let shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("flow-synth"),
                source: wgpu::ShaderSource::Wgsl((frames + include_str!("synth.wgsl")).into()),
            });
        let frame = |binding| match from {
            Frames::Buffers(_) => storage_entry(binding, true),
            Frames::Pictures(_) => wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        };
        let painted = match from {
            Frames::Buffers(_) => storage_entry(7, false),
            Frames::Pictures(format) => wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
        };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("flow-synth"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    frame(1),
                    frame(2),
                    storage_entry(3, true),
                    storage_entry(4, true),
                    storage_entry(5, false),
                    storage_entry(6, false),
                    painted,
                ],
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("flow-synth"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let make = |entry: &str| {
            ctx.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: ctx.pipeline_cache(),
                })
        };
        Kernels {
            prep: make("syn_prep"),
            hud: make("syn_hud"),
            post: make("syn_post"),
            blend: make("syn_blend"),
            layout,
        }
    }
}

impl GpuSynth {
    pub(crate) fn let_go(&self) {
        self.buffers.replace(None);
        self.masks.replace(None);
    }

    pub fn new(ctx: &GpuContext) -> Result<Self, FlowError> {
        // Its answer is read back in place, which the browser build can't
        // wait for, so there the processor does this.
        lumit_gpu::device::wait_here().map_err(|e| FlowError::Readback(e.to_string()))?;
        let ctx = GpuContext::sharing(ctx);
        let synth = GpuSynth {
            ctx,
            kernels: Default::default(),
            buffers: std::cell::RefCell::new(None),
            masks: std::cell::RefCell::new(None),
            stop: None,
            may_yield: false,
        };
        let _ = synth.kernels(Frames::Buffers(Samples::Byte))?;
        Ok(synth)
    }

    fn kernels(&self, from: Frames) -> Result<&Kernels, FlowError> {
        let slot = match from {
            Frames::Buffers(Samples::Byte) => &self.kernels[0],
            Frames::Buffers(Samples::Wide) => &self.kernels[1],
            Frames::Buffers(Samples::Float) => &self.kernels[2],
            Frames::Pictures(_) => &self.kernels[3],
        };
        if slot.get().is_none() {
            self.ctx
                .device
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let made = Kernels::new(&self.ctx, from);
            if let Some(e) = pollster::block_on(self.ctx.device.pop_error_scope()) {
                return Err(FlowError::Pipeline(e.to_string()));
            }
            let _ = slot.set(made);
        }
        slot.get()
            .ok_or_else(|| FlowError::Pipeline("synth kernels missing".into()))
    }

    fn buffer(&self, label: &str, bytes: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.max(16) as u64,
            usage,
            mapped_at_creation: false,
        })
    }

    fn room(&self, bytes: usize) -> Result<Option<lumit_budget::Reservation>, FlowError> {
        self.ctx
            .reserve_waiting(bytes as u64, self.stop, self.may_yield)
            .map_err(|_| FlowError::NoRoom)
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        kernels: &Kernels,
        frames: [wgpu::BindingResource<'_>; 3],
        (w, h): (usize, usize),
        pair: &CardPair,
        phi: f32,
        set: &FlowSettings,
    ) -> Result<(), FlowError> {
        let (fw, fh) = (pair.w, pair.h);
        let n = fw * fh;
        let mut slot = self.masks.borrow_mut();
        if slot.as_ref().is_none_or(|m| m.size != (fw, fh)) {
            *slot = None;
            let held = self.room(n * 32)?;
            let storage = wgpu::BufferUsages::STORAGE;
            *slot = Some(Masks {
                size: (fw, fh),
                params: self.buffer(
                    "synth-params",
                    std::mem::size_of::<SynthParams>(),
                    wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                ),
                aux: self.buffer("synth-aux", n * 16, storage),
                aux2: self.buffer("synth-aux2", n * 16, storage),
                _held: held,
            });
        }
        let Some(masks) = slot.as_ref() else {
            return Err(FlowError::Pipeline("synth masks missing".into()));
        };
        let params = SynthParams {
            w: w as u32,
            h: h as u32,
            fw: fw as u32,
            fh: fh as u32,
            phi,
            occ_mode: match set.occlusion {
                crate::OcclusionMode::VisibleOnly => 0,
                crate::OcclusionMode::Blend => 1,
            },
            fallback: match set.fallback {
                crate::Fallback::Blend => 0,
                crate::Fallback::Nearest => 1,
            },
            hud_on: u32::from(set.hud_guard),
        };
        self.ctx
            .queue
            .write_buffer(&masks.params, 0, bytemuck::bytes_of(&params));
        let [a, b, out] = frames;
        let resources = [
            masks.params.as_entire_binding(),
            a,
            b,
            pair.fwd.as_entire_binding(),
            pair.bwd.as_entire_binding(),
            masks.aux.as_entire_binding(),
            masks.aux2.as_entire_binding(),
            out,
        ];
        let entries: Vec<_> = (0..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let bind = self
            .ctx
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("flow-synth"),
                layout: &kernels.layout,
                entries: &entries,
            });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("flow-synth"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &bind, &[]);
        for (pipeline, w, h) in [
            (&kernels.prep, fw, fh),
            (&kernels.hud, fw, fh),
            (&kernels.post, fw, fh),
            (&kernels.blend, w, h),
        ] {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(w.div_ceil(8) as u32, h.div_ceil(8) as u32, 1);
        }
        Ok(())
    }

    pub fn paint_pictures(
        &self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        pair: &CardPair,
        phi: f32,
        set: &FlowSettings,
    ) -> Result<wgpu::Texture, FlowError> {
        if a.size() != b.size() || pair.bytes() == 0 {
            return Err(FlowError::DimensionMismatch);
        }
        let format = picture_format(&self.ctx);
        let kernels = self.kernels(Frames::Pictures(format))?;
        let out = self.ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("flow-painted"),
            size: a.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let views = [a, b, &out].map(|t| t.create_view(&Default::default()));
        let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
        self.record(
            &mut encoder,
            kernels,
            views.each_ref().map(wgpu::BindingResource::TextureView),
            (a.width() as usize, a.height() as usize),
            pair,
            phi,
            set,
        )?;
        self.ctx.submit([encoder.finish()]);
        Ok(out)
    }

    /// Synthesise the frame at `phi` between RGBA8 frames `a` and `b`, from
    /// flow fields measured at their own (possibly reduced) resolution and
    /// steadied, so every vector in them is one to follow.
    ///
    /// Errors never fault — the caller falls back to the CPU oracle.
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize(
        &self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        fwd: &FlowField,
        bwd: &FlowField,
        phi: f32,
        set: &FlowSettings,
    ) -> Result<Vec<u8>, FlowError> {
        if fwd.w != bwd.w || fwd.h != bwd.h || fwd.u.is_empty() {
            return Err(FlowError::DimensionMismatch);
        }
        let pair = CardPair::new(&self.ctx, fwd.w, fwd.h);
        let size = wgpu::BufferSize::new((fwd.u.len() * 8) as u64);
        for (f, buf) in [(fwd, &pair.fwd), (bwd, &pair.bwd)] {
            let mut dest = size
                .and_then(|size| self.ctx.queue.write_buffer_with(buf, 0, size))
                .ok_or_else(|| FlowError::Pipeline("synth field upload".into()))?;
            for (i, pixel) in dest.chunks_exact_mut(8).enumerate() {
                pixel.copy_from_slice(bytemuck::bytes_of(&[f.u[i], f.v[i]]));
            }
        }
        self.paint(a, b, w, h, Samples::Byte, &pair, phi, set)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        samples: Samples,
        pair: &CardPair,
        phi: f32,
        set: &FlowSettings,
    ) -> Result<Vec<u8>, FlowError> {
        let n = w * h * samples.bytes_per_px();
        if a.len() < n || b.len() != a.len() || n == 0 || pair.bytes() == 0 {
            return Err(FlowError::DimensionMismatch);
        }
        let mut slot = self.buffers.borrow_mut();
        if slot.as_ref().is_none_or(|b| b.size != (w, h, samples)) {
            *slot = None;
            let held = self.room(n * 4)?;
            let (storage, to, from) = (
                wgpu::BufferUsages::STORAGE,
                wgpu::BufferUsages::COPY_DST,
                wgpu::BufferUsages::COPY_SRC,
            );
            *slot = Some(Buffers {
                size: (w, h, samples),
                fa: self.buffer("synth-a", n, storage | to),
                fb: self.buffer("synth-b", n, storage | to),
                out: self.buffer("synth-out", n, storage | from),
                staging: self.buffer("synth-staging", n, to | wgpu::BufferUsages::MAP_READ),
                _held: held,
            });
        }
        let Some(bufs) = slot.as_ref() else {
            return Err(FlowError::Pipeline("synth buffers missing".into()));
        };
        self.ctx.queue.write_buffer(&bufs.fa, 0, &a[..n]);
        self.ctx.queue.write_buffer(&bufs.fb, 0, &b[..n]);
        let mut enc = self.ctx.device.create_command_encoder(&Default::default());
        self.record(
            &mut enc,
            self.kernels(Frames::Buffers(samples))?,
            [&bufs.fa, &bufs.fb, &bufs.out].map(|b| b.as_entire_binding()),
            (w, h),
            pair,
            phi,
            set,
        )?;
        enc.copy_buffer_to_buffer(&bufs.out, 0, &bufs.staging, 0, n as u64);
        self.ctx.queue.submit([enc.finish()]);

        let slice = bufs.staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.ctx.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| FlowError::Readback(e.to_string()))?
            .map_err(|e| FlowError::Readback(e.to_string()))?;
        let data = slice.get_mapped_range();
        let pixels = data.to_vec();
        drop(data);
        bufs.staging.unmap();
        Ok(pixels)
    }
}
