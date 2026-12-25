//! Depth of field pro's passes (`fx_lens_blur.wgsl`). The lens is traced on the
//! CPU, in lumit-core, into a table of kernels; this side keeps the last few
//! tables on the card and runs the frame.

use std::sync::{Arc, Mutex};

use crate::GpuContext;

use super::lens_blur_depth::{DepthFx, LensBlurPrep};
use super::lens_blur_rays::{RayLensData, RayLensGpu, SceneLayers, SCENE_LAYERS_MAX};
use super::{work_texture, FxEngine};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensBlurOp {
    /// Names the bake; equal keys must mean equal tables.
    pub bake_key: u64,
    pub depth_bound: bool,
    /// The depth texture holds metres rather than a 0..1 pass.
    pub depth_metres: bool,
    /// Draw the metres used instead of the blur.
    pub display_depth: bool,
    pub depth_channel: u32,
    pub depth_invert: bool,
    pub focus_m: f32,
    pub use_focus_point: bool,
    /// Raster px.
    pub focus_point: [f32; 2],
    pub near_m: f32,
    pub far_m: f32,
    pub sensor_w_mm: f32,
    pub frame: [f32; 2],
    pub size: f32,
    pub blades: u32,
    pub rotation_deg: f32,
    pub threshold: f32,
    pub boost: f32,
    /// 0..1.
    pub mix: f32,
    /// Half-width cap, px.
    pub max_span_px: f32,
    /// Stripes over what blurs less than a pixel.
    pub zebra: bool,
    /// Rays per pixel for the Ray traced method, 0 for Lens shapes.
    pub rays: u32,
    pub quality: u32,
    pub prep: LensBlurPrep,
}

pub type LensBlurBake = Arc<dyn Fn() -> Option<LensBlurBakeData> + Send + Sync>;

pub struct LensBlurBakeData {
    pub kernels: Vec<[f32; 3]>,
    pub span_mm: Vec<f32>,
    pub dz_max_mm: f32,
    pub field_max_mm: f32,
    pub focal_mm: f32,
    pub field_bins: u32,
    pub defocus_bins: u32,
    pub azimuth_bins: u32,
    pub kernel_res: u32,
}

/// The `P` uniform, word for word.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    tiles_w: u32,
    tiles_h: u32,
    field_bins: u32,
    defocus_bins: u32,
    az_bins: u32,
    kernel_res: u32,
    atlas_rows: u32,
    depth_bound: u32,
    focus_range: f32,
    near_blur: f32,
    use_focus_point: u32,
    blades: u32,
    far_blur: f32,
    display: u32,
    focal_mm: f32,
    dz_max_mm: f32,
    field_max_mm: f32,
    px_per_mm: f32,
    focus_m: f32,
    near_m: f32,
    far_m: f32,
    size: f32,
    focus_x: f32,
    focus_y: f32,
    rotation: f32,
    threshold: f32,
    boost: f32,
    mix_amt: f32,
    max_span: f32,
    /// 1 = the focus zebra, in the word that was padding.
    zebra: f32,
    field_curvature: f32,
    miniature: f32,
    squeeze: f32,
    cats_eye: f32,
    aperture: u32,
    range_edge: u32,
    flat_middle: f32,
    tilt: f32,
    swing: f32,
    corner_sq: f32,
    pad: [u32; 2],
}

pub(super) const TILE: u32 = 16;
const ATLAS_COLS: u32 = 32;
/// Block sizes the highlight sprites are drawn in, 1 to 128 px, as
/// `fx_lens_blur.wgsl` has it.
const SPRITE_LEVELS: u32 = 8;
/// The most work one submission holds. Windows resets the driver when one
/// submission keeps the card for about two seconds, so a heavy frame goes in
/// pieces: the gather in bands of rows, priced at its most samples a pixel, and
/// the sprites in runs of instances.
pub(super) const GATHER_SAMPLES_PER_SUBMIT: u64 = 400_000_000;
/// The gather's most samples a pixel, as `fx_lens_blur.wgsl` caps them.
pub(super) const GATHER_MAX_SAMPLES: u64 = 384;
const SPRITES_PER_SUBMIT: u32 = 1 << 20;
/// Tables kept on the card. One is about 12 MB.
pub(super) const CACHE_CAP: usize = 4;

