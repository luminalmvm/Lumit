//! Denoise's kernels (`fx_denoise*.wgsl`), the GPU half of
//! `lumit_core::fx::denoise`.
//!
//! Kept apart from [`super::FxEngine`] with layouts of their own: a pass reads
//! up to six pictures at once. Built once a device by whoever runs them. Runs
//! on the GPU-submit thread.
//!
//! The working pictures are Y'CbCr with negative chroma, so they are kept in a
//! float format whatever the project's depth: the working one when it is float,
//! half float when it is eight bits. An average too long for one pass is
//! carried to the next in 32-bit float.
//!
//! They are Denoise's own and kept from one frame to the next, charged to the
//! governor while they are and let go when it is short of memory
//! ([`DenoiseKernels::let_go`]), rather than taken from the frame's pool and made
//! again every frame: the frame's pool lets its memory go when the frame
//! ends, and a frame-sized set made again from nothing costs the card a new
//! block of memory nearly every frame. None of them is ever handed to the
//! frame's pool, so no other pass can be drawing in one when the next run
//! takes it.

use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

use super::work_texture;

/// What the passes read: `lumit_core::fx::denoise::DenoiseParams`, number for
/// number (lumit-gpu cannot name lumit-core outside its tests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DenoiseOp {
    pub view: u32,
    pub luma_sigma: f32,
    pub chroma_sigma: f32,
    pub tone: [f32; 3],
    pub luma_bands: [f32; 4],
    pub chroma_bands: [f32; 4],
    pub frames: u32,
    pub t0: f32,
    pub t1: f32,
    pub strength: f32,
    pub luma_amount: f32,
    pub chroma_amount: f32,
    pub band_amounts: [f32; 4],
    pub detail: f32,
    pub sharpen: f32,
    pub grain: f32,
    pub mix: f32,
}

/// One neighbour frame: its picture (premultiplied linear, the size of the
/// frame) and the motion from this frame to it at the size it was measured
/// at, `.xy` the vectors in its own pixels and `.z` the confidence. `None` reads
/// it in place at full confidence, which is Follow motion off.
pub struct Neighbour<'a> {
    pub picture: &'a wgpu::Texture,
    pub field: Option<&'a wgpu::Texture>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    dims: [u32; 4],
    pass: [u32; 4],
    sig: [f32; 4],
    tone: [f32; 4],
    lband: [f32; 4],
    cband: [f32; 4],
    bamt: [f32; 4],
    fin: [f32; 4],
    fin2: [f32; 4],
}

const HAS_FIELD: u32 = 1;
const HAS_MATTE: u32 = 4;
const GOING_ON: u32 = 8;
const NEIGHBOURS_A_PASS: usize = 4;

impl Params {
    fn of(op: &DenoiseOp, w: u32, h: u32) -> Self {
        Self {
            dims: [w, h, 0, 0],
            pass: [0, 0, op.view, 0],
            sig: [op.luma_sigma, op.chroma_sigma, op.t0, op.t1],
            tone: [op.tone[0], op.tone[1], op.tone[2], op.strength],
            lband: op.luma_bands,
            cband: op.chroma_bands,
            bamt: op.band_amounts,
            fin: [op.luma_amount, op.chroma_amount, op.detail, op.sharpen],
            fin2: [op.grain, op.mix, op.frames as f32, 0.0],
        }
    }
}

const OUT_SLOTS: [u32; 3] = [6, 7, 9];
const SQUARES_SLOTS: [u32; 3] = [10, 11, 12];
const SQUARES: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

