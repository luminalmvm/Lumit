//! Volumetric light: the comp's lights seen in the air, laid over its 3D
//! layers. Not an effect: the realiser runs it once a comp's 3D layers are
//! composited, and only when a light shows in the air.
//!
//! The maths lives in `lumit_core::haze`, the oracle this kernel is compared
//! against.

use crate::own_shader::OwnShaders as _;

use super::lighting::casters::{self, ShadowCasters};
use super::lighting::maps::map_layout;
use super::lighting::{air_params, LightingLight};
use super::{work_texture, FxEngine};
use crate::mesh::shadow::ShadowMaps;
use crate::GpuContext;

mod boxes;
mod embers;
pub mod lens;

use boxes::{BoxFx, BoxPipelines, Boxes, Spare};
use embers::EmberFx;
use lens::{wide_texture, HazeLens, LensFx};

/// How many steps a ray takes, as the oracle's `STEPS`.
pub const STEPS: u32 = 48;

/// One light's haze, the oracle's `HazeLook` restated: Volumetric, Haze
/// density, Height falloff, Forward scatter and Noise in percent, Noise size
/// and how far the noise has drifted in comp pixels. Its colour is already in
/// the light's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Haze {
    pub amount: f32,
    pub density: f32,
    pub falloff: f32,
    pub scatter: f32,
    pub noise: f32,
    pub noise_size: f32,
    pub drift: f32,
}

/// The most boxes of smoke one walk takes. A comp with more walks again.
pub const MAX_VOLUMES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeLook {
    /// The box's nought to one to comp pixels: three axes, then its corner.
    pub from_box: [[f32; 3]; 4],
    /// How much a density of one dims per comp pixel.
    pub thickness: f32,
    pub smoke: [f32; 3],
    /// How much its shadows count, nought to one.
    pub shadow: f32,
    pub detail: f32,
    pub detail_cells: f32,
    pub forward: f32,
    pub bleed: f32,
    pub fill: f32,
    pub fire_low: [f32; 3],
    pub fire_high: [f32; 3],
    pub fire_gain: f32,
    pub fire_start: f32,
    pub fire_contrast: f32,
    pub fire_opacity: f32,
    pub white_hot: f32,
    /// How strongly its flames light the gas round them.
    pub fire_light: f32,
    pub base: [f32; 3],
    pub base_gain: f32,
    /// How wide an ember is, in comp pixels at the picture plane.
    pub ember_size: f32,
    pub ember_gain: f32,
    /// How long a streak an ember leaves, seconds of the gas's own time.
    pub ember_trail: f32,
    pub clock: f32,
    /// How far in from its sides gas thins out, a share of the box. Nought for
    /// none, and two thirds more at the top.
    pub fade: f32,
}

/// One box of smoke: its look, and a 3D field of density in red and heat in
/// green, on the card.
#[derive(Clone)]
pub struct VolumeOp {
    pub fields: wgpu::Texture,
    pub flow: Option<VolumeFlow>,
    pub look: VolumeLook,
}

#[derive(Clone)]
pub struct VolumeFlow {
    pub maps: [wgpu::Texture; 2],
    pub turns: f32,
    pub rooms: wgpu::Buffer,
    /// Its embers, once any have been born.
    pub embers: Option<wgpu::Buffer>,
}

