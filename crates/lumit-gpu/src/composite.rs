//! The compositor seed (evaluator v0): transformed, opacity-blended layer
//! quads rendered bottom-up into the linear fp16 working format.
//!
//! In plain terms: each layer is a picture on a piece of glass; the
//! compositor stacks the glass. Position/scale/rotation move the glass (as a
//! full 4×4 matrix so 3D later needs no rewrite), opacity fades it, and the
//! stacking maths happens in linear light where "add two lights" is physically
//! correct — the same working format the colour golden test locks.

use crate::{ColourEngine, GpuContext};
use glam::Mat4;

mod accumulation;
mod cut;
mod display;
mod gas;
mod join;
mod kept;
mod motion_blur;
pub mod order;
mod pipelines;

/// Premultiplied "over": the alpha component of every composite blend state,
/// and the colour component of Normal.
const OVER: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::One,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LayerUniform {
    matrix: [[f32; 4]; 4],
    /// opacity, use_matte, matte_luma, matte_inverted
    params: [f32; 4],
    /// comp target size (xy) + padding
    target: [f32; 4],
    /// x: the clip z a layer cut by depth draws at, y: how many corners of
    /// `piece` a piece of a layer draws, 0 for every other draw
    cut: [f32; 4],
    /// A piece's corners in the layer's own 0..1 space, two to a row.
    piece: [[f32; 4]; PIECE_CORNERS / 2],
}

/// Composite operator (docs/06-RENDER-PIPELINE.md §blend). Normal / Add /
/// Multiply are fixed-function linear blends; the rest are shader-computed
/// from a destination snapshot (the full After Effects set, T24).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blend {
    #[default]
    Normal,
    Add,
    Multiply,
    /// The sum of two premultiplied pictures, alpha and all: one half of a
    /// crossfade laid on the other, each at its own share of the whole. Add
    /// sums the light and lets the alpha lie over, as a light on a surface
    /// does. This sums both, so two opaque halves make an opaque picture. No
    /// layer can choose it. A Sequence layer's dissolve draws with it where
    /// a composition is one of the two clips.
    Plus,
    /// Shader-computed via the dst snapshot (perceptual — 06 §blend domains).
    Screen,
    Overlay,
    SoftLight,
    HardLight,
    /// Per-channel max/min: domain-invariant, computed in linear (06 §blend
    /// domains) — snapshot path so opacity and mattes mix correctly.
    Lighten,
    Darken,
    /// dst − src per channel, clamped at black — the photographic subtract
    /// (GEN-1), computed in linear (Add's darkening twin). Snapshot
    /// path so opacity and mattes mix correctly.
    Subtract,
    // The rest of the After Effects set (T24): all snapshot-computed,
    // in the encoded (display-referred) domain to match AE's 8/16-bit look.
    ColourBurn,
    LinearBurn,
    DarkerColour,
    ColourDodge,
    LighterColour,
    LinearLight,
    VividLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Divide,
    Hue,
    Saturation,
    Colour,
    Luminosity,
}

impl Blend {
    fn uses_snapshot(self) -> bool {
        !matches!(
            self,
            Blend::Normal | Blend::Add | Blend::Multiply | Blend::Plus
        )
    }

    /// Shader selector (composite.wgsl blend_encoded / fs_layer_snapshot).
    /// The float ids are private to the GPU crate (not persisted), so they may
    /// be reassigned freely — the persisted key is `lumit_eval::blend_tag`.
    fn snapshot_mode(self) -> f32 {
        match self {
            Blend::Screen => 0.0,
            Blend::Overlay => 1.0,
            Blend::SoftLight => 2.0,
            Blend::HardLight => 3.0,
            Blend::Lighten => 4.0,
            Blend::Darken => 5.0,
            Blend::Subtract => 6.0,
            Blend::ColourBurn => 7.0,
            Blend::LinearBurn => 8.0,
            Blend::DarkerColour => 9.0,
            Blend::ColourDodge => 10.0,
            Blend::LighterColour => 11.0,
            Blend::VividLight => 12.0,
            Blend::LinearLight => 13.0,
            Blend::PinLight => 14.0,
            Blend::HardMix => 15.0,
            Blend::Difference => 16.0,
            Blend::Exclusion => 17.0,
            Blend::Divide => 18.0,
            Blend::Hue => 19.0,
            Blend::Saturation => 20.0,
            Blend::Colour => 21.0,
            Blend::Luminosity => 22.0,
            Blend::Normal | Blend::Add | Blend::Multiply | Blend::Plus => -1.0,
        }
    }
}