struct Module {
    layout: wgpu::BindGroupLayout,
    between: wgpu::Sampler,
    pipes: Vec<(&'static str, wgpu::ComputePipeline)>,
}

impl Module {
    fn new(
        ctx: &GpuContext,
        label: &str,
        text: &str,
        outs: &[wgpu::TextureFormat],
        squares: usize,
        entries: &[&'static str],
    ) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}{text}", include_str!("../fx_denoise_common.wgsl")).into(),
            ),
        });
        let texture = |filterable| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let store = |format: &wgpu::TextureFormat| wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: *format,
            view_dimension: wgpu::TextureViewDimension::D2,
        };
        let numbers = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let filtering = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let layout_entries: Vec<wgpu::BindGroupLayoutEntry> = (0..6)
            .map(|slot| (slot, texture(false)))
            .chain(OUT_SLOTS.into_iter().zip(outs.iter().map(store)))
            .chain([(8, numbers), (13, filtering)])
            .chain(
                SQUARES_SLOTS
                    .into_iter()
                    .take(squares)
                    .map(|slot| (slot, texture(true))),
            )
            .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty,
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &layout_entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipes = entries
            .iter()
            .map(|entry| {
                (
                    *entry,
                    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(entry),
                        layout: Some(&pipeline_layout),
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        cache: None,
                    }),
                )
            })
            .collect();
        let between = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            layout,
            between,
            pipes,
        }
    }

    /// Run `entry` over the picture in groups of 8 by 8, reading `inputs`
    /// (unused slots take any picture) and writing `out`.
    fn run(
        &self,
        ctx: &GpuContext,
        entry: &str,
        inputs: [&wgpu::Texture; 6],
        out: &wgpu::Texture,
        params: &Params,
    ) {
        self.run_with(ctx, entry, inputs, &[], &[out], params);
    }

    fn run_with(
        &self,
        ctx: &GpuContext,
        entry: &str,
        inputs: [&wgpu::Texture; 6],
        squares: &[wgpu::Texture],
        outs: &[&wgpu::Texture],
        params: &Params,
    ) {
        use wgpu::util::DeviceExt;
        let Some((_, pipe)) = self.pipes.iter().find(|(e, _)| *e == entry) else {
            return;
        };
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-denoise-params"),
                contents: bytemuck::bytes_of(params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let views: Vec<(u32, wgpu::TextureView)> = (0..)
            .zip(inputs)
            .chain(OUT_SLOTS.into_iter().zip(outs.iter().copied()))
            .chain(SQUARES_SLOTS.into_iter().zip(squares))
            .map(|(slot, t)| (slot, t.create_view(&Default::default())))
            .collect();
        let mut entries: Vec<wgpu::BindGroupEntry<'_>> = views
            .iter()
            .map(|(binding, v)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::TextureView(v),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: 8,
            resource: ubuf.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 13,
            resource: wgpu::BindingResource::Sampler(&self.between),
        });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-denoise-bind"),
            layout: &self.layout,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-denoise-enc");
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(entry),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &bind, &[]);
            let [w, h, ..] = params.dims;
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        drop(enc);
    }
}

pub struct DenoiseKernels {
    mid: Module,
    squares_of_neighbours: Module,
    sum: Module,
    carry: Module,
    squares_of_bands: Module,
    shrink: Module,
    out: Module,
    mid_format: wgpu::TextureFormat,
    /// The working format the last pass writes, which they were built for.
    working: wgpu::TextureFormat,
    /// The working pictures not in use, and what the governor holds for them.
    spare: std::cell::RefCell<Spare>,
}

#[derive(Default)]
struct Spare {
    free: Vec<wgpu::Texture>,
    held: Option<lumit_budget::Reservation>,
}