/// Where the haze is seen from and the lights that show in it, all in comp
/// pixels: the oracle's `HazeView` plus what the raster needs.
#[derive(Clone)]
pub struct HazeOp {
    pub eye: [f32; 3],
    /// The camera's right, down-the-picture and forward axes.
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub zoom: f32,
    pub comp: (f32, f32),
    /// Raster pixels per comp pixel.
    pub scale: f32,
    /// The clip w the depth texture is counted from.
    pub near: f32,
    /// The sphere the lit haze is kept inside.
    pub centre: [f32; 3],
    pub radius: f32,
    pub lights: Vec<(LightingLight, Haze)>,
    pub volumes: Vec<VolumeOp>,
    pub lens: Option<HazeLens>,
    /// The depth of the layers that take no shadow, if any don't.
    pub no_shadow: Option<wgpu::Texture>,
    pub sparks: bool,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct HazeParams {
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    sphere: [f32; 4],
    view: [f32; 4],
    look: [[f32; 4]; super::lighting::MAX_LIT_LIGHTS],
    grain: [[f32; 4]; super::lighting::MAX_LIT_LIGHTS],
}

pub(super) struct HazeFx {
    module: wgpu::ShaderModule,
    march_layout: wgpu::BindGroupLayout,
    march: [std::sync::OnceLock<wgpu::ComputePipeline>; 2],
    /// The same walk into half floats whatever the project's depth, for boxes.
    wide_layout: wgpu::BindGroupLayout,
    boxes: BoxFx,
    embers: std::sync::OnceLock<EmberFx>,
    lens: std::sync::OnceLock<LensFx>,
    apply_layout: wgpu::BindGroupLayout,
    apply: wgpu::ComputePipeline,
}

struct HazeTextures {
    takes_all: wgpu::TextureView,
    no_middle: wgpu::Texture,
    noise: std::sync::Mutex<Option<wgpu::TextureView>>,
    spare: Spare,
}

#[derive(Default)]
pub(super) struct HazeSlot {
    ready: std::sync::OnceLock<HazeFx>,
    textures: std::sync::OnceLock<HazeTextures>,
}

impl HazeSlot {
    pub(super) fn drop_textures(&mut self) {
        self.textures.take();
    }

    pub(super) fn let_go_of_noise(&self) {
        if let Some(Ok(mut noise)) = self.textures.get().map(|t| t.noise.lock()) {
            *noise = None;
        }
    }

    pub(super) fn boxes_ahead(&self, ctx: &GpuContext) {
        let fx = self.get(ctx);
        fx.boxes(ctx, false);
        fx.boxes(ctx, true);
        fx.embers(ctx);
    }

    fn textures(&self, ctx: &GpuContext) -> &HazeTextures {
        self.textures.get_or_init(|| HazeTextures::new(ctx))
    }

    fn get(&self, ctx: &GpuContext) -> &HazeFx {
        self.ready.get_or_init(|| HazeFx::new(ctx))
    }
}

impl HazeFx {
    fn new(ctx: &GpuContext) -> Self {
        let (device, working) = (&ctx.device, ctx.working());
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let tex = |binding: u32, filterable: bool, dim: wgpu::TextureViewDimension| {
            entry(
                binding,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable },
                    view_dimension: dim,
                    multisampled: false,
                },
            )
        };
        let uniform = |binding: u32| {
            entry(
                binding,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            )
        };
        let store = entry(
            2,
            wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: working,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
        );
        use wgpu::TextureViewDimension as D;
        let mut entries = vec![
            tex(1, false, D::D2),
            store,
            uniform(3),
            tex(4, true, D::D2Array),
            entry(
                5,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            uniform(6),
        ];
        entries.extend(map_layout((8, 15), wgpu::ShaderStages::COMPUTE));
        entries.extend(casters::layout(17, wgpu::ShaderStages::COMPUTE));
        let march_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-haze-march-layout"),
            entries: &entries,
        });
        let wide = |binding| {
            entry(
                binding,
                wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba16Float,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
            )
        };
        entries[1] = wide(20);
        entries.push(wide(23));
        let wide_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-haze-wide-layout"),
            entries: &entries,
        });
        let apply_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-haze-apply-layout"),
            entries: &[
                tex(0, false, D::D2),
                tex(1, false, D::D2),
                store,
                uniform(6),
                tex(7, false, D::D2),
                tex(22, false, D::D2),
                tex(24, false, D::D2),
            ],
        });
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-haze"),
            source: wgpu::ShaderSource::Wgsl(
                super::at_depth(
                    working,
                    concat!(
                        include_str!("../fx_noise_core.wgsl"),
                        include_str!("../light_core.wgsl"),
                        include_str!("../shadow_core.wgsl"),
                        include_str!("../environment_core.wgsl"),
                        include_str!("../fx_lighting.wgsl"),
                        include_str!("../fx_volumetric.wgsl"),
                        include_str!("../fx_volumetric_boxes.wgsl")
                    ),
                )
                .into(),
            ),
        });
        Self {
            apply: haze_pipeline(ctx, &module, &[&apply_layout], "haze_apply"),
            module,
            march: Default::default(),
            boxes: BoxFx::new(device),
            embers: Default::default(),
            lens: Default::default(),
            march_layout,
            wide_layout,
            apply_layout,
        }
    }

    fn march(&self, ctx: &GpuContext, many: bool) -> &wgpu::ComputePipeline {
        self.march[usize::from(many)].get_or_init(|| {
            let layouts = [&self.march_layout, &self.boxes.march_layout];
            let options = wgpu::PipelineCompilationOptions {
                constants: &casters::variant(many),
                zero_initialize_workgroup_memory: false,
            };
            let layout = ctx.effect_layout("haze_march", &layouts);
            let [march] =
                crate::compiling::kernels(ctx, &options, [("haze_march", &self.module, &layout)]);
            march
        })
    }

    fn lens(&self, ctx: &GpuContext) -> &LensFx {
        self.lens.get_or_init(|| LensFx::new(ctx))
    }

    fn embers(&self, ctx: &GpuContext) -> &EmberFx {
        self.embers.get_or_init(|| EmberFx::new(ctx))
    }

    fn boxes(&self, ctx: &GpuContext, many: bool) -> &BoxPipelines {
        (self.boxes).pipes(ctx, &self.module, &self.wide_layout, many)
    }
}