const CUT_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// A depth-cut layer's clip z, in clip w: the nearest it can be to the eye.
const CUT_NEAR: f32 = 1e-4;
/// How much nearer each flush layer below draws a depth-cut layer, as a share
/// of its distance: eight steps of a float, so 255 of them still move it
/// under a fiftieth of a percent.
const CUT_LIFT: f32 = 1.0 / 1_048_576.0;
const CUT_PLANES: usize = 6;
pub const PIECE_CORNERS: usize = 4 + CUT_PLANES;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cut {
    /// Only this convex part of the layer draws: its first `count` corners,
    /// in the layer's own 0..1 space.
    Piece {
        corners: [[f32; 2]; PIECE_CORNERS],
        count: usize,
    },
    Depth(f32),
}

#[derive(Clone)]
pub struct MatteInput<'a> {
    /// The matte layer rendered alone at comp size (linear fp16).
    pub texture: &'a wgpu::Texture,
    pub luma: bool,
    pub inverted: bool,
}

#[derive(Clone)]
pub struct CompositeLayer<'a> {
    /// Linear-light texture (run sources through ColourEngine::linearise).
    pub texture: &'a wgpu::Texture,
    /// Layer-pixel size the transform applies to (usually the texture size).
    pub size: (f32, f32),
    /// Comp-space placement: position of the layer's anchor in comp pixels,
    /// anchor point in layer pixels, scale in percent, rotation in degrees.
    pub position: (f32, f32),
    pub anchor: (f32, f32),
    pub scale: (f32, f32),
    pub rotation_deg: f32,
    /// 0..100 (UI percent; folded to 0..1 in the uniform).
    pub opacity: f32,
    pub matte: Option<MatteInput<'a>>,
    pub blend: Blend,
    /// 2.5D placement: z position and x/y rotations, honoured when
    /// the comp provides a camera.
    pub z: f32,
    pub rotation_x_deg: f32,
    pub rotation_y_deg: f32,
    pub three_d: bool,
    /// Layer-space mask coverage (alpha channel), for GPU-sourced layers
    /// whose masks cannot be applied CPU-side. None = fully visible.
    pub layer_mask: Option<&'a wgpu::Texture>,
    /// A parent placement multiplied in front of this layer's own (collapsed
    /// Precomp layers, docs/06 §1.4): the inner layer places in its nested
    /// comp's pixels, then `pre` carries it into the parent comp's pixels.
    /// Column-major 4×4 from [`place_matrix`]. None = placed directly.
    pub pre: Option<[[f32; 4]; 4]>,
    /// The picture's colour already has its alpha in it, as anything the
    /// compositor or an effect stack made does. Off for a source's own pixels.
    pub premultiplied: bool,
}

/// One sub-frame placement for per-layer motion blur (docs/06 §4): the
/// layer's own transform re-evaluated at one shutter sample time. The layer's
/// SAME texture is drawn at each of these placements and the draws averaged
/// ([`Compositor::motion_blur_average`]), so the layer smears along its own
/// motion. The layer's `three_d` and camera are the same for every sample and
/// are passed to the averaging helper separately.
#[derive(Debug, Clone, Copy)]
pub struct MbSample {
    pub position: (f32, f32),
    pub anchor: (f32, f32),
    pub scale: (f32, f32),
    pub rotation_deg: f32,
    pub z: f32,
    pub rotation_x_deg: f32,
    pub rotation_y_deg: f32,
    /// Where this copy's parents put it, and for a 3D layer how far the
    /// camera has moved since the frame. `None` draws it inside the layer's
    /// own `pre`.
    pub pre: Option<[[f32; 4]; 4]>,
}

/// A layer transform as a comp-pixel placement matrix — the single source of
/// truth for how (position, anchor, scale %, rotations, z) become a 4×4:
/// `T(pos, z) · Ry · Rx · Rz · S(scale/100) · T(−anchor)`. Public so the
/// draw-list builder can concatenate parent placements for collapsed Precomp
/// layers with exactly the compositor's maths.
#[allow(clippy::too_many_arguments)]
pub fn place_matrix(
    position: (f32, f32),
    anchor: (f32, f32),
    scale: (f32, f32),
    rotation_deg: f32,
    z: f32,
    rotation_x_deg: f32,
    rotation_y_deg: f32,
) -> [[f32; 4]; 4] {
    place_matrix_3d(
        (position.0, position.1, z),
        (anchor.0, anchor.1, 0.0),
        (scale.0, scale.1, 100.0),
        (rotation_x_deg, rotation_y_deg, rotation_deg),
    )
}