impl DenoiseKernels {
    pub fn new(ctx: &GpuContext) -> Self {
        let mid_format = match ctx.working() {
            f @ (wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float) => f,
            _ => wgpu::TextureFormat::Rgba16Float,
        };
        let writing = |text: &str, format| match format {
            wgpu::TextureFormat::Rgba32Float => text.replace(
                "var out_mid: texture_storage_2d<rgba16float,",
                "var out_mid: texture_storage_2d<rgba32float,",
            ),
            _ => text.to_owned(),
        };
        let sum = |label, format| {
            let text = writing(include_str!("../fx_denoise_sum.wgsl"), format);
            Module::new(ctx, label, &text, &[format], 2, &["average"])
        };
        let squares = |entry: &'static str, outs: &[wgpu::TextureFormat]| {
            let text = include_str!("../fx_denoise_squares.wgsl");
            Module::new(ctx, "fx-denoise-squares", text, outs, 0, &[entry])
        };
        Self {
            mid: Module::new(
                ctx,
                "fx-denoise",
                &writing(include_str!("../fx_denoise.wgsl"), mid_format),
                &[mid_format],
                0,
                &["prep", "warp", "atrous_h", "atrous_v"],
            ),
            squares_of_neighbours: squares("squares_of_neighbours", &[SQUARES; 2]),
            squares_of_bands: squares("squares_of_bands", &[SQUARES; 3]),
            shrink: Module::new(
                ctx,
                "fx-denoise-shrink",
                &writing(include_str!("../fx_denoise_shrink.wgsl"), mid_format),
                &[mid_format],
                3,
                &["shrink"],
            ),
            sum: sum("fx-denoise-sum", mid_format),
            carry: sum("fx-denoise-carry", wgpu::TextureFormat::Rgba32Float),
            out: Module::new(
                ctx,
                "fx-denoise-finish",
                &super::at_depth(ctx.working(), include_str!("../fx_denoise_finish.wgsl")),
                &[ctx.working()],
                0,
                &["finish"],
            ),
            mid_format,
            working: ctx.working(),
            spare: std::cell::RefCell::default(),
        }
    }

    /// The working format these were built for: a context working in
    /// another needs kernels of its own.
    #[must_use]
    pub fn working(&self) -> wgpu::TextureFormat {
        self.working
    }

    fn mid(&self, ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
        self.picture(ctx, w, h, self.mid_format, "fx-denoise-mid")
    }

    fn squares<const N: usize>(&self, ctx: &GpuContext, w: u32, h: u32) -> [wgpu::Texture; N] {
        std::array::from_fn(|_| self.picture(ctx, w, h, SQUARES, "fx-denoise-squares"))
    }

    /// A picture `format` and `w` by `h`: a spare one, or a new one charged to
    /// the frame like any work texture.
    fn picture(
        &self,
        ctx: &GpuContext,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
        label: &str,
    ) -> wgpu::Texture {
        {
            let mut spare = self.spare.borrow_mut();
            if let Some(i) = spare
                .free
                .iter()
                .position(|t| t.width() == w && t.height() == h && t.format() == format)
            {
                return spare.free.swap_remove(i);
            }
        }
        ctx.charge_vram(crate::texture_bytes(format, w, h));
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: crate::WORK_USAGE,
            view_formats: &[],
        })
    }

    fn done(&self, t: wgpu::Texture) {
        self.spare.borrow_mut().free.push(t);
    }

    /// After a run: keep what it gave back if the governor has room, holding
    /// that much for as long as it is kept, and let it all go if not. A
    /// picture left over from a run at another size goes too.
    fn settle(&self, ctx: &GpuContext, w: u32, h: u32) {
        let mut spare = self.spare.borrow_mut();
        spare.free.retain(|t| t.width() == w && t.height() == h);
        let bytes: u64 = spare
            .free
            .iter()
            .map(|t| crate::texture_bytes(t.format(), t.width(), t.height()))
            .sum();
        spare.held = None;
        let pressed = ctx
            .ledger()
            .pressure(lumit_budget::Tier::Vram)
            .should_trim();
        spare.held = if pressed {
            None
        } else {
            ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes)
        };
        if spare.held.is_none() {
            spare.free.clear();
        }
    }

    /// Under memory pressure: the spare pictures the kept kernels hold go
    /// back to the card, and the governor's hold on them with them. The
    /// kernels themselves stay.
    pub fn let_go(fx: &super::FxEngine) {
        if let Some(kernels) = fx.take_kept::<Self>() {
            {
                let mut spare = kernels.spare.borrow_mut();
                spare.free.clear();
                spare.held = None;
            }
            fx.keep(kernels);
        }
    }

    /// `input` (premultiplied linear, `w` by `h`) denoised, with `neighbours`
    /// averaged in, in the order given. `matte`, the picture's size, scales
    /// the reduction per pixel by its luma.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &self,
        ctx: &GpuContext,
        input: &wgpu::Texture,
        w: u32,
        h: u32,
        neighbours: &[Neighbour<'_>],
        op: &DenoiseOp,
        matte: Option<&wgpu::Texture>,
    ) -> wgpu::Texture {
        let base = Params::of(op, w, h);
        let current = self.mid(ctx, w, h);
        self.mid.run(ctx, "prep", [input; 6], &current, &base);
        let averaged = self.average(ctx, &current, w, h, neighbours, op, &base);
        let average = averaged.as_ref().unwrap_or(&current);
        let mut levels: Vec<wgpu::Texture> = Vec::with_capacity(4);
        for band in 0..4u32 {
            let mut p = base;
            p.pass[0] = 1 << band;
            let above = levels.last().unwrap_or(average);
            let across = self.mid(ctx, w, h);
            self.mid.run(ctx, "atrous_h", [above; 6], &across, &p);
            let below = self.mid(ctx, w, h);
            self.mid.run(ctx, "atrous_v", [&across; 6], &below, &p);
            self.done(across);
            levels.push(below);
        }
        let out = work_texture(ctx, w, h, "fx-denoise-out");
        if let [one, two, three, coarse] = levels.as_slice() {
            let inputs = [average, one, two, three, coarse, &current];
            let squares = self.squares::<3>(ctx, w, h);
            self.squares_of_bands.run_with(
                ctx,
                "squares_of_bands",
                inputs,
                &[],
                &squares.each_ref(),
                &base,
            );
            let details = self.mid(ctx, w, h);
            self.shrink
                .run_with(ctx, "shrink", inputs, &squares, &[&details], &base);
            squares.into_iter().for_each(|t| self.done(t));
            let mut p = base;
            let matte = matte.filter(|m| m.width() == w && m.height() == h);
            if matte.is_some() {
                p.pass[3] = HAS_MATTE;
            }
            self.out.run(
                ctx,
                "finish",
                [
                    input,
                    &current,
                    &details,
                    coarse,
                    average,
                    matte.unwrap_or(input),
                ],
                &out,
                &p,
            );
            self.done(details);
        }
        for t in levels.into_iter().chain(averaged).chain([current]) {
            self.done(t);
        }
        self.settle(ctx, w, h);
        out
    }

    /// The current frame with every neighbour lined up and averaged in, the
    /// frames blended in `.w`. None with no neighbours to average.
    #[allow(clippy::too_many_arguments)]
    fn average(
        &self,
        ctx: &GpuContext,
        current: &wgpu::Texture,
        w: u32,
        h: u32,
        neighbours: &[Neighbour<'_>],
        op: &DenoiseOp,
        base: &Params,
    ) -> Option<wgpu::Texture> {
        let mut left: Vec<&Neighbour<'_>> = neighbours
            .iter()
            .filter(|n| op.frames > 0 && n.picture.width() == w && n.picture.height() == h)
            .collect();
        let mut so_far: Option<wgpu::Texture> = None;
        while !left.is_empty() {
            let rest = left.split_off(left.len().min(NEIGHBOURS_A_PASS));
            let aligned: Vec<wgpu::Texture> = left
                .iter()
                .map(|n| self.lined_up(ctx, w, h, n, base))
                .collect();
            let more = !rest.is_empty();
            let mut p = *base;
            p.pass[0] = aligned.len() as u32;
            p.pass[1] = u32::from(more);
            p.pass[3] = if so_far.is_some() { GOING_ON } else { 0 };
            let (module, format) = if more {
                (&self.carry, wgpu::TextureFormat::Rgba32Float)
            } else {
                (&self.sum, self.mid_format)
            };
            let next = self.picture(ctx, w, h, format, "fx-denoise-average");
            let at = |i: usize| aligned.get(i).unwrap_or(current);
            let before = so_far.as_ref().unwrap_or(current);
            let inputs = [current, at(0), at(1), at(2), at(3), before];
            let squares = self.squares::<2>(ctx, w, h);
            self.squares_of_neighbours.run_with(
                ctx,
                "squares_of_neighbours",
                inputs,
                &[],
                &squares.each_ref(),
                &p,
            );
            module.run_with(ctx, "average", inputs, &squares, &[&next], &p);
            for t in aligned
                .into_iter()
                .chain(squares)
                .chain(so_far.replace(next))
            {
                self.done(t);
            }
            left = rest;
        }
        so_far
    }

    /// One neighbour moved onto the current frame.
    fn lined_up(
        &self,
        ctx: &GpuContext,
        w: u32,
        h: u32,
        n: &Neighbour<'_>,
        base: &Params,
    ) -> wgpu::Texture {
        let mut p = *base;
        if let Some(f) = n.field {
            p.dims[2] = f.width();
            p.dims[3] = f.height();
            p.pass[3] = HAS_FIELD;
        }
        let aligned = self.mid(ctx, w, h);
        let field = n.field.unwrap_or(n.picture);
        let from = [n.picture, field, n.picture, n.picture, n.picture, n.picture];
        self.mid.run(ctx, "warp", from, &aligned, &p);
        aligned
    }
}
