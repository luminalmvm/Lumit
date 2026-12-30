//! Hologram's passes: halved copies of the layer and of the Backdrop layer,
//! then a table of the replay's colours and the film's light at the panel's
//! middle, then the panel itself. All but the copies come from
//! `fx_hologram.wgsl`, compiled after Holographic foil's kernel, whose sheet it
//! shares. The panel's kernel comes lean (no wear, no maps), which most frames
//! need, or full, each with or without scratches; once one is drawn, the rest
//! are built on a thread of their own.

use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::GpuContext;

use super::holographic_foil::{scratched, HOLOGRAPHIC_FOIL_ROWS};
use super::lens_blur::{bind_layout, Slot};
use super::{work_texture, work_texture_as, FxEngine};

/// The format of the halved copies, whatever the project's depth.
const MIP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const CENTRE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const BANDS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const BANDS: [u32; 2] = [512, 128 * 5];

/// At most this many halvings for Hologram: a blur of a few hundred pixels.
const MIP_LEVELS: u32 = 8;

/// The row holding wear in y, as the kernel's R_RELIEF_MORE.
const ROW_WEAR: usize = 193;

/// The pictures only the full kernel reads: the Height and Environment maps,
/// as bits of the flags.
const FULL_PICTURES: u32 = 0b10_0010;

/// One frame of Hologram. The rows mirror
/// `lumit_core::fx::effects::hologram::HologramParams`.
#[derive(Debug, Clone, Copy)]
pub struct HologramOp<'a> {
    pub rows: [[f32; 4]; HOLOGRAPHIC_FOIL_ROWS],
    /// Scales the replay, prepared at the seam.
    pub matte: Option<&'a wgpu::Texture>,
    pub height_map: Option<&'a wgpu::Texture>,
    pub environment: Option<&'a wgpu::Texture>,
    pub depth_map: Option<&'a wgpu::Texture>,
    pub backdrop: Option<&'a wgpu::Texture>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    /// x: one bit for each picture bound, as Holographic foil's kernel reads
    /// them, then the depth map and the backdrop.
    flags: [u32; 4],
    rows: [[f32; 4]; HOLOGRAPHIC_FOIL_ROWS],
}

pub(super) struct HologramFx {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    pl: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    /// Lean, then full, then both with scratches.
    pipelines: [OnceLock<wgpu::ComputePipeline>; 4],
    centre: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    bands: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    smooth: wgpu::Sampler,
    halver: Halver,
}

/// Halved copies of a picture, each texel the mean of the four below it, for
/// reading it blurred by any amount. Hologram reads its layer and Backdrop
/// layer through them, Holographic foil its alpha for a bevel.
pub(super) struct Halver {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    repeat_edge: wgpu::ComputePipeline,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Copies {
    HalfSizeToFewTexels,
    HalfSizeToOneTexel,
    WholeSizeToFewTexels,
}

fn compute(
    device: &wgpu::Device,
    label: &str,
    pl: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    constants: &HashMap<String, f64>,
) -> wgpu::ComputePipeline {
    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(pl),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants,
            zero_initialize_workgroup_memory: false,
        },
        cache: None,
    })
}

fn pipeline_layout(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    })
}

impl HologramFx {
    pub(super) fn new(device: &wgpu::Device, working: wgpu::TextureFormat) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-hologram"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(
                    working,
                    concat!(
                        include_str!("../fx_holo_core.wgsl"),
                        include_str!("../fx_holo_relief.wgsl"),
                        include_str!("../fx_holo_shatter.wgsl"),
                        include_str!("../fx_holo_glitter.wgsl"),
                        include_str!("../fx_holo_sparkle.wgsl"),
                        include_str!("../fx_holographic_foil.wgsl"),
                        include_str!("../fx_holo_exact.wgsl"),
                        include_str!("../fx_hologram.wgsl")
                    ),
                )
                .into(),
            ),
        });
        // The foil's mask, direction and pitch maps are not read here.
        let mut slots = vec![
            (0, Slot::Tex),
            (1, Slot::Uniform),
            (2, Slot::Store(working)),
            (3, Slot::Tex),
            (4, Slot::Tex),
        ];
        slots.extend([8, 9, 10, 14].map(|b| (b, Slot::Tex)));
        slots.extend([11, 12, 17].map(|b| (b, Slot::Filtered)));
        slots.push((16, Slot::Smooth));
        let layout = bind_layout(device, "fx-hologram", &slots, wgpu::ShaderStages::COMPUTE);
        let pl = pipeline_layout(device, "fx-hologram", &layout);
        let once = |label: &str, entry: &str, slots: &[(u32, Slot)]| {
            let layout = bind_layout(device, label, slots, wgpu::ShaderStages::COMPUTE);
            let pl = pipeline_layout(device, label, &layout);
            let pipe = compute(device, label, &pl, &module, entry, &HashMap::new());
            (layout, pipe)
        };
        let centre = once(
            "fx-hologram-centre",
            "hologram_centre",
            &[
                (1, Slot::Uniform),
                (8, Slot::Tex),
                (15, Slot::Store(CENTRE_FORMAT)),
                (16, Slot::Smooth),
                (17, Slot::Filtered),
            ],
        );
        let bands = once(
            "fx-hologram-bands",
            "hologram_bands",
            &[
                (1, Slot::Uniform),
                (16, Slot::Smooth),
                (18, Slot::Store(BANDS_FORMAT)),
            ],
        );
        Self {
            device: device.clone(),
            layout,
            pl,
            module,
            pipelines: Default::default(),
            centre,
            bands,
            smooth: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-hologram"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            halver: Halver::new(device),
        }
    }

    /// Kernel `at`, built on first use with FULL and SHARES fixed. A kernel
    /// another thread is building is waited for, never built twice.
    fn pipeline(&self, at: usize) -> &wgpu::ComputePipeline {
        let at = at.min(3);
        self.pipelines[at].get_or_init(|| {
            let constants = HashMap::from([
                ("FULL".to_owned(), (at % 2) as f64),
                ("SHARES".to_owned(), (at / 2) as f64),
            ]);
            compute(
                &self.device,
                "fx-hologram",
                &self.pl,
                &self.module,
                "hologram",
                &constants,
            )
        })
    }
}