#[cfg(any(
    target_os = "macos",
    all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
))]
pub(super) fn build(ctx: &GpuContext, slot: &HazeSlot) {
    let fx = slot.get(ctx);
    fx.boxes(ctx, false);
    fx.boxes(ctx, true);
    fx.embers(ctx);
    fx.lens(ctx);
    fx.march(ctx, false);
    fx.march(ctx, true);
}

fn haze_pipeline(
    ctx: &GpuContext,
    module: &wgpu::ShaderModule,
    layouts: &[&wgpu::BindGroupLayout],
    entry: &str,
) -> wgpu::ComputePipeline {
    let layout = ctx.effect_layout(entry, layouts);
    ctx.compute_pipeline_uncleared(entry, Some(&layout), module, entry)
}

impl HazeTextures {
    fn new(ctx: &GpuContext) -> Self {
        Self {
            noise: Default::default(),
            spare: Spare::new(ctx),
            no_middle: wide_texture(ctx, "fx-haze-no-middle", 1, 1),
            takes_all: ctx
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("fx-haze-takes-all"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default()),
        }
    }

    fn noise(&self, ctx: &GpuContext) -> wgpu::TextureView {
        let mut noise = self
            .noise
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        noise
            .get_or_insert_with(|| super::smoke::noise::fine(ctx))
            .clone()
    }
}

fn v4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

const WALKED_CELL_PX: f32 = 4.0;
const COARSEST: u32 = 4;

fn march_step(op: &HazeOp) -> u32 {
    let shows = op.lights.iter().any(|(_, h)| h.amount > 0.0);
    let most = if shows || op.volumes.is_empty() {
        2
    } else {
        COARSEST
    };
    let eye = glam::Vec3::from(op.eye);
    let cell_px = |v: &VolumeOp| {
        let [x, y, z, at] = v.look.from_box.map(glam::Vec3::from);
        let away = (at + (x + y + z) * 0.5 - eye).length().max(op.zoom * 0.05);
        let size = v.fields.size();
        let cells = [size.width, size.height, size.depth_or_array_layers];
        let least = [x, y, z]
            .iter()
            .zip(cells)
            .map(|(side, n)| side.length() / n.max(1) as f32)
            .fold(f32::INFINITY, f32::min);
        least * op.zoom / away * op.scale
    };
    let least = op.volumes.iter().map(cell_px).fold(f32::INFINITY, f32::min);
    ((least / WALKED_CELL_PX) as u32).clamp(1, most)
}

