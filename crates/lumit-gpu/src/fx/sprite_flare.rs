//! Sprite flare's passes (`fx_sprite_flare.wgsl`): the lights made ready
//! (found in the picture, hidden behind a layer), every instance on every
//! light drawn as one instanced quad, added into a half-float picture, then
//! that picture added to the layer.

use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::OnceLock;

use rayon::join;

use crate::{GpuContext};

use super::blur::BlurParams;
use super::gaussian::{LINES, TILE};
use super::lens_blur::{bind_layout, scratch, Slot};
use super::lens_flare::detect::{DetectParams, DETECT_TILE, TILE_BYTES};
use super::{work_texture, FxEngine};

/// Floats in one instance, as `lumit_core::fx::flare::instances` packs it.
/// This crate never depends on `lumit-core`, so the shape is restated.
pub const INSTANCE_FLOATS: usize = 36;

/// The light slots Bright spots fills: Lens flare's detection finds this
/// many at most.
pub const SPOT_SLOTS: usize = 16;

#[derive(Debug, Clone, Copy)]
pub struct SpotsOp {
    pub threshold: f32,
    pub softness: f32,
    pub use_colour: bool,
    pub colour: [f32; 3],
    /// The most a spot's light is worth.
    pub gain: f32,
    /// Raster pixels per composition pixel.
    pub px_scale: f32,
}

/// Hiding: each light is dimmed by how much of a disc round it this picture
/// covers.
#[derive(Debug, Clone, Copy)]
pub struct HideOp<'a> {
    pub picture: &'a wgpu::Texture,
    /// Luma rather than alpha.
    pub luma: bool,
    /// Raster pixels.
    pub radius: f32,
}

/// Hiding by depth: each light is dimmed by how much of a disc round it is
/// nearer than the light.
#[derive(Debug, Clone, Copy)]
pub struct DepthOp<'a> {
    /// Metres in red.
    pub picture: &'a wgpu::Texture,
    /// How far away the light is, metres.
    pub metres: f32,
    /// Raster pixels.
    pub radius: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct SpriteFlareOp<'a> {
    pub instances: &'a [[f32; INSTANCE_FLOATS]],
    /// Each light: x, y, gain and scale, then its colour and a 0. Ignored
    /// when `spots` finds them instead.
    pub lights: &'a [[f32; 8]],
    /// Raster pixels.
    pub centre: [f32; 2],
    /// Raster pixels; 0 is no fade.
    pub edge_fade: f32,
    pub burn: f32,
    pub defocus: f32,
    pub spots: Option<SpotsOp>,
    pub hide: Option<HideOp<'a>>,
    pub depth: Option<DepthOp<'a>>,
    /// The Texture layer's picture, which an element's Layer texture reads.
    pub layer: Option<&'a wgpu::Texture>,
    /// Every texture an instance can name, one after another, made once:
    /// handed over on the first frame and kept.
    pub textures: &'a [f32],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: f32,
    h: f32,
    centre: [f32; 2],
    edge_fade: f32,
    lights: u32,
    has_layer: u32,
    burn: f32,
    defocus: f32,
    _pad: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LightPass {
    count: u32,
    spots: u32,
    /// 0 no hiding, 1 alpha, 2 luma.
    hide: u32,
    use_colour: u32,
    radius: f32,
    gain: f32,
    w: f32,
    h: f32,
    colour: [f32; 4],
    depth: u32,
    light_m: f32,
    _pad: [u32; 2],
}

pub(super) struct SpriteFlareFx {
    draw: (wgpu::BindGroupLayout, wgpu::RenderPipeline),
    add: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    over: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    soft: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    lights: (wgpu::BindGroupLayout, wgpu::ComputePipeline),
    detect: (wgpu::BindGroupLayout, [wgpu::ComputePipeline; 3]),
    textures: OnceLock<wgpu::Buffer>,
}