/// [`place_matrix`] with Anchor Z and Scale Z, for a parent. A layer's own
/// picture is flat, so for it Scale Z only scales how far Anchor Z pushes it,
/// and that push goes in its position. The rotations are x, y and z, any
/// Orientation already in them.
pub fn place_matrix_3d(
    position: (f32, f32, f32),
    anchor: (f32, f32, f32),
    scale: (f32, f32, f32),
    rotation_deg: (f32, f32, f32),
) -> [[f32; 4]; 4] {
    (Mat4::from_translation(glam::vec3(position.0, position.1, position.2))
        * Mat4::from_rotation_y(rotation_deg.1.to_radians())
        * Mat4::from_rotation_x(rotation_deg.0.to_radians())
        * Mat4::from_rotation_z(rotation_deg.2.to_radians())
        * Mat4::from_scale(glam::vec3(
            scale.0 / 100.0,
            scale.1 / 100.0,
            scale.2 / 100.0,
        ))
        * Mat4::from_translation(glam::vec3(-anchor.0, -anchor.1, -anchor.2)))
    .to_cols_array_2d()
}

/// Concatenate two placements: `outer` applied after `inner` (matrix product
/// `outer · inner`), for chains of collapsed Precomp layers.
pub fn concat_place(outer: [[f32; 4]; 4], inner: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    (Mat4::from_cols_array_2d(&outer) * Mat4::from_cols_array_2d(&inner)).to_cols_array_2d()
}

/// The placement that undoes `m`, for carrying a layer back out of a parent's
/// space. `None` when there is none, as under a parent scaled to nought.
pub fn invert_place(m: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let m = Mat4::from_cols_array_2d(&m);
    (m.determinant() != 0.0).then(|| m.inverse().to_cols_array_2d())
}

/// [`place_matrix`] read backwards: the position, scale and rotations that
/// place a layer with this `anchor` as `m` does. Exact for anything
/// `place_matrix` can make. A sheared `m` (a turned layer under an unevenly
/// scaled parent) has no such answer and gets the nearest one.
pub fn unplace_matrix(m: [[f32; 4]; 4], anchor: (f32, f32)) -> MbSample {
    let m = Mat4::from_cols_array_2d(&m);
    let (scale, rotation, _) = m.to_scale_rotation_translation();
    // The order `place_matrix` multiplies them in: Ry · Rx · Rz.
    let (ry, rx, rz) = rotation.to_euler(glam::EulerRot::YXZ);
    let at = m.transform_point3(glam::vec3(anchor.0, anchor.1, 0.0));
    MbSample {
        position: (at.x, at.y),
        anchor,
        scale: (scale.x * 100.0, scale.y * 100.0),
        rotation_deg: rz.to_degrees(),
        z: at.z,
        rotation_x_deg: rx.to_degrees(),
        rotation_y_deg: ry.to_degrees(),
        pre: None,
    }
}

/// A **region of interest**: the sub-rectangle of a composition the
/// preview is asked to composite, in logical comp pixels. Never reaches the
/// export renderer, exactly as the preview scale never does.
///
/// The region changes only which window of comp space the target covers. Pixel
/// density is unchanged — a region half as wide renders half as many pixels of
/// the same size, not the same pixels at double size — so every px-dimensioned
/// parameter in the frame keeps meaning what it meant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Region {
    /// The region's own pixel size at a render `scale`, rounded through the
    /// same [`scaled_size`] every other target uses so nothing can disagree
    /// about what "half size" means.
    #[must_use]
    pub fn target_size(&self, scale: f32) -> (u32, u32) {
        scaled_size(
            (self.w.round().max(1.0)) as u32,
            (self.h.round().max(1.0)) as u32,
            scale,
        )
    }
}

/// The pixel size a `width`×`height` frame takes at a render `scale` — the ONE
/// rounding used both for the compositor's scaled render target and for the
/// preview's final blit, so the two can never disagree about what "half size"
/// is. Nonsense scales (zero, negative, non-finite) and anything within a hair
/// of 1.0 answer the full size, so full scale takes a bit-identical path.
pub fn scaled_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    if !scale.is_finite() || scale <= 0.0 || (scale - 1.0).abs() < 1e-4 {
        return (width, height);
    }
    (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    )
}