fn tent(op: &HazeOp) -> f32 {
    let shows = op.lights.iter().any(|(_, h)| h.amount > 0.0);
    if shows || op.volumes.is_empty() {
        2.0
    } else {
        1.5
    }
}

fn view_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

impl FxEngine {
    /// A depth picture with nothing in it, as the compositor leaves one with no
    /// 3D layers.
    #[must_use]
    pub fn far_depth(&self, ctx: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
        let far = half::f16::MAX.to_f32();
        super::common::upload_linear_f32(ctx, &[far, 0.0, 0.0, 1.0].repeat((w * h) as usize), w, h)
    }

    fn haze_uniform(ctx: &GpuContext, op: &HazeOp, to_sparks: bool) -> wgpu::Buffer {
        use wgpu::util::DeviceExt;
        let mut look = [[0.0; 4]; super::lighting::MAX_LIT_LIGHTS];
        let mut grain = look;
        for ((l, p), (_, h)) in look.iter_mut().zip(grain.iter_mut()).zip(&op.lights) {
            *l = [h.amount, h.density, h.scatter, h.noise];
            *p = [h.noise_size, h.drift, h.falloff, 0.0];
        }
        grain[1][3] = tent(op);
        grain[2][3] = f32::from(lens::widest(op).is_some());
        grain[3][3] = f32::from(to_sparks);
        ctx.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-haze-params"),
                contents: bytemuck::bytes_of(&HazeParams {
                    eye: v4(op.eye, op.zoom),
                    right: v4(op.right, op.comp.0),
                    up: v4(op.up, op.comp.1),
                    forward: v4(op.forward, op.scale),
                    sphere: v4(op.centre, op.radius),
                    view: [
                        op.near,
                        march_step(op) as f32,
                        STEPS as f32,
                        op.volumes.len().min(MAX_VOLUMES) as f32,
                    ],
                    look,
                    grain,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            })
    }

    /// The light the haze scatters towards the eye and how much of what is
    /// behind is left. `depth` is the scene's clip w less [`HazeOp::near`], as
    /// [`crate::Compositor::composite_depth`] makes it.
    /// `casters` and the models' `maps` cut the lights that cast shadows.
    pub fn haze_scatter(
        &self,
        ctx: &GpuContext,
        depth: &wgpu::Texture,
        op: &HazeOp,
        casters: Option<&ShadowCasters>,
        maps: Option<&ShadowMaps>,
    ) -> wgpu::Texture {
        self.scattered(ctx, depth, op, casters, maps, &[false])
            .swap_remove(0)
    }