pub(super) struct GpuBake {
    atlas: wgpu::Texture,
    spans: wgpu::Buffer,
    dz_max_mm: f32,
    field_max_mm: f32,
    focal_mm: f32,
    field_bins: u32,
    defocus_bins: u32,
    azimuth_bins: u32,
    kernel_res: u32,
}

pub(super) struct LensBlurFx {
    pub(super) prep: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) tiles: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) dilate: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) gather: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) gather_half: wgpu::ComputePipeline,
    pub(super) pack: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) smooth: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) sprite: (wgpu::BindGroupLayout, wgpu::RenderPipeline),
    pub(super) smoothly: wgpu::Sampler,
    pub(super) sprite_mask: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) finish: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) half_down: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) half_up: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) half_mip: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_min1: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_min2: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_setup: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_invert: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_back: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_trace: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_scene: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) ray_resolve: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    pub(super) depth: DepthFx,
    pub(super) cache: Mutex<Vec<(u64, Arc<GpuBake>)>>,
    pub(super) ray_cache: Mutex<Vec<(u64, Arc<RayLensGpu>)>>,
}

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Tex,
    Filtered,
    Smooth,
    Bits,
    Store(wgpu::TextureFormat),
    Uniform,
    Spans,
    StorageRw,
}

impl LensBlurFx {
    fn baked(
        &self,
        ctx: &GpuContext,
        key: u64,
        bake: &LensBlurBake,
        aside: &super::bake_aside::Aside<Atlas>,
    ) -> Option<Arc<GpuBake>> {
        for (landed, data) in aside.take_landed() {
            let _ = self.upload(ctx, landed, &data);
        }
        if let Ok(mut cache) = self.cache.lock() {
            if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
                let hit = cache.remove(i);
                let out = hit.1.clone();
                cache.push(hit);
                aside.drew(key);
                return Some(out);
            }
        }
        if aside.refused(key) {
            return None;
        }
        let laid: super::bake_aside::Bake<Atlas> = {
            let bake = Arc::clone(bake);
            Arc::new(move || bake().and_then(Self::laid_out))
        };
        if aside.deferred() && aside.queued(key, &laid, "lumit-lens-blur-bake") {
            aside.stand_in();
            let cache = self.cache.lock().ok()?;
            return cache.last().map(|(_, b)| b.clone());
        }
        let out = self.upload(ctx, key, &laid()?)?;
        aside.drew(key);
        Some(out)
    }

    fn laid_out(mut data: LensBlurBakeData) -> Option<Atlas> {
        let slices = data.span_mm.len() as u32;
        let k = data.kernel_res;
        if slices == 0 || k == 0 || data.kernels.len() != (slices * k * k) as usize {
            return None;
        }
        let rows = slices.div_ceil(ATLAS_COLS);
        let (aw, ah) = (ATLAS_COLS * k, rows * k);
        let mut level = vec![[0.0_f32; 3]; (aw * ah) as usize];
        for s in 0..slices {
            let (col, row) = (s % ATLAS_COLS, s / ATLAS_COLS);
            for y in 0..k {
                let dst = ((row * k + y) * aw + col * k) as usize;
                let src = ((s * k + y) * k) as usize;
                level[dst..dst + k as usize].copy_from_slice(&data.kernels[src..src + k as usize]);
            }
        }
        // Smaller copies, each cell the sum of four, for small sprites to read
        // without falling between cells. Halved while a slice still has
        // whole cells.
        let mut texels = Vec::with_capacity(level.len() * 4 * 85 / 64);
        let (mut lw, mut lh, mut lk, mut mips) = (aw, ah, k, 1);
        loop {
            for c in &level {
                texels.extend(c.map(|v| half::f16::from_f32(v).to_bits()));
                texels.push(0);
            }
            if lk % 2 != 0 || mips == 4 {
                break;
            }
            let (nw, nh) = (lw / 2, lh / 2);
            level = (0..nw * nh)
                .map(|i| {
                    let (x, y) = (i % nw * 2, i / nw * 2);
                    let mut c = [0.0; 3];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let t = level[((y + dy) * lw + x + dx) as usize];
                        for ch in 0..3 {
                            c[ch] += t[ch];
                        }
                    }
                    c
                })
                .collect();
            (lw, lh, lk, mips) = (nw, nh, lk / 2, mips + 1);
        }
        data.kernels = Vec::new();
        Some(Atlas {
            texels,
            width: aw,
            height: ah,
            mips,
            data,
        })
    }

    fn upload(&self, ctx: &GpuContext, key: u64, a: &Atlas) -> Option<Arc<GpuBake>> {
        let (data, aw, ah, mips) = (&a.data, a.width, a.height, a.mips);
        use wgpu::util::DeviceExt;
        let atlas = ctx.device.create_texture_with_data(
            &ctx.queue,
            &wgpu::TextureDescriptor {
                label: Some("fx-lens-blur-atlas"),
                size: wgpu::Extent3d {
                    width: aw,
                    height: ah,
                    depth_or_array_layers: 1,
                },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&a.texels),
        );
        let spans = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-blur-spans"),
                contents: bytemuck::cast_slice(&data.span_mm),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let out = Arc::new(GpuBake {
            atlas,
            spans,
            dz_max_mm: data.dz_max_mm,
            field_max_mm: data.field_max_mm,
            focal_mm: data.focal_mm,
            field_bins: data.field_bins,
            defocus_bins: data.defocus_bins,
            azimuth_bins: data.azimuth_bins,
            kernel_res: data.kernel_res,
        });
        if let Ok(mut cache) = self.cache.lock() {
            if cache.len() >= CACHE_CAP {
                cache.remove(0);
            }
            cache.push((key, out.clone()));
        }
        Some(out)
    }
}