impl CompositeLayer<'_> {
    /// The layer's quad (0..1 each way) to comp pixels in 3D: its placement and
    /// any parent's, before a camera sees it.
    pub fn world(&self) -> Mat4 {
        let mut place = Mat4::from_cols_array_2d(&place_matrix(
            self.position,
            self.anchor,
            self.scale,
            self.rotation_deg,
            self.z,
            self.rotation_x_deg,
            self.rotation_y_deg,
        ));
        if let Some(pre) = &self.pre {
            place = Mat4::from_cols_array_2d(pre) * place;
        }
        place * Mat4::from_scale(glam::vec3(self.size.0, self.size.1, 1.0))
    }

    /// comp pixel space → NDC, with the layer transform applied.
    /// Full 4×4. Order: quad(0..1) → layer px → −anchor → scale →
    /// rotate → +position → (parent `pre`, when collapsed) → NDC.
    fn matrix(
        &self,
        comp_w: f32,
        comp_h: f32,
        camera: Option<&Mat4>,
        region: Option<Region>,
    ) -> Mat4 {
        // Comp pixels → NDC. With a region of interest the target
        // covers only that sub-rectangle, so the mapping shifts its origin and
        // divides by the region's size rather than the comp's. The camera
        // matrix is untouched: it projects comp space, and this maps a window
        // onto the result — which is why a region cannot change perspective.
        // Depth always comes out as 0, since layers stack in the order they
        // draw and a z in pixels would fall outside the GPU's 0..1 range and
        // cut the layer away (a 3D layer off z = 0 or tilted, drawn with no
        // camera matrix).
        // A layer that cuts through others sets its own (`vs_layer`).
        let ndc_from_comp = match region {
            Some(r) => {
                Mat4::from_translation(glam::vec3(-1.0, 1.0, 0.0))
                    * Mat4::from_scale(glam::vec3(2.0 / r.w, -2.0 / r.h, 0.0))
                    * Mat4::from_translation(glam::vec3(-r.x, -r.y, 0.0))
            }
            None => {
                Mat4::from_translation(glam::vec3(-1.0, 1.0, 0.0))
                    * Mat4::from_scale(glam::vec3(2.0 / comp_w, -2.0 / comp_h, 0.0))
            }
        };
        // A 2D layer keeps the z and X/Y rotation it had while 3D, hidden, and
        // draws as if they were 0, like After Effects.
        let (z, rx, ry) = if self.three_d {
            (self.z, self.rotation_x_deg, self.rotation_y_deg)
        } else {
            (0.0, 0.0, 0.0)
        };
        let mut place = Mat4::from_cols_array_2d(&place_matrix(
            self.position,
            self.anchor,
            self.scale,
            self.rotation_deg,
            z,
            rx,
            ry,
        ));
        if let Some(pre) = &self.pre {
            place = Mat4::from_cols_array_2d(pre) * place;
        }
        let quad_to_px = Mat4::from_scale(glam::vec3(self.size.0, self.size.1, 1.0));
        match camera {
            Some(view_proj) if self.three_d => ndc_from_comp * *view_proj * place * quad_to_px,
            _ => ndc_from_comp * place * quad_to_px,
        }
    }
}

fn half_bits(v: f32) -> u16 {
    // 1.0 and 0.0 are the only values we write; exact per IEEE 754.
    if v >= 1.0 {
        0x3C00
    } else {
        0
    }
}

