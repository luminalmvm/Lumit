//! Holographic foil's pass: one dispatch of `fx_holographic_foil.wgsl`, with
//! its own layout for the matte, the five optional pictures and the halved
//! copies of the layer a bevel reads. Each Material has its own pipelines,
//! built when first drawn: one kernel for all took FXC minutes. Each comes
//! lean (no wear, no Height, Direction, Pitch or Environment map, no lone
//! glitter flashes), which most frames need and which compiles in about half
//! the time, or full. Once one is drawn, the rest are built on a thread of
//! their own, one after another, so changing Material or turning on wear
//! later seldom waits.

use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::GpuContext;

use super::hologram::{Copies, Halver};
use super::lens_blur::{bind_layout, Slot};
use super::{work_texture, work_texture_as, FxEngine};

/// The uniform's rows of four floats.
pub const HOLOGRAPHIC_FOIL_ROWS: usize = 2210;

/// Prism, Shatter, Glitter, Sparkle and Vortex, then Sparkle with scratches.
const KERNELS: usize = 6;
const SPARKLE_SCRATCHED: usize = 5;

/// Shatter and Glitter, whose shards and flakes set their own pitch, and
/// Sparkle, which with Prism follows Pattern's grooves.
const SHATTER: u32 = 1;
const GLITTER: u32 = 2;
const SPARKLE: u32 = 3;

/// The grating's row: the Pattern choice in z, 3 for grooves From map.
const ROW_GRATING: usize = 4;
const FROM_MAP: f32 = 3.0;

/// Rows the choice of kernel reads, as the kernel's R_SIZE, R_RELIEF,
/// R_RELIEF_MORE and R_GLITTER: mm per pixel in z, the relief in x and its
/// strength in y, wear in y, flake size in x and layers in z.
const ROW_SIZE: usize = 0;
const ROW_RELIEF: usize = 192;
const ROW_WEAR: usize = 193;
const ROW_GLITTER: usize = 280;

/// The bevel's row: its width in x, 0 when the Relief is not a bevel.
const ROW_BEVEL: usize = 279;

/// Where the kernel reads the halved copies of the layer for a bevel.
const BEVEL_BINDING: u32 = 13;

/// The pictures only the full kernel reads: the Height, Direction, Pitch and
/// Environment maps, as bits of the flags.
const FULL_PICTURES: u32 = 0b11_1010;

/// One frame of Holographic foil. The rows mirror
/// `lumit_core::fx::effects::holographic_foil::HolographicFoilParams`.
#[derive(Debug, Clone, Copy)]
pub struct HolographicFoilOp<'a> {
    /// The Material choice, 0 to 4: which pipeline draws it.
    pub material: u32,
    pub rows: [[f32; 4]; HOLOGRAPHIC_FOIL_ROWS],
    /// Scales the grating's coverage, prepared at the seam.
    pub matte: Option<&'a wgpu::Texture>,
    pub height_map: Option<&'a wgpu::Texture>,
    pub foil_mask: Option<&'a wgpu::Texture>,
    pub direction_map: Option<&'a wgpu::Texture>,
    pub pitch_map: Option<&'a wgpu::Texture>,
    pub environment: Option<&'a wgpu::Texture>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    /// x: one bit for each picture bound, in the order of the op's fields.
    flags: [u32; 4],
    rows: [[f32; 4]; HOLOGRAPHIC_FOIL_ROWS],
}

pub(super) struct HolographicFoilFx {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    pl: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    /// Lean then full, for each kernel.
    pipelines: [OnceLock<wgpu::ComputePipeline>; 2 * KERNELS],
    sums: Sums,
    /// Halved copies of the layer, whose alpha a bevel reads blurred.
    halver: Halver,
}

const SUMS_BINDING: u32 = 9;
const SUMS_SMOOTH_BINDING: u32 = 10;
const SUMS_OUT_BINDING: u32 = 11;
const SUMS_SIZE: [u32; 2] = [1024, 5 * 96 + 4 + 512];
const SUMS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

struct Sums {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    smooth: wgpu::Sampler,
}

impl Sums {
    fn new(device: &wgpu::Device, module: &wgpu::ShaderModule) -> Self {
        let label = "fx-holographic-foil-sums";
        let slots = [
            (1, Slot::Uniform),
            (SUMS_OUT_BINDING, Slot::Store(SUMS_FORMAT)),
        ];
        let layout = bind_layout(device, label, &slots, wgpu::ShaderStages::COMPUTE);
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&pl),
            module,
            entry_point: Some("holo_sums"),
            compilation_options: Default::default(),
            cache: None,
        });
        let smooth = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            layout,
            pipeline,
            smooth,
        }
    }

    fn draw(&self, ctx: &GpuContext, params: &wgpu::Buffer) -> wgpu::Texture {
        let label = "fx-holographic-foil-sums";
        let [w, h] = SUMS_SIZE;
        let out = work_texture_as(ctx, w, h, SUMS_FORMAT, label);
        let view = out.create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: SUMS_OUT_BINDING,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        let mut enc = ctx.encoder(label);
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        drop(pass);
        drop(enc);
        out
    }
}

