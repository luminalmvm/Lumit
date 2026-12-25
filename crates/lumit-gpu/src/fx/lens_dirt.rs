//! Lens dirt's passes (`fx_lens_dirt.wgsl`): the highlights at an eighth of the
//! size and spread, the soft dirt at a quarter, the rest drawn and lit at full size.

use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;

use crate::GpuContext;

use super::lens_blur::{bind_layout, scratch, Slot};
use super::{work_texture, FxEngine};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensDirtOp {
    pub seed: u32,
    pub intensity: f32,
    /// How far out of focus the glass is, thousandths of the frame diagonal.
    pub defocus: f32,
    /// The pattern's own scale, 1 as designed.
    pub scale: f32,
    pub dust: f32,
    pub smudges: f32,
    pub haze: f32,
    pub scratches: f32,
    pub droplets: f32,
    pub refraction: f32,
    pub grit: f32,
    pub hairs: f32,
    /// Light on all of the glass, whatever the picture.
    pub ambient: f32,
    /// Draw the lit dirt alone, over black.
    pub alone: bool,
    pub blades: u32,
    pub roundness: f32,
    pub rotation_deg: f32,
    pub threshold: f32,
    /// How far a light reaches, as a share of the frame's diagonal.
    pub spread: f32,
    pub tint: [f32; 3],
    /// The far end of the colours, when `gradient`.
    pub tint_2: [f32; 3],
    /// Each speck picks its colour between `tint` and `tint_2`.
    pub gradient: bool,
    /// How far each speck's hue and brightness stray, 0..1.
    pub variation: f32,
    /// How far the glass bulges, -2..2: 0 flat.
    pub curvature: f32,
    /// 0..1.
    pub mix: f32,
    pub frame: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    qw: u32,
    qh: u32,
    seed: u32,
    blades: u32,
    no_cycle: i32,
    alone: u32,
    k: f32,
    scale: f32,
    rd: f32,
    rotation: f32,
    roundness: f32,
    dust: f32,
    smudges: f32,
    haze: f32,
    scratches: f32,
    droplets: f32,
    refraction: f32,
    intensity: f32,
    threshold: f32,
    sigma: f32,
    mix_amt: f32,
    ambient: f32,
    grit: f32,
    hairs: f32,
    curvature: f32,
    variation: f32,
    tint: [f32; 4],
    tint_2: [f32; 4],
    gradient: u32,
    pattern: u32,
    listed: u32,
    soft_pattern: u32,
    norm: [f32; 4],
    corner: [f32; 4],
}

pub(super) struct LensDirtFx {
    bright: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    across: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    down: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    film: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    dirt: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    sampler: wgpu::Sampler,
}

const SPREADS: [f32; 3] = [1.0, 0.285_714_3, 0.083_333_3];
const DUST_CELL: f32 = 24.0;
const FULL_DEFOCUS: f32 = 40.0;
const FARTHEST: f32 = 1.35;
const BIGGEST: f32 = 3.5;
const LISTED_CELLS: f32 = 38.0;
const LIST_DUST: u32 = 1;
const LIST_REST: u32 = 2;

fn spread_norms(sigma: f32) -> [f32; 4] {
    let [a, b, c] = SPREADS.map(|share| {
        let sigma = (sigma * share).max(0.5);
        let reach = (sigma * 4.0).floor() + 1.0;
        let total: f32 = (-(reach as i32)..=reach as i32)
            .map(|i| {
                let x = i as f32;
                let e = (1.0 - (x / reach) * (x / reach)).max(0.0);
                (-0.5 * (x / sigma) * (x / sigma)).exp() * e * e
            })
            .sum();
        1.0 / total.max(1e-6)
    });
    [a, b, c, 0.0]
}