/// What the quads are added into before they meet the layer: blendable on
/// every card, whatever the project's depth.
const LIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl SpriteFlareFx {
    pub(super) fn new(device: &wgpu::Device, working: wgpu::TextureFormat) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-sprite-flare"),
            source: wgpu::ShaderSource::Wgsl(super::at_depth(
                working,
                include_str!("../fx_sprite_flare.wgsl"),
            ).into()),
        });
        let draw_bgl = bind_layout(
            device,
            "fx-sprite-flare-draw",
            &[
                (0, Slot::Uniform),
                (1, Slot::Spans),
                (2, Slot::Spans),
                (11, Slot::Spans),
                (12, Slot::Tex),
            ],
            wgpu::ShaderStages::VERTEX_FRAGMENT,
        );
        let layout = |bgl: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-sprite-flare"),
                bind_group_layouts: &[bgl],
                push_constant_ranges: &[],
            })
        };
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let draw_layout = layout(&draw_bgl);
        let draw = || {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fx-sprite-flare-draw"),
                layout: Some(&draw_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("sf_vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("sf_fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: LIGHT_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: add,
                            alpha: add,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                // Never multisampled: draw order alone fixes the sum, so a frame
                // adds up the same every time.
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let compute = |bgl: &wgpu::BindGroupLayout, module: &wgpu::ShaderModule, entry: &str| {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout(bgl)),
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let c = wgpu::ShaderStages::COMPUTE;
        let add_bgl = bind_layout(
            device,
            "fx-sprite-flare-add",
            &[
                (0, Slot::Uniform),
                (3, Slot::Tex),
                (4, Slot::Tex),
                (14, Slot::Tex),
                (5, Slot::Store(working)),
            ],
            c,
        );
        let add_pipe = || compute(&add_bgl, &module, "sf_add");
        let over_bgl = bind_layout(
            device,
            "fx-sprite-flare-over",
            &[(4, Slot::Tex), (15, Slot::Store(LIGHT_FORMAT))],
            c,
        );
        let over_pipe = || compute(&over_bgl, &module, "sf_over");
        let soft_module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-sprite-flare-soft"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../fx_blur.wgsl").into()),
        });
        let soft_bgl = bind_layout(
            device,
            "fx-sprite-flare-soft",
            &[
                (0, Slot::Tex),
                (1, Slot::Tex),
                (2, Slot::Store(LIGHT_FORMAT)),
                (3, Slot::Uniform),
                (4, Slot::Tex),
            ],
            c,
        );
        let soft_pipe = || {
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("blur_pass"),
                layout: Some(&layout(&soft_bgl)),
                module: &soft_module,
                entry_point: Some("blur_pass"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let lights_bgl = bind_layout(
            device,
            "fx-sprite-flare-lights",
            &[
                (6, Slot::Uniform),
                (7, Slot::Spans),
                (8, Slot::Spans),
                (9, Slot::Tex),
                (10, Slot::StorageRw),
                (13, Slot::Tex),
            ],
            c,
        );
        let lights_pipe = || compute(&lights_bgl, &module, "sf_lights");
        let detect_module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-sprite-flare-detect"),
            source: wgpu::ShaderSource::Wgsl(super::lens_flare::DETECT_WGSL.into()),
        });
        let detect_bgl = bind_layout(
            device,
            "fx-sprite-flare-detect",
            &[
                (0, Slot::Tex),
                (1, Slot::StorageRw),
                (2, Slot::StorageRw),
                (3, Slot::Uniform),
            ],
            c,
        );
        let tiles = || compute(&detect_bgl, &detect_module, "detect_tiles");
        let count = || compute(&detect_bgl, &detect_module, "detect_count");
        let pick = || compute(&detect_bgl, &detect_module, "detect_pick");
        let ((draw, (add_pipe, over_pipe)), ((soft_pipe, lights_pipe), (tiles, (count, pick)))) =
            join(
                || join(draw, || join(add_pipe, over_pipe)),
                || {
                    join(
                        || join(soft_pipe, lights_pipe),
                        || join(tiles, || join(count, pick)),
                    )
                },
            );
        Self {
            draw: (draw_bgl, draw),
            add: (add_bgl, add_pipe),
            over: (over_bgl, over_pipe),
            soft: (soft_bgl, soft_pipe),
            lights: (lights_bgl, lights_pipe),
            detect: (detect_bgl, [tiles, count, pick]),
            textures: OnceLock::new(),
        }
    }
}

/// Built on first use: most projects never draw a Sprite flare.
pub(super) type LazySpriteFlare = super::warm::Warm<SpriteFlareFx>;

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