pub(super) struct Atlas {
    texels: Vec<u16>,
    width: u32,
    height: u32,
    mips: u32,
    data: LensBlurBakeData,
}

pub(super) fn bind_layout(
    device: &wgpu::Device,
    label: &str,
    slots: &[(u32, Slot)],
    vis: wgpu::ShaderStages,
) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = slots
        .iter()
        .map(|&(binding, slot)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: match slot {
                Slot::Smooth => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                Slot::Tex | Slot::Filtered => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float {
                        filterable: matches!(slot, Slot::Filtered),
                    },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                Slot::Bits => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                Slot::Store(format) => wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                Slot::Uniform => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                Slot::Spans => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                Slot::StorageRw => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            },
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &entries,
    })
}

/// A frame-sized scratch texture of a fixed format, charged to this frame.
pub(super) fn scratch(
    ctx: &GpuContext,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    label: &str,
) -> wgpu::Texture {
    debug_assert!(crate::WORK_USAGE.contains(usage));
    super::work_texture_as(ctx, w, h, format, label)
}

impl FxEngine {
    /// Depth of field pro over a linear working texture (premultiplied), returning a
    /// new one of the same size. `depth` is the matte, or `None` to put the whole
    /// frame at the far distance. `bake` runs only when no table for
    /// `op.bake_key` is kept; a bake that fails leaves the picture as it was.
    #[allow(clippy::too_many_arguments)]
    pub fn lens_blur(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        depth: Option<&wgpu::Texture>,
        op: &LensBlurOp,
        bake: &LensBlurBake,
        ray_lens: &dyn Fn() -> Option<RayLensData>,
        scene: Option<&SceneLayers>,
        aperture: Option<&wgpu::Texture>,
    ) -> wgpu::Texture {
        if op.mix == 0.0 && !op.display_depth && !op.zebra {
            return src.clone();
        }
        let fx = self
            .lens_blur
            .get_or_init(|| LensBlurFx::new(&ctx.device, ctx.working()));
        let Some(b) = fx.baked(ctx, op.bake_key, bake, &self.lens_blur_bakes) else {
            return src.clone();
        };
        use wgpu::util::DeviceExt;
        use wgpu::TextureUsages as U;
        let (tw, th) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let params = Params {
            w,
            h,
            tiles_w: tw,
            tiles_h: th,
            field_bins: b.field_bins,
            defocus_bins: b.defocus_bins,
            az_bins: b.azimuth_bins,
            kernel_res: b.kernel_res,
            atlas_rows: (b.field_bins * b.defocus_bins * b.azimuth_bins).div_ceil(ATLAS_COLS),
            depth_bound: u32::from(op.depth_bound && depth.is_some()),
            focus_range: op.prep.focus_range,
            near_blur: op.prep.near_blur,
            use_focus_point: u32::from(op.use_focus_point),
            blades: op.blades.max(3),
            far_blur: op.prep.far_blur,
            display: u32::from(op.display_depth),
            focal_mm: b.focal_mm,
            dz_max_mm: b.dz_max_mm,
            field_max_mm: b.field_max_mm,
            px_per_mm: op.frame[0] / op.sensor_w_mm.max(1.0),
            focus_m: op.focus_m,
            near_m: op.near_m,
            far_m: op.far_m,
            size: op.size,
            focus_x: op.focus_point[0],
            focus_y: op.focus_point[1],
            rotation: op.rotation_deg.to_radians(),
            threshold: op.threshold,
            boost: op.boost.max(1.0),
            mix_amt: op.mix,
            max_span: op.max_span_px,
            zebra: if op.zebra { 1.0 } else { 0.0 },
            field_curvature: op.prep.field_curvature,
            miniature: op.prep.miniature,
            squeeze: op.prep.squeeze,
            cats_eye: op.prep.cats_eye,
            aperture: u32::from(aperture.is_some()),
            range_edge: u32::from(op.prep.range_edge),
            flat_middle: op.prep.flat_middle,
            tilt: op.prep.tilt_deg.to_radians().tan(),
            swing: op.prep.swing_deg.to_radians().tan(),
            corner_sq: 0.25 * (op.frame[0] * op.frame[0] + op.frame[1] * op.frame[1]),
            pad: [0; 2],
        };
        let uniform = |params: &Params| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-lens-blur-params"),
                    contents: bytemuck::bytes_of(params),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        };
        let ubuf = uniform(&params);
        let small = op.quality > 0 && op.rays == 0 && !op.display_depth;
        let (fw, fh, ftw, fth) = if small { (1, 1, 1, 1) } else { (w, h, tw, th) };
        let info = scratch(
            ctx,
            w,
            h,
            wgpu::TextureFormat::Rgba16Float,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            "fx-lens-blur-info",
        );
        let tiles = scratch(
            ctx,
            ftw,
            fth,
            wgpu::TextureFormat::R32Float,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            "fx-lens-blur-tiles",
        );
        let reach = scratch(
            ctx,
            ftw,
            fth,
            wgpu::TextureFormat::R32Float,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            "fx-lens-blur-reach",
        );
        let acc = scratch(
            ctx,
            fw,
            fh,
            wgpu::TextureFormat::Rgba16Float,
            U::STORAGE_BINDING | U::TEXTURE_BINDING | U::RENDER_ATTACHMENT,
            "fx-lens-blur-acc",
        );
        let both = scratch(
            ctx,
            fw,
            fh,
            wgpu::TextureFormat::Rgba32Uint,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            "fx-lens-blur-both",
        );
        let blocks = scratch(
            ctx,
            fw.div_ceil(2).max(fw.div_ceil(4) + fw.div_ceil(8)),
            fh.div_ceil(2) + fh.div_ceil(4),
            wgpu::TextureFormat::Rgba32Uint,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            "fx-lens-blur-blocks",
        );
        let smoothed = scratch(
            ctx,
            w,
            h,
            wgpu::TextureFormat::Rgba16Float,
            U::STORAGE_BINDING | U::TEXTURE_BINDING | U::RENDER_ATTACHMENT,
            "fx-lens-blur-smoothed",
        );
        let out = work_texture(ctx, w, h, "fx-lens-blur-out");

        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (v_src, v_info, v_tiles, v_reach, v_acc, v_atlas, v_out) = (
            view(src),
            view(&info),
            view(&tiles),
            view(&reach),
            view(&acc),
            view(&b.atlas),
            view(&out),
        );
        let v_smoothed = view(&smoothed);
        let v_both = view(&both);
        let v_blocks = view(&blocks);
        let v_aperture = view(aperture.unwrap_or(src));
        let metres = depth.filter(|_| op.depth_bound).map(|d| {
            super::lens_blur_depth::metres(&fx.depth, ctx, d, &v_src, w, h, op, b.focal_mm)
        });
        // No matte: the source stands in a slot the kernel never reads.
        let v_depth = view(metres.as_ref().unwrap_or(src));
        let bind = |bgl: &wgpu::BindGroupLayout, entries: &[(u32, wgpu::BindingResource<'_>)]| {
            let entries: Vec<_> = entries
                .iter()
                .map(|(binding, resource)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: resource.clone(),
                })
                .collect();
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-lens-blur"),
                layout: bgl,
                entries: &entries,
            })
        };
        use wgpu::BindingResource::TextureView as T;
        let u = ubuf.as_entire_binding();
        let prep = bind(
            &fx.prep.0,
            &[
                (0, T(&v_src)),
                (1, T(&v_depth)),
                (2, T(&v_info)),
                (3, u.clone()),
                (11, b.spans.as_entire_binding()),
            ],
        );
        let tile = bind(
            &fx.tiles.0,
            &[(4, T(&v_info)), (5, T(&v_tiles)), (3, u.clone())],
        );
        let dilate = bind(
            &fx.dilate.0,
            &[(6, T(&v_tiles)), (5, T(&v_reach)), (3, u.clone())],
        );
        let part = |start: u32| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-lens-blur-part"),
                    contents: bytemuck::cast_slice(&[start, 0u32, 0, 0]),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        };
        let gather = |part: &wgpu::Buffer| {
            bind(
                &fx.gather.0,
                &[
                    (0, T(&v_src)),
                    (1, T(&v_depth)),
                    (4, T(&v_info)),
                    (6, T(&v_reach)),
                    (7, T(&v_atlas)),
                    (8, T(&v_acc)),
                    (3, u.clone()),
                    (12, part.as_entire_binding()),
                    (44, T(&v_aperture)),
                    (45, wgpu::BindingResource::Sampler(&fx.smoothly)),
                    (47, T(&v_both)),
                    (49, T(&v_blocks)),
                ],
            )
        };
        let sprite = |part: &wgpu::Buffer, mask: &wgpu::TextureView| {
            bind(
                &fx.sprite.0,
                &[
                    (0, T(&v_src)),
                    (4, T(&v_info)),
                    (7, T(&v_atlas)),
                    (3, u.clone()),
                    (12, part.as_entire_binding()),
                    (42, T(mask)),
                    (44, T(&v_aperture)),
                    (45, wgpu::BindingResource::Sampler(&fx.smoothly)),
                ],
            )
        };
        let smooth = bind(
            &fx.smooth.0,
            &[
                (4, T(&v_info)),
                (9, T(&v_acc)),
                (8, T(&v_smoothed)),
                (3, u.clone()),
            ],
        );
        let finish = bind(
            &fx.finish.0,
            &[
                (0, T(&v_src)),
                (4, T(&v_info)),
                (9, T(&v_smoothed)),
                (10, T(&v_out)),
                (3, u.clone()),
            ],
        );

        let run = |enc: &mut wgpu::CommandEncoder,
                   pipe: &wgpu::ComputePipeline,
                   group: &wgpu::BindGroup,
                   gx: u32,
                   gy: u32| {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-lens-blur"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(gx.div_ceil(8), gy.div_ceil(8), 1);
        };
        let scene = scene.filter(|s| {
            !s.planes.is_empty()
                && s.planes.len() <= SCENE_LAYERS_MAX
                && s.textures.len() == s.planes.len()
        });
        // A lens that will not trace falls back to Lens shapes.
        let ray = if op.rays > 0 && !op.display_depth {
            fx.ray_lens(ctx, op.bake_key, ray_lens)
        } else {
            None
        };
        let half = op.quality > 0 && ray.is_none() && !op.display_depth;
        let mut enc = ctx.encoder("fx-lens-blur");
        run(&mut enc, &fx.prep.1, &prep, w, h);
        // The Depth view only needs what prep worked out. Ray traced reads
        // the reach too, for how far behind a pixel to look.
        if !op.display_depth && !half && (ray.is_none() || scene.is_none()) {
            run(&mut enc, &fx.tiles.1, &tile, tw * 8, th * 8);
            run(&mut enc, &fx.dilate.1, &dilate, tw, th);
        }
        drop(enc);
        if let Some(rl) = &ray {
            super::lens_blur_rays::trace(
                fx,
                ctx,
                w,
                h,
                op,
                rl,
                scene,
                &u,
                [&v_src, &v_info, &v_reach, &v_depth, &v_acc],
                &bind,
                &run,
            );
        } else if half {
            let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
            let half_buf = uniform(&Params {
                w: hw,
                h: hh,
                tiles_w: hw.div_ceil(TILE),
                tiles_h: hh.div_ceil(TILE),
                max_span: op.max_span_px * 0.5,
                px_per_mm: params.px_per_mm * 0.5,
                corner_sq: params.corner_sq * 0.25,
                ..params
            });
            super::lens_blur_half::gather(
                fx,
                ctx,
                w,
                h,
                op.quality,
                &ubuf,
                &half_buf,
                [
                    &v_src,
                    &v_depth,
                    &v_info,
                    &v_atlas,
                    &v_smoothed,
                    &v_aperture,
                    &v_both,
                ],
                &bind,
                &run,
            );
        } else if !op.display_depth {
            // Bands of rows, a whole number of workgroups tall.
            let per = GATHER_SAMPLES_PER_SUBMIT / (u64::from(w) * GATHER_MAX_SAMPLES).max(1);
            let rows = (u32::try_from(per).unwrap_or(u32::MAX) / 8 * 8).clamp(8, h.max(8));
            let pack = bind(
                &fx.pack.0,
                &[
                    (0, T(&v_src)),
                    (4, T(&v_info)),
                    (46, T(&v_both)),
                    (48, T(&v_blocks)),
                    (3, u.clone()),
                ],
            );
            let mut enc = ctx.encoder("fx-lens-blur-pack");
            run(&mut enc, &fx.pack.1, &pack, w, h);
            drop(enc);
            for y in (0..h).step_by(rows as usize) {
                let at = part(y);
                let mut enc = ctx.encoder("fx-lens-blur-gather");
                run(&mut enc, &fx.gather.1, &gather(&at), w, rows.min(h - y));
                drop(enc);
                ctx.flush();
            }
        }
        if !op.display_depth && !half {
            let mut enc = ctx.encoder("fx-lens-blur-smooth");
            run(&mut enc, &fx.smooth.1, &smooth, w, h);
            drop(enc);
        }
        // Highlights go on after, so the smoothing leaves their edges sharp.
        let mut mask = None;
        if ray.is_none() && !op.display_depth {
            let blocks: u32 = (0..SPRITE_LEVELS)
                .take_while(|&l| l == 0 || (8 << l) as f32 <= op.max_span_px.ceil())
                .map(|l| w.div_ceil(1 << l) * h.div_ceil(1 << l))
                .sum();
            let seen = [&v_src, &v_info];
            let lit = super::lens_blur_half::highlights(fx, ctx, (w, h), &ubuf, seen, &bind);
            let v_mask = view(&lit);
            mask = Some(lit);
            for start in (0..blocks).step_by(SPRITES_PER_SUBMIT as usize) {
                let at = part(start);
                let group = sprite(&at, &v_mask);
                let mut enc = ctx.encoder("fx-lens-blur-sprites");
                let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("fx-lens-blur-sprites"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &v_smoothed,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                rp.set_pipeline(&fx.sprite.1);
                rp.set_bind_group(0, &group, &[]);
                rp.draw(0..6, 0..SPRITES_PER_SUBMIT.min(blocks - start));
                drop(rp);
                drop(enc);
                ctx.flush();
            }
        }
        let mut enc = ctx.encoder("fx-lens-blur-finish");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-lens-blur-finish"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fx.finish.1);
        pass.set_bind_group(0, &finish, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        drop(pass);
        drop(enc);
        for t in [info, tiles, reach, acc, both, blocks, smoothed]
            .into_iter()
            .chain(metres)
            .chain(mask)
        {
            ctx.recycle(t);
        }
        out
    }
}