impl Halver {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-hologram-mip"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../fx_hologram_mip.wgsl").into()),
        });
        let layout = bind_layout(
            device,
            "fx-hologram-mip",
            &[(0, Slot::Tex), (1, Slot::Store(MIP_FORMAT))],
            wgpu::ShaderStages::COMPUTE,
        );
        let pl = pipeline_layout(device, "fx-hologram-mip", &layout);
        let [pipeline, repeat_edge] = ["hologram_mip", "repeat_edge"].map(|entry| {
            compute(
                device,
                "fx-hologram-mip",
                &pl,
                &module,
                entry,
                &HashMap::new(),
            )
        });
        Self {
            layout,
            pipeline,
            repeat_edge,
        }
    }

    /// Copies of `tex` (`w` by `h`), each level half the size of the one
    /// before.
    pub(super) fn mips(
        &self,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        copies: Copies,
    ) -> wgpu::Texture {
        let whole_size_first = copies == Copies::WholeSizeToFewTexels;
        let (w0, h0) = if whole_size_first {
            (w, h)
        } else {
            ((w / 2).max(1), (h / 2).max(1))
        };
        let (most, least) = if copies == Copies::HalfSizeToOneTexel {
            (u32::MAX, 1)
        } else {
            (MIP_LEVELS, 4)
        };
        let mut levels = 1u32;
        while levels < most && (w0 >> levels).max(h0 >> levels) >= least {
            levels += 1;
        }
        let bytes: u64 = (0..levels)
            .map(|k| crate::texture_bytes(MIP_FORMAT, (w0 >> k).max(1), (h0 >> k).max(1)))
            .sum();
        ctx.charge_vram(bytes);
        let out = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fx-hologram-mips"),
            size: wgpu::Extent3d {
                width: w0,
                height: h0,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MIP_FORMAT,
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
        let mut enc = ctx.encoder("fx-hologram-mips");
        for k in 0..levels {
            let input = if k == 0 {
                tex.create_view(&Default::default())
            } else {
                level(k - 1)
            };
            let output = level(k);
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-hologram-mip"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&input),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&output),
                    },
                ],
            });
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-hologram-mip"),
                timestamp_writes: None,
            });
            pass.set_pipeline(if k == 0 && whole_size_first {
                &self.repeat_edge
            } else {
                &self.pipeline
            });
            pass.set_bind_group(0, &group, &[]);
            let (lw, lh) = ((w0 >> k).max(1), (h0 >> k).max(1));
            pass.dispatch_workgroups(lw.div_ceil(8), lh.div_ceil(8), 1);
        }
        drop(enc);
        out
    }
}

/// Built on first use: most projects never draw a hologram.
pub(super) type LazyHologram = super::warm::Warm<Arc<HologramFx>>;

/// Builds the other kernels (`first` was drawn) on a thread of its own. The
/// thread holds them weakly, so it stops once the engine has let them go.
#[cfg(not(target_arch = "wasm32"))]
fn build_the_rest(fx: &Arc<HologramFx>, first: usize) {
    let fx: std::sync::Weak<HologramFx> = Arc::downgrade(fx);
    // Without the thread the other kernel is still built when first drawn.
    let _ = std::thread::Builder::new()
        .name("hologram pipelines".into())
        .spawn(move || {
            for other in 1..4 {
                let Some(fx) = fx.upgrade() else {
                    return;
                };
                fx.pipeline(first ^ other);
            }
        });
}