    fn scattered(
        &self,
        ctx: &GpuContext,
        depth: &wgpu::Texture,
        op: &HazeOp,
        casters: Option<&ShadowCasters>,
        maps: Option<&ShadowMaps>,
        walks: &[bool],
    ) -> Vec<wgpu::Texture> {
        use wgpu::util::DeviceExt;
        let fx = self.haze.get(ctx);
        let textures = self.haze.textures(ctx);
        let step = march_step(op);
        let (w, h) = (depth.width().div_ceil(step), depth.height().div_ceil(step));
        let volumes = &op.volumes[..op.volumes.len().min(MAX_VOLUMES)];
        let lens = lens::widest(op);
        let lights: Vec<LightingLight> = op.lights.iter().map(|(l, _)| *l).collect();
        let pbuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-haze-lights"),
                contents: &air_params(&lights, casters, maps),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let array = casters.map_or(&self.lighting.empty, |c| &c.texture);
        let v_array = array.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let v_depth = depth.create_view(&Default::default());
        let v_maps = self.lighting.map_views(maps);
        let walk = |&to_sparks: &bool| {
            let out = if volumes.is_empty() {
                work_texture(ctx, w, h, "fx-haze-scatter")
            } else {
                wide_texture(ctx, "fx-haze-scatter-wide", w, h)
            };
            let middle = lens.map(|_| wide_texture(ctx, "fx-haze-middle", w, h));
            let v_middle = middle
                .as_ref()
                .unwrap_or(&textures.no_middle)
                .create_view(&Default::default());
            let v_out = out.create_view(&Default::default());
            let hbuf = Self::haze_uniform(ctx, op, to_sparks);
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&v_depth),
                },
                wgpu::BindGroupEntry {
                    binding: if volumes.is_empty() { 2 } else { 20 },
                    resource: wgpu::BindingResource::TextureView(&v_out),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: pbuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&v_array),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.lighting.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: hbuf.as_entire_binding(),
                },
            ];
            entries.extend(self.lighting.map_entries((8, 15), &v_maps, maps));
            entries.extend(casters::entries(17, casters, &self.lighting.no_casters));
            if !volumes.is_empty() {
                entries.push(view_entry(23, &v_middle));
            }
            let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-haze-march"),
                layout: if volumes.is_empty() {
                    &fx.march_layout
                } else {
                    &fx.wide_layout
                },
                entries: &entries,
            });
            (out, middle, bind)
        };
        let made: Vec<_> = walks.iter().map(walk).collect();
        let boxes = Boxes::new(ctx, &fx.boxes, textures, volumes, op.no_shadow.as_ref());
        let many = ShadowCasters::many(casters);
        let pipes = (!volumes.is_empty()).then(|| fx.boxes(ctx, many));
        let mut enc = ctx.encoder("fx-haze-march");
        if let Some(pipes) = pipes {
            boxes.prepare(&mut enc, pipes, &made[0].2, volumes);
        }
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-haze-march"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipes.map_or_else(|| fx.march(ctx, many), |p| &p.march));
            pass.set_bind_group(1, &boxes.march, &[]);
            for (_, _, bind) in &made {
                pass.set_bind_group(0, bind, &[]);
                pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            }
        }
        drop(enc);
        boxes.give_back(textures);
        made.into_iter()
            .zip(walks)
            .map(|((out, middle, _), &to_sparks)| match (lens, &middle) {
                (Some(lens), Some(middle)) => {
                    let seen = (&out, middle, depth);
                    fx.lens(ctx).blurred(ctx, seen, op, lens, to_sparks)
                }
                _ => out,
            })
            .collect()
    }

    /// `frame` with the haze laid over it: dimmed by what the haze takes
    /// away, and the light it scatters added. `frame` and `depth` are the
    /// same size.
    pub fn haze(
        &self,
        ctx: &GpuContext,
        frame: &wgpu::Texture,
        depth: &wgpu::Texture,
        op: &HazeOp,
        casters: Option<&ShadowCasters>,
        maps: Option<&ShadowMaps>,
    ) -> wgpu::Texture {
        let walks: &[bool] = if op.sparks { &[false, true] } else { &[false] };
        let scatter = self.scattered(ctx, depth, op, casters, maps, walks);
        let textures = self.haze.textures(ctx);
        let fx = self.haze.get(ctx);
        let (w, h) = (frame.width(), frame.height());
        let out = work_texture(ctx, w, h, "fx-haze-out");
        let hbuf = Self::haze_uniform(ctx, op, false);
        let ahead = scatter.get(1).unwrap_or(&textures.no_middle);
        let views =
            [frame, depth, &out, &scatter[0], ahead].map(|t| t.create_view(&Default::default()));
        let alight: Vec<&VolumeOp> = op
            .volumes
            .iter()
            .take(MAX_VOLUMES)
            .filter(|v| {
                let any = v.flow.as_ref().is_some_and(|f| f.embers.is_some());
                any && v.look.ember_gain > 0.0 && v.look.ember_size > 0.0
            })
            .collect();
        let embers = (!alight.is_empty()).then(|| fx.embers(ctx).drawn(ctx, depth, op, &alight));
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-haze-apply"),
            layout: &fx.apply_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&views[2]),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: hbuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&views[3]),
                },
                view_entry(22, embers.as_ref().unwrap_or(&textures.takes_all)),
                view_entry(24, &views[4]),
            ],
        });
        let mut enc = ctx.encoder("fx-haze-apply");
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-haze-apply"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&fx.apply);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        drop(enc);
        out
    }
}

#[cfg(test)]
mod tests;