impl FxEngine {
    /// The flare in `op` added to `src`, alpha untouched. With nothing to
    /// draw it hands `src` back as it is.
    pub fn sprite_flare(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &SpriteFlareOp<'_>,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        use wgpu::BindingResource as R;
        use wgpu::BufferUsages as B;
        use wgpu::TextureUsages as U;
        let slots = if op.spots.is_some() {
            SPOT_SLOTS
        } else {
            op.lights.len()
        };
        let Ok(count) = u32::try_from(op.instances.len() * slots) else {
            return src.clone();
        };
        if count == 0 || w == 0 || h == 0 {
            return src.clone();
        }
        let (device, working) = (ctx.device.clone(), ctx.working());
        let Some(fx) = self.sprite_flare.get_or_start(self.stands_in(), move || {
            SpriteFlareFx::new(&device, working)
        }) else {
            return src.clone();
        };
        let buffer = |label, contents: &[u8], usage| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let texels = fx.textures.get_or_init(|| {
            let data: &[f32] = if op.textures.is_empty() {
                &[0.0]
            } else {
                op.textures
            };
            buffer(
                "fx-sprite-flare-textures",
                bytemuck::cast_slice(data),
                B::STORAGE,
            )
        });
        let params = buffer(
            "fx-sprite-flare-params",
            bytemuck::bytes_of(&Params {
                w: w as f32,
                h: h as f32,
                centre: op.centre,
                edge_fade: op.edge_fade,
                lights: slots as u32,
                has_layer: u32::from(op.layer.is_some()),
                burn: op.burn,
                defocus: op.defocus,
                _pad: [0.0; 3],
            }),
            B::UNIFORM,
        );
        let instances = buffer(
            "fx-sprite-flare-instances",
            bytemuck::cast_slice(op.instances),
            B::STORAGE,
        );
        let mut given = op.lights.to_vec();
        given.resize(slots.max(1), [0.0; 8]);
        let given = buffer(
            "fx-sprite-flare-given",
            bytemuck::cast_slice(&given),
            B::STORAGE,
        );
        let found = buffer(
            "fx-sprite-flare-found",
            bytemuck::cast_slice(&[[0.0f32; 8]; SPOT_SLOTS]),
            B::STORAGE,
        );
        let lights = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-sprite-flare-lights"),
            size: (slots.max(1) * 32) as u64,
            usage: B::STORAGE,
            mapped_at_creation: false,
        });
        let spots = op.spots.unwrap_or(SpotsOp {
            threshold: 0.0,
            softness: 0.0,
            use_colour: false,
            colour: [1.0; 3],
            gain: 0.0,
            px_scale: 1.0,
        });
        let light_pass = buffer(
            "fx-sprite-flare-light-pass",
            bytemuck::bytes_of(&LightPass {
                count: slots as u32,
                spots: u32::from(op.spots.is_some()),
                hide: op.hide.map_or(0, |h| if h.luma { 2 } else { 1 }),
                use_colour: u32::from(spots.use_colour),
                radius: op
                    .hide
                    .map(|h| h.radius)
                    .or(op.depth.map(|d| d.radius))
                    .unwrap_or(0.0)
                    .max(0.0),
                gain: spots.gain,
                w: w as f32,
                h: h as f32,
                colour: [spots.colour[0], spots.colour[1], spots.colour[2], 0.0],
                depth: u32::from(op.depth.is_some()),
                light_m: op.depth.map_or(0.0, |d| d.metres),
                _pad: [0; 2],
            }),
            B::UNIFORM,
        );
        let light = scratch(
            ctx,
            w,
            h,
            LIGHT_FORMAT,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
            "fx-sprite-flare-light",
        );
        let out = work_texture(ctx, w, h, "fx-sprite-flare-out");
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (v_src, v_light, v_out) = (view(src), view(&light), view(&out));
        let v_hide = view(op.hide.map_or(src, |h| h.picture));
        let v_depth = view(op.depth.map_or(src, |d| d.picture));
        let v_layer = view(op.layer.unwrap_or(src));
        let group = |layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-sprite-flare"),
                layout,
                entries,
            })
        };
        let mut enc = ctx.encoder("fx-sprite-flare");
        let pass = |enc: &mut wgpu::CommandEncoder,
                    pipe: &wgpu::ComputePipeline,
                    bind: &wgpu::BindGroup,
                    n: [u32; 2]| {
            let mut p = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-sprite-flare"),
                timestamp_writes: None,
            });
            p.set_pipeline(pipe);
            p.set_bind_group(0, bind, &[]);
            p.dispatch_workgroups(n[0], n[1], 1);
        };
        if let Some(s) = op.spots {
            let (tx, ty) = (w.div_ceil(DETECT_TILE), h.div_ceil(DETECT_TILE));
            let detect = buffer(
                "fx-sprite-flare-detect",
                bytemuck::bytes_of(&DetectParams {
                    w,
                    h,
                    tiles_x: tx,
                    tiles_y: ty,
                    threshold: s.threshold,
                    softness: s.softness,
                    use_source_colour: u32::from(s.use_colour),
                    invert: 0,
                    tint: [1.0; 3],
                    max_lights: 0,
                    scale: s.px_scale,
                    pad: [0; 3],
                }),
                B::UNIFORM,
            );
            let tiles = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-sprite-flare-tiles"),
                size: u64::from(tx * ty) * TILE_BYTES,
                usage: B::STORAGE,
                mapped_at_creation: false,
            });
            let bind = group(
                &fx.detect.0,
                &[
                    entry(0, R::TextureView(&v_src)),
                    entry(1, tiles.as_entire_binding()),
                    entry(2, found.as_entire_binding()),
                    entry(3, detect.as_entire_binding()),
                ],
            );
            let [tiles, count, pick] = &fx.detect.1;
            pass(&mut enc, tiles, &bind, [tx, ty]);
            pass(&mut enc, count, &bind, [tx.div_ceil(8), ty.div_ceil(8)]);
            pass(&mut enc, pick, &bind, [1, 1]);
        }
        let bind = group(
            &fx.lights.0,
            &[
                entry(6, light_pass.as_entire_binding()),
                entry(7, given.as_entire_binding()),
                entry(8, found.as_entire_binding()),
                entry(9, R::TextureView(&v_hide)),
                entry(10, lights.as_entire_binding()),
                entry(13, R::TextureView(&v_depth)),
            ],
        );
        pass(
            &mut enc,
            &fx.lights.1,
            &bind,
            [(slots as u32).div_ceil(64), 1],
        );
        let draw_group = group(
            &fx.draw.0,
            &[
                entry(0, params.as_entire_binding()),
                entry(1, instances.as_entire_binding()),
                entry(2, lights.as_entire_binding()),
                entry(11, texels.as_entire_binding()),
                entry(12, R::TextureView(&v_layer)),
            ],
        );
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fx-sprite-flare-draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &v_light,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        rp.set_pipeline(&fx.draw.1);
        rp.set_bind_group(0, &draw_group, &[]);
        rp.draw(0..6, 0..count);
        drop(rp);
        let soft = if op.defocus > 0.0 {
            let half = |label| {
                scratch(
                    ctx,
                    w,
                    h,
                    LIGHT_FORMAT,
                    U::STORAGE_BINDING | U::TEXTURE_BINDING,
                    label,
                )
            };
            let over = half("fx-sprite-flare-over");
            let v_over = view(&over);
            let over_group = group(
                &fx.over.0,
                &[
                    entry(4, R::TextureView(&v_light)),
                    entry(15, R::TextureView(&v_over)),
                ],
            );
            pass(
                &mut enc,
                &fx.over.1,
                &over_group,
                [w.div_ceil(8), h.div_ceil(8)],
            );
            if ctx.working() == wgpu::TextureFormat::Rgba8Unorm {
                let v_across = view(&half("fx-sprite-flare-across"));
                let (sigma, reach) = super::gaussian::spread(op.defocus);
                for (dir, from, to, n) in [
                    (
                        [1.0, 0.0],
                        &v_over,
                        &v_across,
                        [w.div_ceil(TILE), h.div_ceil(LINES)],
                    ),
                    (
                        [0.0, 1.0],
                        &v_across,
                        &v_over,
                        [w.div_ceil(LINES), h.div_ceil(TILE)],
                    ),
                ] {
                    let p = BlurParams {
                        dir,
                        radius: reach,
                        sigma,
                        edge: 0,
                        mix_amt: 1.0,
                        matte_on: 0.0,
                        from_x: 0.0,
                        field: [[0.0; 4]; 3],
                    };
                    let p = buffer("fx-sprite-flare-soft", bytemuck::bytes_of(&p), B::UNIFORM);
                    let g = group(
                        &fx.soft.0,
                        &[
                            entry(0, R::TextureView(from)),
                            entry(1, R::TextureView(from)),
                            entry(2, R::TextureView(to)),
                            entry(3, p.as_entire_binding()),
                            entry(4, R::TextureView(from)),
                        ],
                    );
                    pass(&mut enc, &fx.soft.1, &g, n);
                }
                Some(over)
            } else {
                // Closed first: only one encoder may be open at a time.
                drop(enc);
                let made = self.gauss(
                    ctx,
                    &over,
                    w,
                    h,
                    &super::gaussian::Gauss {
                        orig: &over,
                        radius_px: op.defocus,
                        edge: 0,
                        mix: 1.0,
                        channels: [1.0; 4],
                    },
                );
                ctx.recycle(over);
                enc = ctx.encoder("fx-sprite-flare-add");
                Some(made)
            }
        } else {
            None
        };
        let v_soft = view(soft.as_ref().unwrap_or(&light));
        let add_group = group(
            &fx.add.0,
            &[
                entry(0, params.as_entire_binding()),
                entry(3, R::TextureView(&v_src)),
                entry(4, R::TextureView(&v_light)),
                entry(14, R::TextureView(&v_soft)),
                entry(5, R::TextureView(&v_out)),
            ],
        );
        pass(
            &mut enc,
            &fx.add.1,
            &add_group,
            [w.div_ceil(8), h.div_ceil(8)],
        );
        drop(enc);
        if let Some(soft) = soft {
            ctx.recycle(soft);
        }
        out
    }
}