impl HolographicFoilFx {
    pub(super) fn new(device: &wgpu::Device, working: wgpu::TextureFormat) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-holographic-foil"),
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
                        include_str!("../fx_holo_tables.wgsl")
                    ),
                )
                .into(),
            ),
        });
        let mut slots = vec![
            (0, Slot::Tex),
            (1, Slot::Uniform),
            (2, Slot::Store(working)),
        ];
        slots.extend((3..9).map(|b| (b, Slot::Tex)));
        slots.extend([
            (BEVEL_BINDING, Slot::Tex),
            (SUMS_BINDING, Slot::Filtered),
            (SUMS_SMOOTH_BINDING, Slot::Smooth),
        ]);
        let layout = bind_layout(
            device,
            "fx-holographic-foil",
            &slots,
            wgpu::ShaderStages::COMPUTE,
        );
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-holographic-foil"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        Self {
            device: device.clone(),
            layout,
            pl,
            sums: Sums::new(device, &module),
            module,
            pipelines: Default::default(),
            halver: Halver::new(device),
        }
    }

    /// Pipeline `at` (kernel times two, plus one for the full one), built on
    /// first use with MATERIAL, FULL and SHARES fixed, so FXC compiles only
    /// that code. A pipeline another thread is building is
    /// waited for, never built twice.
    fn pipeline(&self, at: usize) -> &wgpu::ComputePipeline {
        let at = at.min(2 * KERNELS - 1);
        self.pipelines[at].get_or_init(|| {
            let (material, shares) = match at / 2 {
                SPARKLE_SCRATCHED => (SPARKLE, true),
                kernel => (kernel as u32, !matches!(kernel as u32, SHATTER | SPARKLE)),
            };
            let constants = HashMap::from([
                ("MATERIAL".to_owned(), f64::from(material)),
                ("FULL".to_owned(), (at % 2) as f64),
                ("SHARES".to_owned(), f64::from(u8::from(shares))),
            ]);
            self.device
                .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("fx-holographic-foil"),
                    layout: Some(&self.pl),
                    module: &self.module,
                    entry_point: Some("holographic_foil"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        zero_initialize_workgroup_memory: false,
                    },
                    cache: None,
                })
        })
    }
}

/// Built on first use: most projects never draw any foil.
pub(super) type LazyHolographicFoil = super::warm::Warm<Arc<HolographicFoilFx>>;

/// Whether fine scratches cross the sheet: a group of pixels finds them once.
pub(super) fn scratched(
    rows: &[[f32; 4]; HOLOGRAPHIC_FOIL_ROWS],
    height_map: Option<&wgpu::Texture>,
) -> bool {
    let [relief, strength, ..] = rows[ROW_RELIEF];
    relief < 0.5 && strength != 0.0 && height_map.is_none()
}

/// Which pipeline draws `op` with these pictures bound: the full kernel when
/// the frame has wear, a bevel, a map only it reads, or glitter flakes near or below
/// a pixel (the kernel draws their lone flashes from about one flake to a
/// pixel's footprint; the choice leaves a margin).
fn pipeline_for(op: &HolographicFoilOp<'_>, flags: u32) -> usize {
    let row = |r: usize, k: usize| f64::from(op.rows[r][k]);
    let mut full = flags & FULL_PICTURES != 0 || row(ROW_WEAR, 1) > 0.0 || row(ROW_BEVEL, 0) > 0.0;
    if op.material == GLITTER {
        let smm = 0.398_942_28 * row(ROW_SIZE, 2);
        let cell = 1.25 * row(ROW_GLITTER, 0);
        let flakes = row(ROW_GLITTER, 2) * std::f64::consts::TAU * smm * smm / (cell * cell);
        full |= flakes.is_nan() || flakes >= 0.99;
    }
    let kernel = match op.material {
        SPARKLE if scratched(&op.rows, op.height_map) => SPARKLE_SCRATCHED,
        material => (material as usize).min(SPARKLE_SCRATCHED - 1),
    };
    2 * kernel + usize::from(full)
}