fn lists(op: &LensDirtOp, k: f32) -> u32 {
    let scale = op.scale.max(0.01);
    let tile = 8.0 / (k * scale).max(1e-6);
    let rd = op.defocus / scale;
    let thin = (FULL_DEFOCUS / rd.max(1.0)).powi(2).min(1.0);
    let reach = rd + BIGGEST + tile * 0.7;
    let specks =
        4.0 / (DUST_CELL * DUST_CELL) * 1.5 * thin * op.dust * std::f32::consts::PI * reach * reach;
    let across = (tile + 2.0 * (rd * FARTHEST + BIGGEST)) / DUST_CELL + 2.0;
    let dust = specks <= 70.0 && across <= LISTED_CELLS;
    (if dust { LIST_DUST } else { 0 }) | (if tile <= 20.0 { LIST_REST } else { 0 })
}

impl LensDirtFx {
    pub(super) fn new(device: &wgpu::Device, working: wgpu::TextureFormat) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-dirt"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(
                    working,
                    concat!(
                        include_str!("../fx_noise_core.wgsl"),
                        include_str!("../fx_lens_dirt.wgsl")
                    ),
                )
                .into(),
            ),
        });
        let compute = |label: &str, entry: &str, slots: &[(u32, Slot)]| {
            let bgl = bind_layout(device, label, slots, wgpu::ShaderStages::COMPUTE);
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[&bgl],
                push_constant_ranges: &[],
            });
            let pipe = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            });
            (bgl, pipe)
        };
        use wgpu::TextureFormat as F;
        let store = Slot::Store(F::Rgba16Float);
        Self {
            bright: compute(
                "fx-lens-dirt-bright",
                "ld_bright",
                &[(0, Slot::Tex), (2, store), (1, Slot::Uniform)],
            ),
            across: compute(
                "fx-lens-dirt-across",
                "ld_spread_h",
                &[
                    (3, Slot::Tex),
                    (7, store),
                    (8, store),
                    (9, store),
                    (1, Slot::Uniform),
                ],
            ),
            down: compute(
                "fx-lens-dirt-down",
                "ld_spread_v",
                &[
                    (10, Slot::Tex),
                    (11, Slot::Tex),
                    (12, Slot::Tex),
                    (4, store),
                    (1, Slot::Uniform),
                ],
            ),
            film: compute(
                "fx-lens-dirt-film",
                "ld_film",
                &[(6, Slot::Tex), (13, store), (1, Slot::Uniform)],
            ),
            dirt: compute(
                "fx-lens-dirt",
                "ld_dirt",
                &[
                    (0, Slot::Tex),
                    (3, Slot::Filtered),
                    (6, Slot::Tex),
                    (14, Slot::Filtered),
                    (15, Slot::Smooth),
                    (5, Slot::Store(working)),
                    (1, Slot::Uniform),
                ],
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fx-lens-dirt"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }
}

/// Built on first use: most projects never draw any lens dirt.
pub(super) type LazyLensDirt = super::warm::Warm<LensDirtFx>;

impl FxEngine {
    /// Lens dirt over a linear working texture (premultiplied), returning a new
    /// one of the same size.
    pub fn lens_dirt(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &LensDirtOp,
        pattern: Option<&wgpu::Texture>,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        use wgpu::TextureUsages as U;
        let (device, working) = (ctx.device.clone(), ctx.working());
        let Some(fx) = self
            .lens_dirt
            .get_or_start(self.stands_in(), move || LensDirtFx::new(&device, working))
        else {
            return src.clone();
        };
        let (qw, qh) = (w.div_ceil(4), h.div_ceil(4));
        let (lw, lh) = (w.div_ceil(8), h.div_ceil(8));
        let diag = op.frame[0].hypot(op.frame[1]);
        let k = diag / 1000.0;
        let sigma = op.spread * diag / 32.0;
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-dirt-params"),
                contents: bytemuck::bytes_of(&Params {
                    w,
                    h,
                    qw,
                    qh,
                    seed: op.seed,
                    blades: op.blades.max(3),
                    no_cycle: 0,
                    alone: u32::from(op.alone),
                    k,
                    scale: op.scale.max(0.01),
                    rd: op.defocus / op.scale.max(0.01),
                    rotation: op.rotation_deg.to_radians(),
                    roundness: op.roundness,
                    dust: op.dust,
                    smudges: op.smudges,
                    haze: op.haze,
                    scratches: op.scratches,
                    droplets: op.droplets,
                    refraction: op.refraction,
                    intensity: op.intensity,
                    threshold: op.threshold,
                    sigma,
                    mix_amt: op.mix,
                    ambient: op.ambient,
                    grit: op.grit,
                    hairs: op.hairs,
                    curvature: op.curvature,
                    variation: op.variation,
                    tint: [op.tint[0], op.tint[1], op.tint[2], 1.0],
                    tint_2: [op.tint_2[0], op.tint_2[1], op.tint_2[2], 1.0],
                    gradient: u32::from(op.gradient),
                    pattern: u32::from(pattern.is_some()),
                    listed: lists(op, k),
                    soft_pattern: u32::from(op.defocus * k >= 6.0),
                    norm: spread_norms(sigma),
                    corner: [0.5 * op.frame[0] / k, 0.5 * op.frame[1] / k, 0.0, 0.0],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let part = |w, h, label| {
            scratch(
                ctx,
                w,
                h,
                wgpu::TextureFormat::Rgba16Float,
                U::STORAGE_BINDING | U::TEXTURE_BINDING,
                label,
            )
        };
        let light = |label| part(lw, lh, label);
        let (a, b) = (light("fx-lens-dirt-a"), light("fx-lens-dirt-b"));
        let (wide, mid, tight) = (
            light("fx-lens-dirt-wide"),
            light("fx-lens-dirt-mid"),
            light("fx-lens-dirt-tight"),
        );
        let film = part(qw, qh, "fx-lens-dirt-film");
        let out = work_texture(ctx, w, h, "fx-lens-dirt-out");
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (v_src, v_a, v_b, v_out) = (view(src), view(&a), view(&b), view(&out));
        let (v_wide, v_mid, v_tight, v_film) = (view(&wide), view(&mid), view(&tight), view(&film));
        let v_pat = view(pattern.unwrap_or(src));
        let bind = |bgl: &wgpu::BindGroupLayout, entries: &[(u32, &wgpu::TextureView)]| {
            let mut list: Vec<_> = entries
                .iter()
                .map(|(binding, v)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            list.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: ubuf.as_entire_binding(),
            });
            if entries.iter().any(|(binding, _)| *binding == 14) {
                list.push(wgpu::BindGroupEntry {
                    binding: 15,
                    resource: wgpu::BindingResource::Sampler(&fx.sampler),
                });
            }
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-lens-dirt"),
                layout: bgl,
                entries: &list,
            })
        };
        let bright = bind(&fx.bright.0, &[(0, &v_src), (2, &v_a)]);
        let across = bind(
            &fx.across.0,
            &[(3, &v_a), (7, &v_wide), (8, &v_mid), (9, &v_tight)],
        );
        let down = bind(
            &fx.down.0,
            &[(10, &v_wide), (11, &v_mid), (12, &v_tight), (4, &v_b)],
        );
        let soft = bind(&fx.film.0, &[(6, &v_pat), (13, &v_film)]);
        let dirt = bind(
            &fx.dirt.0,
            &[
                (0, &v_src),
                (3, &v_b),
                (6, &v_pat),
                (14, &v_film),
                (5, &v_out),
            ],
        );
        let mut enc = ctx.encoder("fx-lens-dirt");
        for (pipe, group, gw, gh, tile) in [
            (&fx.bright.1, &bright, lw, lh, 8),
            (&fx.across.1, &across, lw, lh, 8),
            (&fx.down.1, &down, lw, lh, 8),
            (&fx.film.1, &soft, qw, qh, 8),
            (&fx.dirt.1, &dirt, w, h, 16),
        ] {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-lens-dirt"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(gw.div_ceil(tile), gh.div_ceil(tile), 1);
        }
        drop(enc);
        for spent in [a, b, wide, mid, tight, film] {
            ctx.recycle(spent);
        }
        out
    }
}