#[cfg(target_arch = "wasm32")]
fn build_the_rest(_fx: &Arc<HologramFx>, _first: usize) {}

impl FxEngine {
    #[cfg(any(
        target_os = "macos",
        all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
    ))]
    pub(super) fn prepare_hologram(
        &self,
        ctx: &GpuContext,
        checkpoint: &impl Fn() -> bool,
    ) -> bool {
        let fx = self
            .hologram
            .get_or_init(|| Arc::new(HologramFx::new(&ctx.device, ctx.working())));
        super::prepare::side_by_side(fx.pipelines.len(), checkpoint, |variant| {
            fx.pipeline(variant);
        })
    }

    /// Hologram over a linear working texture (premultiplied), returning a
    /// new one of the same size.
    pub fn hologram(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &HologramOp<'_>,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        // The bits Holographic foil's kernel reads, then the depth map (64)
        // and the backdrop (128).
        let flags = u32::from(op.matte.is_some())
            | u32::from(op.height_map.is_some()) << 1
            | u32::from(op.environment.is_some()) << 5
            | u32::from(op.depth_map.is_some()) << 6
            | u32::from(op.backdrop.is_some()) << 7;
        // The full kernel for wear or a map only it reads.
        let full = flags & FULL_PICTURES != 0 || op.rows[ROW_WEAR][1] > 0.0;
        let at = usize::from(full) + 2 * usize::from(scratched(&op.rows, op.height_map));
        let (device, working) = (ctx.device.clone(), ctx.working());
        let Some(fx) = self.hologram.get_or_start(self.stands_in(), move || {
            let fx = Arc::new(HologramFx::new(&device, working));
            fx.pipeline(at);
            build_the_rest(&fx, at);
            fx
        }) else {
            return src.clone();
        };
        let pipeline = fx.pipeline(at);
        let subject_mips = fx.halver.mips(ctx, src, w, h, Copies::HalfSizeToFewTexels);
        let backdrop_mips = op.backdrop.map(|t| {
            fx.halver
                .mips(ctx, t, t.width(), t.height(), Copies::HalfSizeToFewTexels)
        });
        let settings = |from: u32| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-hologram-params"),
                    contents: bytemuck::bytes_of(&Params {
                        flags: [flags, from, 0, 0],
                        rows: op.rows,
                    }),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        };
        let ubuf = settings(0);
        let centre = work_texture_as(ctx, 5, 1, CENTRE_FORMAT, "fx-hologram-centre");
        let bands = work_texture_as(ctx, BANDS[0], BANDS[1], BANDS_FORMAT, "fx-hologram-bands");
        let out = work_texture(ctx, w, h, "fx-hologram-out");
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        // An unset picture is bound to the input, and its flag stays clear.
        let views = [
            (0, view(src)),
            (2, view(&out)),
            (3, view(op.matte.unwrap_or(src))),
            (4, view(op.height_map.unwrap_or(src))),
            (8, view(op.environment.unwrap_or(src))),
            (9, view(op.depth_map.unwrap_or(src))),
            (10, view(op.backdrop.unwrap_or(src))),
            (11, view(&subject_mips)),
            (12, view(backdrop_mips.as_ref().unwrap_or(&subject_mips))),
            (14, view(&centre)),
            (17, view(&bands)),
        ];
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 1,
                resource: ubuf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 16,
                resource: wgpu::BindingResource::Sampler(&fx.smooth),
            },
        ];
        entries.extend(views.iter().map(|(binding, v)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: wgpu::BindingResource::TextureView(v),
        }));
        let mut enc = ctx.encoder("fx-hologram");
        let environment = view(op.environment.unwrap_or(src));
        let once = [
            (
                &fx.bands,
                vec![(18, view(&bands))],
                BANDS.map(|n| n.div_ceil(8)),
            ),
            (
                &fx.centre,
                vec![(8, environment), (15, view(&centre)), (17, view(&bands))],
                [1, 1],
            ),
        ];
        for ((layout, pipeline), views, [across, down]) in &once {
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: wgpu::BindingResource::Sampler(&fx.smooth),
                },
            ];
            entries.extend(views.iter().map(|(binding, v)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::TextureView(v),
            }));
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-hologram-once"),
                layout,
                entries: &entries,
            });
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-hologram-once"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(*across, *down, 1);
        }
        drop(enc);
        for [from, down] in crate::pace::bands((w, h), ctx.unified_memory) {
            let here = settings(from);
            let mut entries = entries.clone();
            for entry in entries.iter_mut().filter(|e| e.binding == 1) {
                entry.resource = here.as_entire_binding();
            }
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-hologram"),
                layout: &fx.layout,
                entries: &entries,
            });
            let mut enc = ctx.encoder("fx-hologram");
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-hologram"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), down, 1);
            drop(pass);
            drop(enc);
            if from + down < h.div_ceil(8) {
                ctx.flush();
            }
        }
        out
    }
}