/// Build the comp-space camera matrix (view * perspective) from the AE
/// model: `position` is the eye, and the plane `zoom` px in front of it
/// maps 1:1. The default camera at `(cx, cy, -zoom)` with no rotation
/// draws every 3D layer where the 2D pass would (docs/impl/camera.md §3).
pub fn camera_matrix(
    comp_w: f32,
    comp_h: f32,
    zoom: f32,
    position: (f32, f32, f32),
    rotation_deg: (f32, f32, f32),
) -> Mat4 {
    let zoom = zoom.max(1.0);
    // Perspective in comp space: x' = cx + (x-cx)·zoom/(z+zoom), with the
    // homogeneous divide doing the work (w = (z+zoom)/zoom).
    let (cx, cy) = (comp_w * 0.5, comp_h * 0.5);
    let persp = Mat4::from_cols_array_2d(&[
        // column-major: each inner array is one column
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        // z output is flattened to 0: depth only feeds the divide. A layer
        // cut by depth sets its own z (`vs_layer`).
        [cx / zoom, cy / zoom, 0.0, 1.0 / zoom],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    persp * camera_frame(comp_w, comp_h, zoom, position, rotation_deg)
}

/// Comp space to the camera's own frame, as [`camera_matrix`] places it: the
/// eye at `(cx, cy, -zoom)` looking along +z, the plane z = 0 seen 1:1.
pub fn camera_frame(
    comp_w: f32,
    comp_h: f32,
    zoom: f32,
    position: (f32, f32, f32),
    rotation_deg: (f32, f32, f32),
) -> Mat4 {
    // cam_place maps "default camera, zoom behind the comp centre" to the
    // actual pose, so its inverse is the identity when the camera hasn't
    // moved. The perspective puts the eye at z = -zoom of its own frame,
    // which is why the last translation carries +zoom.
    let zoom = zoom.max(1.0);
    let (cx, cy) = (comp_w * 0.5, comp_h * 0.5);
    let cam_place = Mat4::from_translation(glam::vec3(position.0, position.1, position.2))
        * Mat4::from_rotation_y(rotation_deg.1.to_radians())
        * Mat4::from_rotation_x(rotation_deg.0.to_radians())
        * Mat4::from_rotation_z(rotation_deg.2.to_radians())
        * Mat4::from_translation(glam::vec3(-cx, -cy, zoom));
    cam_place.inverse()
}

/// The geometry pipelines at ONE multisample count.
///
/// A `wgpu` render pipeline carries its sample count, so a pipeline built for
/// count 1 cannot draw into a 4× attachment (docs/impl/anti-aliasing.md, trap
/// 2). The count is a project property that can change while the application
/// runs and the `Compositor` outlives any one project, so the sets are cached
/// per count and built on first use rather than the compositor being rebuilt.
struct PipelineSet {
    normal: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    multiply: wgpu::RenderPipeline,
    plus: wgpu::RenderPipeline,
    snapshot: wgpu::RenderPipeline,
    /// The adjustment-layer seed, as a **draw** rather than a copy (trap 1):
    /// `copy_texture_to_texture` cannot cross sample counts, and copying into
    /// the resolve target instead would be discarded by the first pass's load.
    /// None in a set that cuts by depth, which never seeds.
    seed: Option<wgpu::RenderPipeline>,
    /// Scene depth: each 3D layer's distance, keeping the nearest. In the set
    /// that draws the front of a depth cut, the draw that lays a layer's own
    /// depth down, and None in the set that draws behind it.
    depth: Option<wgpu::RenderPipeline>,
    depth_clear: Option<wgpu::RenderPipeline>,
}

/// A running weighted sum of textures, in fp32, fed one at a time.
///
/// Made by [`Compositor::accumulator`], fed by [`Compositor::add_into`], read
/// once by [`Compositor::resolve`]. Two targets rather than one because each
/// pass reads the sum so far and writes the next: a render pass cannot read the
/// attachment it is writing.
///
/// It holds two full-frame `Rgba32Float` textures and nothing else, so its cost
/// is fixed — which is the whole reason it exists. A caller that used to hold N
/// finished composites to hand them all to [`Compositor::accumulate`] now holds
/// this and one sample, for any N.
pub struct Accumulator {
    a: wgpu::Texture,
    b: wgpu::Texture,
    /// Which of the two holds the sum so far. Flips on every add.
    sum_is_a: bool,
    width: u32,
    height: u32,
}

type PipelineKey = (u32, wgpu::TextureFormat, Option<wgpu::CompareFunction>);

pub struct Compositor {
    /// Built per multisample count on demand and kept — see [`PipelineSet`].
    /// The lock is held only long enough to look one up or insert it, never
    /// across a pass or a submit (docs/14-ENGINEERING-RULES.md).
    pipelines:
        std::sync::Mutex<std::collections::HashMap<PipelineKey, std::sync::Arc<PipelineSet>>>,
    /// Kept so a set for a count not yet seen can be built later.
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    /// fp32 accumulation (docs/06 §4). The motion-blur combine sums its weighted
    /// premultiplied sub-frames in an `Rgba32Float` target so a still scene
    /// averages back to itself bit-for-bit — an fp16 target rounds the `0.75·v`
    /// partial sum and drifts a LSB on fractional coverage. `accum_layout` binds
    /// the running sum at binding 6 as an UNFILTERABLE float (read by
    /// `textureLoad`, never sampled); `pipeline_accum_f32` adds one weighted
    /// sub-frame, and `pipeline_accum_copy` resolves the fp32 sum back to the
    /// working format in a single final round. See [`Self::accumulate`].
    accum_layout: wgpu::BindGroupLayout,
    pipeline_accum_f32: wgpu::RenderPipeline,
    pipeline_accum_copy: wgpu::RenderPipeline,
    pipeline_add_f32: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Bound at binding 3 when a layer has no matte.
    white: wgpu::Texture,
    /// Bound at binding 4 when a layer needs no dst snapshot.
    black: wgpu::Texture,
    /// The last multisample attachment and the ledger's charge for it, kept
    /// for the next composite of the same shape.
    kept: std::sync::Mutex<Option<(wgpu::Texture, Option<lumit_budget::Reservation>)>>,
    /// The motion blur's scratch, kept for the next blurring layer.
    mb_kept: std::sync::Mutex<Option<([wgpu::Texture; 3], Option<lumit_budget::Reservation>)>>,
    joins: join::Joins,
    gases: gas::Gases,
}

impl Compositor {
    pub fn new(ctx: &GpuContext) -> Self {
        let shader = ctx
            .device
            .create_shader_module(wgpu::include_wgsl!("composite.wgsl"));
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("composite-layer"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        // Offset per draw, so a composite's draws share one
                        // buffer, and the pieces of a layer one bind group.
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<LayerUniform>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("composite"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        // fp32 accumulation layout (docs/06 §4): src (filterable fp16 sub-frame)
        // + sampler + uniform, plus the running sum at binding 6 as an
        // UNFILTERABLE float — an Rgba32Float view lives here and is read by
        // textureLoad, so it must not be declared filterable.
        let accum_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("composite-accum"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let accum_pipeline_layout =
            ctx.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("composite-accum"),
                    bind_group_layouts: &[&accum_layout],
                    push_constant_ranges: &[],
                });
        let pipeline_accum_f32 =
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("composite-accum-f32"),
                    layout: Some(&accum_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_layer"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_accumulate_f32"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba32Float,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview: None,
                    cache: ctx.pipeline_cache(),
                });
        let pipeline_accum_copy =
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("composite-accum-copy"),
                    layout: Some(&accum_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_layer"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_copy_f32"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: ctx.working(),
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview: None,
                    cache: ctx.pipeline_cache(),
                });
        // Full-frame add of a cleared fp16 temp into the fp32 running sum, for
        // per-layer motion blur (docs/06 §4). Same layout as the accumulate
        // pipelines; the temp rides in at binding 0, the running sum at 6.
        let pipeline_add_f32 = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("composite-add-f32"),
                layout: Some(&accum_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_layer"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_add_f32"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba32Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: ctx.pipeline_cache(),
            });
        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("composite-linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("matte-none"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let ones = [1.0f32; 4].map(half_bits);
        ctx.queue.write_texture(
            white.as_image_copy(),
            bytemuck::cast_slice(&ones),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let black = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dst-none"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // Count 1 — today's picture, and every path that anti-aliasing is off
        // for — is built up front so an un-anti-aliased frame costs exactly what
        // it always did. Higher counts arrive on first use.
        let mut pipelines = std::collections::HashMap::new();
        pipelines.insert(
            (1, ctx.working(), None),
            std::sync::Arc::new(Self::build_set(
                &ctx.device,
                &shader,
                &pipeline_layout,
                1,
                ctx.working(),
                None,
                "fs_layer",
            )),
        );
        Self {
            pipelines: std::sync::Mutex::new(pipelines),
            shader,
            pipeline_layout,
            accum_layout,
            pipeline_accum_f32,
            pipeline_accum_copy,
            pipeline_add_f32,
            layout,
            sampler,
            white,
            black,
            kept: std::sync::Mutex::new(None),
            mb_kept: std::sync::Mutex::new(None),
            joins: Default::default(),
            gases: Default::default(),
        }
    }
}

pub fn render_for_display(
    ctx: &GpuContext,
    colour: &ColourEngine,
    compositor: &Compositor,
    width: u32,
    height: u32,
    background: [f64; 4],
    layers: &[CompositeLayer<'_>],
) -> wgpu::Texture {
    let linear = compositor.composite(ctx, width, height, background, layers);
    colour.display(ctx, &linear, crate::DisplayParams::NEUTRAL)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