/// Builds every other pipeline on a thread of its own, one after another:
/// the other kernel of the material first drawn (`first`), then every lean
/// one, then every full one. The thread holds the pipelines weakly, so once
/// the engine lets them go it stops after the build in hand.
#[cfg(not(target_arch = "wasm32"))]
fn build_the_rest(fx: &Arc<HolographicFoilFx>, first: usize) {
    let fx: std::sync::Weak<HolographicFoilFx> = Arc::downgrade(fx);
    let lean = (0..KERNELS).map(|k| 2 * k);
    let order: Vec<usize> = std::iter::once(first ^ 1)
        .chain(lean.clone())
        .chain(lean.map(|at| at + 1))
        .filter(|&at| at != first)
        .collect();
    // Without the thread every pipeline is still built when first drawn.
    let _ = std::thread::Builder::new()
        .name("holographic foil pipelines".into())
        .spawn(move || {
            for at in order {
                let Some(fx) = fx.upgrade() else {
                    return;
                };
                fx.pipeline(at);
            }
        });
}

#[cfg(target_arch = "wasm32")]
fn build_the_rest(_fx: &Arc<HolographicFoilFx>, _first: usize) {}

impl FxEngine {
    #[cfg(any(
        target_os = "macos",
        all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
    ))]
    pub(super) fn prepare_foil(&self, ctx: &GpuContext, checkpoint: &impl Fn() -> bool) -> bool {
        let fx = self
            .holographic_foil
            .get_or_init(|| Arc::new(HolographicFoilFx::new(&ctx.device, ctx.working())));
        super::prepare::side_by_side(fx.pipelines.len(), checkpoint, |variant| {
            fx.pipeline(variant);
        })
    }

    /// Holographic foil over a linear working texture (premultiplied),
    /// returning a new one of the same size.
    pub fn holographic_foil(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &HolographicFoilOp<'_>,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        // A map the material does not read is left unbound, so it never
        // picks the slower kernel: the Direction map steers only the grooves
        // Pattern lays From map on Prism and Sparkle, and shards and flakes
        // set their own pitch.
        let steered = op.rows[ROW_GRATING][2] == FROM_MAP && matches!(op.material, 0 | SPARKLE);
        let pitched = !matches!(op.material, SHATTER | GLITTER);
        let pictures = [
            op.matte,
            op.height_map,
            op.foil_mask,
            op.direction_map.filter(|_| steered),
            op.pitch_map.filter(|_| pitched),
            op.environment,
        ];
        let flags = pictures
            .iter()
            .enumerate()
            .fold(0u32, |f, (i, t)| f | (u32::from(t.is_some()) << i));
        // A Height map takes the bevel's place, as it does the relief's: the
        // bevel's row goes to the kernel empty.
        let mut rows = op.rows;
        if op.height_map.is_some() {
            rows[ROW_BEVEL] = [0.0; 4];
        }
        let at = pipeline_for(op, flags);
        let (device, working) = (ctx.device.clone(), ctx.working());
        let Some(fx) = self
            .holographic_foil
            .get_or_start(self.stands_in(), move || {
                let fx = Arc::new(HolographicFoilFx::new(&device, working));
                fx.pipeline(at);
                build_the_rest(&fx, at);
                fx
            })
        else {
            return src.clone();
        };
        let pipeline = fx.pipeline(at);
        let settings = |from: u32| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-holographic-foil-params"),
                    contents: bytemuck::bytes_of(&Params {
                        flags: [flags, from, 0, 0],
                        rows,
                    }),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        };
        let ubuf = settings(0);
        let out = work_texture(ctx, w, h, "fx-holographic-foil-out");
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let v_src = view(src);
        let v_out = view(&out);
        // An unset picture is bound to the input, and its flag stays clear.
        let v_pics = pictures.map(|t| view(t.unwrap_or(src)));
        let halved = (rows[ROW_BEVEL][0] > 0.0)
            .then(|| fx.halver.mips(ctx, src, w, h, Copies::HalfSizeToOneTexel));
        let v_halved = view(halved.as_ref().unwrap_or(src));
        let sums = fx.sums.draw(ctx, &ubuf);
        let v_sums = view(&sums);
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&v_src),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: ubuf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&v_out),
            },
        ];
        entries.extend(
            v_pics
                .iter()
                .zip(3u32..)
                .map(|(v, binding)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(v),
                }),
        );
        entries.push(wgpu::BindGroupEntry {
            binding: BEVEL_BINDING,
            resource: wgpu::BindingResource::TextureView(&v_halved),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: SUMS_BINDING,
            resource: wgpu::BindingResource::TextureView(&v_sums),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: SUMS_SMOOTH_BINDING,
            resource: wgpu::BindingResource::Sampler(&fx.sums.smooth),
        });
        for [from, down] in crate::pace::bands((w, h), ctx.unified_memory) {
            let here = settings(from);
            let mut entries = entries.clone();
            for entry in entries.iter_mut().filter(|e| e.binding == 1) {
                entry.resource = here.as_entire_binding();
            }
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-holographic-foil"),
                layout: &fx.layout,
                entries: &entries,
            });
            let mut enc = ctx.encoder("fx-holographic-foil");
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-holographic-foil"),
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
        ctx.recycle(sums);
        out
    }
}
