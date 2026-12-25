//! The GPU effect kernels (docs/05 crate table: "WGSL effect kernels" live
//! here; docs/08-EFFECTS.md §1.1 part 2 — the production path). Each kernel
//! mirrors its CPU reference in `lumit_core::fx::cpu` op-for-op; the §1.6
//! oracle tests at the bottom hold the two to agreement.
//!
//! In plain terms: this is where effects actually run during preview and
//! export — small GPU programs working on the same linear fp16 textures the
//! compositor uses. The engine takes plain numbers (a blur radius in pixels,
//! an edge mode), so it neither knows nor cares about the project model.

use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

pub mod audio_spectrum;
mod bake_aside;
mod baker;
pub mod blur;
pub mod camera_sensor;
pub mod clone_cover;
pub mod clone_deformer;
pub mod cloud;
pub mod colour;
pub mod common;
pub mod correction;
pub mod custom_shader;
pub mod denoise;
pub mod depth_in_scene;
pub mod depth_points;
pub mod distort;
pub mod dof;
pub mod energy_line;
mod engine;
pub mod environment;
mod fft;
pub mod film;
mod flare_keep;
pub mod flicker;
mod gaussian;
pub mod generate;
pub mod grade_fx;
pub mod grid_lines;
pub mod ground;
mod headroom;
pub mod hologram;
pub mod holographic_foil;
pub mod jolt;
pub mod kaleidoscope;
pub mod kept;
pub mod lens_aberrations;
pub mod lens_blur;
pub mod lens_blur_depth;
mod lens_blur_half;
mod lens_blur_pipes;
pub mod lens_blur_rays;
mod lens_blur_warm;
pub mod lens_dirt;
pub mod lens_flare;
pub mod lens_scatter;
pub mod lens_scatter_map;
pub mod lens_warp;
pub mod light_leak;
pub mod light_rays;
pub mod lighting;
mod median_net;
pub mod minimax;
mod mood_lighting;
pub mod mosaic;
pub mod particulate;
pub mod particulate_params;
pub mod particulate_scene;
pub mod particulate_sim;
pub mod patch_warp;
pub mod phys_draw;
pub mod phys_flake;
pub mod phys_floor;
pub mod phys_grid;
pub mod phys_lit;
pub mod phys_map;
pub mod phys_mirror;
pub mod phys_pipes;
pub mod phys_points;
pub mod phys_ribbon;
pub mod phys_scratch;
pub mod phys_shape;
pub mod phys_sim;
pub mod phys_spare;
pub mod phys_trace;
mod pixel_sort;
pub mod points_draw;
pub mod points_field;
mod premultiplied;
mod sampled;
pub mod shatter_burst;
pub mod slices;
pub mod smoke;
pub mod split;
pub mod sprite_atlas;
pub mod sprite_flare;
pub mod stabilise;
mod streaks;
pub mod stylise;
pub mod temporal;
pub mod timewarp;
pub mod turbiniu;
pub mod type_fill;
pub mod tv_signal;
pub mod utility;
pub mod vignette;
pub mod volumetric;
mod warm;
pub mod words;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod words_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod camera_sensor_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod clone_deformer_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod denoise_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod held_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod kaleidoscope_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod lens_aberrations_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod lens_scatter_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod lens_warp_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod light_rays_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod minimax_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tv_signal_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod vignette_tests;

use crate::OnFirstUse;
type EffectPipeline = std::sync::Arc<OnFirstUse<wgpu::ComputePipeline>>;

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod prepare;

pub struct FxEngine {
    /// The Custom shader (docs/08 §3.95): its own seven-entry bind group
    /// layout, and one compiled pipeline per distinct source. Its own layout
    /// rather than the shared fx five, exactly as the LUT's is — the two extra
    /// pictures and the user's own uniform have nowhere to go on that one.
    custom_shader: custom_shader::CustomShaderPipelines,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    builtins: Vec<EffectPipeline>,
    blur: EffectPipeline,
    sampled: sampled::LazySampled,
    sharpen_unpremultiply: EffectPipeline,
    sharpen_combine: EffectPipeline,
    sharpen_simple: EffectPipeline,
    sprite_flare: sprite_flare::LazySpriteFlare,
    energy_line: std::sync::OnceLock<energy_line::EnergyLineFx>,
    turbiniu: std::sync::OnceLock<turbiniu::TurbiniuPipelines>,
    audio_spectrum: audio_spectrum::LazyAudioSpectrum,
    pub(crate) mesh: std::sync::Arc<std::sync::OnceLock<crate::mesh::MeshFx>>,
    pub(crate) environment: std::sync::OnceLock<environment::EnvironmentFx>,
    light_wrap_pack: EffectPipeline,
    light_wrap_combine: EffectPipeline,
    rgb_split: EffectPipeline,
    spectral_split: EffectPipeline,
    chromatic_aberration: EffectPipeline,
    flash: EffectPipeline,
    colour_balance: EffectPipeline,
    saturation: EffectPipeline,
    vibrancy: EffectPipeline,
    matte_key: EffectPipeline,
    matte_key_screen: EffectPipeline,
    matte_key_combine: EffectPipeline,
    matte_morph: EffectPipeline,
    matte_despot: EffectPipeline,
    stroke_morph: EffectPipeline,
    stroke_combine: EffectPipeline,
    matte_mask: EffectPipeline,
    vignette: EffectPipeline,
    exposure: EffectPipeline,
    /// The lighting pass (docs/06). Not an effect — the realiser calls
    /// it directly, between a layer's effect stack and its composite. Its own
    /// layout, for the shadow casters it reads.
    pub(crate) lighting: std::sync::Arc<OnFirstUse<lighting::LightingFx>>,
    haze: volumetric::HazeSlot,
    cloud: cloud::CloudSlot,
    ground: EffectPipeline,
    temperature: EffectPipeline,
    invert: EffectPipeline,
    tint: EffectPipeline,
    hue_shift: EffectPipeline,
    contrast: EffectPipeline,
    gamma: EffectPipeline,
    /// Curves (docs/08 §3.30): the per-channel monotone-cubic tone
    /// curve. Shares the ordinary pointwise layout — the knots and their
    /// tangents arrive in the uniform, already fitted host-side.
    curves: EffectPipeline,
    /// Levels (docs/08 §3.31): per-channel input/output black and white with
    /// gamma, both reciprocals precomputed host-side.
    levels: EffectPipeline,
    /// Brightness (docs/08 §3.32): AE's Brightness & Contrast pair as
    /// one affine grade about the mid-grey pivot Contrast uses.
    brightness: EffectPipeline,
    /// Hue and saturation (docs/08 §3.33): the master adjustment and six
    /// weighted colour ranges, through an HSV round trip.
    hue_saturation: EffectPipeline,
    /// Posterize (docs/08 §3.58): the tone ladder cut into steps, the
    /// rungs spaced in a square root of the light so they land where a person
    /// sees them.
    posterize: EffectPipeline,
    /// Threshold (docs/08 §3.59): every pixel to black or to white, across a
    /// crossing that is never a bare step.
    threshold: EffectPipeline,
    tritone: EffectPipeline,
    /// Photo filter (docs/08 §3.61): a coloured glass in front of the lens,
    /// with the exposure optionally put back afterwards.
    photo_filter: EffectPipeline,
    /// Black and white (docs/08 §3.62): the exact grey/secondary/primary
    /// decomposition under six weights.
    black_and_white: EffectPipeline,
    /// Shadow highlight (docs/08 §3.63), the second pass: the local lift and
    /// pull, steered by the luma of the blurred picture. The blur itself is
    /// [`Self::blur`], reused for the third time — after §3.43's softening and
    /// §3.57's distance field — and here it is a *question*, never a colour.
    shadow_highlight: EffectPipeline,
    fill: EffectPipeline,
    gradient: EffectPipeline,
    noise: EffectPipeline,
    /// Fractal noise (docs/08 §3.37): the seeded multi-octave generator, and
    /// the WGSL twin of the shared `lumit_core::fx::noise` core the
    /// displacement family will reuse.
    fractal_noise: EffectPipeline,
    fractal_tiles: EffectPipeline,
    beam: EffectPipeline,
    /// Lightning (docs/08 §3.74): a forked bolt. The first kernel in the
    /// catalogue whose *geometry* arrives in the uniform, already built — the
    /// randomness does not vary per pixel, so it does not belong in the kernel.
    lightning: EffectPipeline,
    /// Radio waves (docs/08 §3.75): shapes emitted from a point and expanding.
    /// §3.71's sector solve, done once for a unit shape and scaled per wave.
    radio_waves: EffectPipeline,
    grid_lines: EffectPipeline,
    /// Vegas (docs/08 §3.76): marching lights along the picture's contours. The
    /// contour is a level set rather than an edge detector's output, which is
    /// what makes Width a width in pixels.
    vegas: EffectPipeline,
    /// The shared path drawing (docs/08 §3.78 Scribble, §3.79 Stroke and §3.76
    /// Vegas' Mask/Path source): a maximum over capsules that arrive already
    /// built, and the fifth reader of `fx_noise_core.wgsl` — Scribble's waver
    /// displaces the paper rather than the geometry.
    ///
    /// One pipeline for three effects, because what differs between them is
    /// where the line goes and that is decided on the CPU.
    path_draw: EffectPipeline,
    add_grain: EffectPipeline,
    /// Turbulent displace (docs/08 §3.38): the fractal-driven warp, and the
    /// second reader of the shared `fx_noise_core.wgsl`. One of the kernels that
    /// claim the matte inside their own maths — it scales the
    /// displacement.
    turbulent_displace: EffectPipeline,
    tile: EffectPipeline,
    offset: EffectPipeline,
    mirror: EffectPipeline,
    lens_distort: EffectPipeline,
    /// Corner pin (docs/08 §3.48): the picture pulled onto four points, through
    /// the inverse of the homography they define.
    corner_pin: EffectPipeline,
    /// Stabilise: each frame drawn through the map its analysis made, with
    /// a bicubic tap.
    stabilise: EffectPipeline,
    stabilise_fill: EffectPipeline,
    /// Displacement map (docs/08 §3.49): another layer's channels push this one.
    /// The seventh kernel to claim the matte inside its own maths, and the
    /// second (after Set matte) for which the matte is the effect's subject.
    displacement_map: EffectPipeline,
    /// Polar coordinates (docs/08 §3.50): the frame bent into a circle, and the
    /// exact inverse map back.
    polar_coordinates: EffectPipeline,
    twirl: EffectPipeline,
    spherize: EffectPipeline,
    ripple: EffectPipeline,
    wave_warp: EffectPipeline,
    /// Bezier warp (docs/08 §3.55): the frame's four edges bent, inverted per
    /// pixel by Newton's method — the first kernel in the catalogue to *solve*
    /// for its sample position rather than compute one.
    bezier_warp: EffectPipeline,
    /// Mesh warp: the picture bent by a grid of points, inverted per pixel
    /// by Newton's method as Bezier warp is.
    word_spans: EffectPipeline,
    draw_words: EffectPipeline,
    mesh_warp: EffectPipeline,
    mesh_field: EffectPipeline,
    mesh_sample: EffectPipeline,
    mesh_fields: std::sync::Mutex<patch_warp::Fields>,
    warp: EffectPipeline,
    /// Roughen edges (docs/08 §3.57), the second pass: the blurred alpha re-cut
    /// at a threshold the §3.37 fractal field wobbles. The blur itself is
    /// [`Self::blur`], reused exactly as Drop shadow reuses it — and here the
    /// blurred alpha *is* the distance field. The fourth reader of
    /// `fx_noise_core.wgsl`.
    roughen_edges: EffectPipeline,
    /// Median (docs/08 §3.64): the true middle value of a neighbourhood,
    /// selected by a compare-exchange network so that nothing branches on a
    /// value and the four channels come out of one sweep. The catalogue's only
    /// `heavy` single-pass kernel.
    median: EffectPipeline,
    median_net: std::sync::OnceLock<median_net::MedianNet>,
    /// Mosaic (docs/08 §3.65): the frame in flat blocks, every boundary an
    /// integer division.
    mosaic: EffectPipeline,
    mosaic_lay: EffectPipeline,
    /// Find edges (docs/08 §3.66): a Sobel gradient per channel, taken on the
    /// perceptual value so the lines land where a person would draw them.
    find_edges: EffectPipeline,
    emboss: EffectPipeline,
    /// Texturize (docs/08 §3.68): §3.67's relief taken from another layer and
    /// multiplied into this one. The second kernel after Light wrap to read a
    /// layer of its own beside the universal Matte row.
    texturize: EffectPipeline,
    /// Mood lighting (docs/08 §3.98): pools of coloured light multiplied
    /// over the picture, then §3.14's contrast. Another reader of the
    /// shared `fx_noise_core.wgsl`.
    mood_lighting: EffectPipeline,
    /// Pixel sort (docs/08 §3.99): every pixel walks its own span and counts
    /// its way to its place in it. No workgroup memory, for the reason the
    /// kernel's own header gives.
    /// Broadcast safe (docs/08 §3.69): the composite signal's amplitude measured
    /// and clamped, or the pixels that fail keyed out.
    broadcast_safe: EffectPipeline,
    /// Channel blur (docs/08 §3.45): the separable gaussian with a radius per
    /// channel. Its own kernel rather than a fourth mode of [`Self::blur`] —
    /// four weight tables cannot be one table, and widening the shipped blur's
    /// uniform would put its byte-for-byte guarantee at risk for nothing.
    channel_blur: EffectPipeline,
    /// Drop shadow (docs/08 §3.43), the combine pass: the softened shape read
    /// at the offset, painted and composited *under* the layer. The softening
    /// itself is [`Self::blur`], reused exactly as the Glow and Light wrap
    /// reuse it.
    drop_shadow: EffectPipeline,
    /// Set matte (docs/08 §3.44): another layer's channel becomes this layer's
    /// alpha. The sixth kernel to claim the matte inside its own maths,
    /// and the only one for which the matte *is* the output rather than a
    /// modifier of it.
    set_matte: EffectPipeline,
    set_channels: EffectPipeline,
    linear_wipe: EffectPipeline,
    crop: EffectPipeline,
    cinematic_bars: EffectPipeline,
    radial_wipe: EffectPipeline,
    /// Venetian blinds (docs/08 §3.70): §3.46's straight edge, folded into one
    /// slat so that one edge becomes a rank of them.
    venetian_blinds: EffectPipeline,
    /// Iris wipe (docs/08 §3.71): a polygon or a star opened out of the middle.
    /// The shape is never rasterised — the pixel's angle is folded into one
    /// sector, which reduces the whole boundary to a straight edge.
    iris_wipe: EffectPipeline,
    /// Card wipe (docs/08 §3.72): the frame as a grid of cards, turning away.
    /// The first kernel to put a camera in front of a pixel, and it *inverts*
    /// the projection rather than drawing it — Lumit's effects gather.
    card_wipe: EffectPipeline,
    luma_fade: EffectPipeline,
    srgb_curve: EffectPipeline,
    transform: EffectPipeline,
    /// The shake's own motion blur (docs/08 §3.4, T18): averages the
    /// shake resampled at its motion-blur sub-frames. Its own kernel rather
    /// than the Transform kernel because it reads the input at several affines
    /// in one pass; it uses the shared two-input layout all the same.
    shake_mb: EffectPipeline,
    jolt: EffectPipeline,
    light_leak: EffectPipeline,
    /// Flicker: this frame's gains on the picture in one pass.
    flicker: EffectPipeline,
    premultiply: EffectPipeline,
    slices: EffectPipeline,
    glow_bright: EffectPipeline,
    glow_combine: EffectPipeline,
    block_glitch: EffectPipeline,
    scanlines: EffectPipeline,
    echo: EffectPipeline,
    echo_layout: wgpu::BindGroupLayout,
    /// Accumulation motion blur's per-pixel shutter (docs/08 §3.26):
    /// one dispatch per sub-frame render, folding it into the
    /// average at a weight the Matte decides. On the shared fx layout,
    /// because it is the ordinary shape — two pictures in, one out, and
    /// a matte.
    accum_shutter: EffectPipeline,
    time_loop: EffectPipeline,
    kaleidoscope: EffectPipeline,
    motion_blur: EffectPipeline,
    /// The dominant-motion tile reduction Motion blur runs first
    /// (docs/impl/optical-flow.md §4.5 item 3): one thread per tile, reducing
    /// the flow field to the confidence-weighted longest vector per tile. Its
    /// own [`Self::mb_tile_layout`] because the tile texture is rgba32float —
    /// those vectors are judged bit-for-bit against an f32 oracle.
    mb_tilemax: EffectPipeline,
    /// A supplied **Motion vectors** layer turned into a flow field
    /// (docs/08 §3.2): the same layout as the reduction above,
    /// because it is the same shape of pass — a picture in, an
    /// rgba32float field out. Everything downstream then reads one kind
    /// of field and knows nothing about where it came from.
    mb_vectors: EffectPipeline,
    /// Datamosh (docs/08 §3.12): shares [`Self::mb_layout`]/`mb_pl`
    /// with Motion blur — both need exactly three sampled inputs (the
    /// current frame, one extra neighbour-derived texture, and a flow
    /// field) plus a storage output and a uniform.
    datamosh: EffectPipeline,
    adjust: EffectPipeline,
    /// The generic Matte dissolve (docs/08 §2.6): one pass after any
    /// effect that was handed a matte, lerping its output back towards its
    /// input by the matte's luma. Shares [`Self::adjust_layout`] — three
    /// sampled inputs, a storage output, one uniform.
    matte_mix: EffectPipeline,
    /// The matte's Channel pick and Invert, once before any kernel or
    /// the dissolve reads it. Shares [`Self::adjust_layout`].
    matte_prepare: EffectPipeline,
    /// The effect Blend and Mix: one pass after a kernel run at Mix
    /// 100, blending its result onto its input by a layer mode and then
    /// applying the effect's own Mix. Shares [`Self::adjust_layout`].
    blend_mix: EffectPipeline,
    /// 3D-LUT lookup (docs/08 §3.11; docs/impl/lut.md). Its own pipeline and
    /// [`Self::lut_layout`]: the shared two sampled inputs (src, orig) plus
    /// the cube as a fifth binding — a 3D texture, the first effect to need
    /// one.
    lut: EffectPipeline,
    /// The OCIO effects' pass (docs/08 §3.97): a baked colour table applied
    /// through the sampler `colour.wgsl` shares. Its own
    /// [`Self::ocio_layout`], since it binds the table's three parts.
    ocio: EffectPipeline,
    /// Depth-of-field lens blur (foundation for the planned DoF effects).
    /// Shares [`Self::mb_layout`]/`mb_pl` with Motion blur and Datamosh —
    /// its three sampled inputs (source, unprocessed original, depth field)
    /// plus a storage output and a uniform fit the same shape.
    dof: EffectPipeline,
    dof_taps: EffectPipeline,
    /// Lens flare (docs/08 §3.27): the one effect that owns a render
    /// pass — its pipelines, layouts and bake cache live in their own
    /// sub-struct rather than six more fields here.
    lens_flare: lens_flare::LazyFlare,
    /// What a pass keeps on this device between frames and makes the first
    /// time: Timewarp's motion measurement. Taken out while in use, so no
    /// lock is held across a dispatch, and dropped with the engine.
    kept: std::sync::Mutex<Vec<Box<dyn std::any::Any + Send>>>,
    lens_blur: lens_blur_warm::LazyLensBlur,
    lens_blur_bakes: bake_aside::Aside<lens_blur::Atlas>,
    camera_sensor: camera_sensor::LazyCameraSensor,
    lens_aberrations: lens_aberrations::LazyLensAberrations,
    lens_dirt: lens_dirt::LazyLensDirt,
    lens_scatter: lens_scatter::LazyLensScatter,
    lens_warp: lens_warp::LazyLensWarp,
    holographic_foil: holographic_foil::LazyHolographicFoil,
    shatter_burst: EffectPipeline,
    tv_signal: tv_signal::LazyTvSignal,
    minimax: minimax::LazyMinimax,
    headroom: Option<std::sync::Arc<FxEngine>>,
    hologram: hologram::LazyHologram,
    film: film::LazyFilm,
    grade: grade_fx::LazyGrade,
    correction: correction::LazyCorrection,
    /// Each working depth owns its particle pipelines. A plain footage
    /// composition never needs to compile the simulation or draw passes.
    particulate: OnFirstUse<particulate::pipelines::ParticulatePipelines>,
    particulate_scene: std::sync::OnceLock<particulate_scene::ScenePipelines>,
    particulate_sim: std::sync::OnceLock<particulate_sim::SimPipelines>,
    smoke: std::sync::OnceLock<smoke::pipes::SmokePipelines>,
    depth_points: std::sync::OnceLock<depth_points::Pipeline>,
    depth_in_scene: std::sync::OnceLock<depth_in_scene::Pipeline>,
    /// Points field: the nearest point to every pixel, found by jump
    /// flooding. Its three passes share one layout of their own.
    points_field: OnFirstUse<points_field::PointsFieldPipelines>,
    layout: wgpu::BindGroupLayout,
    between_texels: wgpu::Sampler,
    /// The adjustment blend's own layout: three sampled inputs (below,
    /// processed, coverage) where every effect kernel takes two.
    adjust_layout: wgpu::BindGroupLayout,
    /// Depth of field's layout: three sampled inputs (source, unprocessed
    /// original, depth field), a storage output, a uniform and the matte.
    mb_layout: wgpu::BindGroupLayout,
    /// The tile reduction's layout (see [`Self::mb_tilemax`]): the flow field
    /// in (0), the rgba32float tile texture out (1), the uniform (2).
    mb_tile_layout: wgpu::BindGroupLayout,
    /// The LUT lookup's own layout (see [`Self::lut`]): src (0), orig (1),
    /// the storage output (2), the uniform (3) and the 3D cube texture (4).
    lut_layout: wgpu::BindGroupLayout,
    /// The OCIO pass's layout (see [`Self::ocio`]): src (0), the storage
    /// output (1), the uniform (2), then the baked table as the colour
    /// pipeline binds it - the curve texture (3), the cube (4), its params (5).
    ocio_layout: wgpu::BindGroupLayout,
}

impl FxEngine {
    /// Let this engine make a Lens flare's bake **beside** the frame rather
    /// than inside it.
    ///
    /// Off by default, and that default is the safe one: an engine nobody has
    /// told otherwise bakes inside the frame exactly as it always did, so a
    /// path that has not opted in — the exporter's, which builds its own
    /// engine on its own device — cannot draw a provisional picture by
    /// omission. The Viewer's engine turns it on, and a frame whose lens is
    /// still being baked draws the lens the last frame drew (or, with none
    /// yet, no flare) instead of stopping for half a second of optics.
    pub fn set_deferred_flare_bakes(&self, deferred: bool) {
        self.lens_flare.set_deferred(deferred);
        self.lens_blur_bakes
            .deferred
            .store(deferred, std::sync::atomic::Ordering::Relaxed);
        self.cloud.set_deferred(deferred);
    }

    pub fn drop_project_textures(&mut self) {
        self.haze.drop_textures();
        self.cloud.drop_grids();
    }

    /// Forget everything this engine remembers between frames — flare bakes,
    /// compiled custom shaders, their counts — so an engine handed on
    /// ([`crate::engines::SharedGpu`]) gives the next renderer what a new engine would.
    pub fn reset(&self) {
        self.lens_flare.reset();
        self.lens_blur_bakes.reset();
        self.cloud.set_deferred(false);
        self.custom_shader.reset();
        self.let_go_of_lens_scatter();
    }

    /// Whether a flare bake is being made right now.
    ///
    /// Answered without waiting for the flare's own pipelines to finish
    /// compiling (see [`lens_flare::LazyFlare`]): nothing can be baking before
    /// there is anything to bake with.
    #[must_use]
    pub fn flare_bake_pending(&self) -> bool {
        self.lens_flare
            .ready()
            .is_some_and(lens_flare::LensFlareFx::bake_pending)
            || self.lens_blur_bakes.pending()
            || self.warms().iter().any(|w| w.pending())
    }

    /// A number that moves whenever a flare bake is queued or lands.
    ///
    /// What a caller compares either side of a render to answer the only
    /// question deferring the bake raises: *did this frame draw the lens its
    /// parameters name?* If the number moved, it may not have, and the frame
    /// must not be filed under a name that says it did — the frame caches are
    /// keyed by what is *in* a frame, and an entry that lies about
    /// that outlives every edit and undo that might have fixed it.
    #[must_use]
    pub fn flare_bake_generation(&self) -> u64 {
        // Zero until the flare engine exists, and honestly so: a bake cannot
        // have been queued or landed before there is one.
        self.lens_flare
            .ready()
            .map_or(0, |lf| {
                lf.generation.load(std::sync::atomic::Ordering::Relaxed)
            })
            .wrapping_add(
                self.lens_blur_bakes
                    .generation
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
            .wrapping_add(self.warms().iter().map(|w| w.generation()).sum())
            .wrapping_add(self.cloud.generation())
    }

    /// How many times a frame has drawn a lens flare with **other** optics
    /// than its parameters name — the deferred fallback to the lens
    /// the last frame drew, or no flare at all with none drawn yet.
    ///
    /// Read either side of a render, this is the exact answer to *may this
    /// frame be filed under the name taken before it?* If the number did not
    /// move, every flare in the frame drew the bake its parameters name and
    /// the name describes the pixels; if it moved, it does not, and the frame
    /// is made but not kept (the tiers are keyed by what is *in* a frame).
    ///
    /// It replaces [`Self::flare_bake_generation`] for that job. The
    /// generation moves whenever any bake is *queued* — a keyframed aperture
    /// keeps one queued permanently, which made every frame of every comp
    /// unbankable, flare or no flare. It stays for the other job it does:
    /// noticing that a bake has landed and the picture is worth making again.
    #[must_use]
    pub fn flare_substitutions(&self) -> u64 {
        self.lens_flare
            .ready()
            .map_or(0, |lf| {
                lf.substitutions.load(std::sync::atomic::Ordering::Relaxed)
            })
            .wrapping_add(
                self.lens_blur_bakes
                    .substitutions
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
            .wrapping_add(self.warms().iter().map(|w| w.substitutions()).sum())
            .wrapping_add(self.cloud.substitutions())
    }

    /// Start making a lens's bake now, before any frame asks to draw it.
    ///
    /// The same queue a deferred miss uses, offered by name so a caller that
    /// knows a lens is *about* to be wanted can have the optics started
    /// early — and so the rule that a frame made while a bake is in flight is
    /// unnameable can be checked without waiting on a real half-second of it.
    ///
    /// Answers whether it was queued: `false` when the key is already held or
    /// already baking, or when this machine gave us no bake thread. Queueing
    /// is never required — a miss makes the bake either way.
    pub fn warm_flare_bake(&self, key: u64, bake: &lens_flare::tables::FlareBake) -> bool {
        // The one flare call that *does* wait for the pipelines: a caller
        // asking for a bake by name has decided a flare is wanted.
        self.lens_flare.get().warm(key, bake)
    }

    pub fn take_kept<T: std::any::Any + Send>(&self) -> Option<Box<T>> {
        let mut kept = self
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let at = kept.iter().position(|k| k.is::<T>())?;
        kept.swap_remove(at).downcast().ok()
    }

    pub fn keep<T: std::any::Any + Send>(&self, value: Box<T>) {
        self.kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(value);
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::ComputePipeline,
        src: &wgpu::Texture,
        orig: &wgpu::Texture,
        dst: &wgpu::Texture,
        w: u32,
        h: u32,
        params: &[u8],
    ) {
        self.dispatch_matted(ctx, pipeline, src, orig, None, dst, w, h, params)
    }

    /// [`Self::dispatch`] with a **Matte** bound (docs/08 §2.6) — for
    /// the kernels that claim the matte inside their own maths, scaling the
    /// control the effect names (a blur's radius, a colour amount, a
    /// distortion's displacement) instead of taking the generic
    /// dissolve.
    ///
    /// `None` binds `src` in the matte's place. A texture binding cannot be left
    /// empty and a dummy 1×1 would be a second allocation per dispatch; the
    /// kernels never read it, because the uniform they were handed says the
    /// matte is off. That is the same "bound but not read" convention the `orig`
    /// slot already uses on the passes that pass `src` twice.
    #[allow(clippy::too_many_arguments)]
    fn dispatch_matted(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::ComputePipeline,
        src: &wgpu::Texture,
        orig: &wgpu::Texture,
        matte: Option<&wgpu::Texture>,
        dst: &wgpu::Texture,
        w: u32,
        h: u32,
        params: &[u8],
    ) {
        let groups = [w.div_ceil(8), h.div_ceil(8)];
        self.dispatch_groups(ctx, pipeline, src, orig, matte, dst, groups, params);
    }

    /// [`Self::dispatch_matted`] with the workgroup counts given, for a kernel
    /// whose workgroup is not the usual 8×8 square.
    #[allow(clippy::too_many_arguments)]
    fn dispatch_groups(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::ComputePipeline,
        src: &wgpu::Texture,
        orig: &wgpu::Texture,
        matte: Option<&wgpu::Texture>,
        dst: &wgpu::Texture,
        groups: [u32; 2],
        params: &[u8],
    ) {
        let ubuf = ctx.uniform_bytes("fx-params", params);
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-bind"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&ctx.image_view(src)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&ctx.image_view(orig)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&ctx.image_view(dst)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: ubuf.binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &ctx.image_view(matte.unwrap_or(src)),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.between_texels),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-enc");
        {
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-pass"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(pipeline);
            cpass.set_bind_group(0, &bind, &[]);
            cpass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        drop(enc);
    }
}

/// Fit a working texture into an `nw × nh` raster, centred: a larger target is
/// padded with transparent, a smaller one takes the middle out.
///
/// **In plain terms.** One effect — Tile (docs/08 §3.39) — can hand back
/// a bigger picture than it was given. Everything downstream of it works texel
/// by texel against pictures that must agree on their size, and a few places
/// cannot take a bigger picture at all (an adjustment layer blends against the
/// composite beneath it, which is comp-sized by definition). This is the one
/// function both cases go through: it grows a picture into its new margin, or
/// crops it back to the frame, and it costs *nothing at all* when the size
/// already matches — which is every effect but that one.
///
/// A plain `copy_texture_to_texture` of the overlap, after a clearing render
/// pass, so no pipeline and no sampling is involved: a pixel that survives is
/// the same pixel, bit for bit.
#[must_use]
pub fn fit_centred(ctx: &GpuContext, tex: wgpu::Texture, nw: u32, nh: u32) -> wgpu::Texture {
    let at = [centred(nw, tex.width()), centred(nh, tex.height())];
    fit_at(ctx, tex, nw, nh, at)
}

/// How far in [`fit_centred`] puts the old picture's corner, on one axis:
/// half the margin when it grows, half the cut, the other way, when it
/// shrinks.
#[must_use]
pub fn centred(n: u32, old: u32) -> i32 {
    if n >= old {
        ((n - old) / 2) as i32
    } else {
        -(((old - n) / 2) as i32)
    }
}

/// [`fit_centred`] with the old picture's top-left corner put `at` texels
/// into the new `nw × nh` raster, which may be left of or above it. A node
/// graph box sets its picture down off centre on a raster that reaches past
/// the frame.
#[must_use]
pub fn fit_at(
    ctx: &GpuContext,
    tex: wgpu::Texture,
    nw: u32,
    nh: u32,
    at: [i32; 2],
) -> wgpu::Texture {
    if tex.width() == nw && tex.height() == nh && at == [0, 0] {
        return tex;
    }
    let out = overwrite_texture(ctx, nw, nh, "fx-fit-centred");
    let span = |at: i32, old: u32, n: u32| {
        let src = at.min(0).unsigned_abs();
        let dst = at.max(0) as u32;
        let len = old.saturating_sub(src).min(n.saturating_sub(dst));
        (src, dst, len)
    };
    let (sx, dx, cw) = span(at[0], tex.width(), nw);
    let (sy, dy, ch) = span(at[1], tex.height(), nh);
    let src_origin = wgpu::Origin3d { x: sx, y: sy, z: 0 };
    let dst_origin = wgpu::Origin3d { x: dx, y: dy, z: 0 };
    let mut enc = ctx.encoder("fx-fit-centred");
    if cw != nw || ch != nh {
        // Clear first and explicitly: the copy below writes only the overlap,
        // and a margin that was never written is a margin whose contents are
        // the driver's business, not ours.
        let view = out.create_view(&Default::default());
        let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fx-fit-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
    }
    // Nothing overlaps: the cleared raster is the whole answer.
    if cw > 0 && ch > 0 {
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: src_origin,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &out,
                mip_level: 0,
                origin: dst_origin,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: cw,
                height: ch,
                depth_or_array_layers: 1,
            },
        );
    }
    drop(enc);
    out
}

pub fn lens_kernels() -> [fn(&GpuContext); 8] {
    [
        |ctx| drop(lens_blur::LensBlurFx::new(&ctx.device, ctx.working())),
        |ctx| drop(lens_dirt::LensDirtFx::new(&ctx.device, ctx.working())),
        |ctx| drop(camera_sensor::build(ctx)),
        |ctx| drop(lens_aberrations::build(ctx)),
        |ctx| drop(lens_scatter::LensScatterFx::new(ctx)),
        |ctx| drop(film::FilmFx::new(&ctx.device, ctx.working())),
        |ctx| drop(lens_warp::build(ctx, &engine::shared_layout(ctx))),
        |ctx| {
            let flare = lens_flare::LazyFlare::new(ctx);
            let flare = flare.get();
            flare.barrel_trace(&ctx.device);
            drop(lens_flare::detect::depth_pass(&ctx.device));
        },
    ]
}

/// A kernel's text for the project's colour depth. The kernels are written for
/// sixteen bits, and the picture one hands on has to be declared in the format
/// it is written in. What a kernel keeps for itself stays as it is.
pub(crate) fn at_depth(working: wgpu::TextureFormat, wgsl: &str) -> String {
    let format = match working {
        wgpu::TextureFormat::Rgba8Unorm => "rgba8unorm",
        wgpu::TextureFormat::Rgba32Float => "rgba32float",
        _ => return wgsl.to_owned(),
    };
    ["dst", "dst_tex", "out_tex"]
        .iter()
        .fold(wgsl.to_owned(), |text, out| {
            text.replace(
                &format!("var {out}: texture_storage_2d<rgba16float,"),
                &format!("var {out}: texture_storage_2d<{format},"),
            )
        })
}

/// A pass's output texture: one an earlier pass in this frame has finished
/// with, or a new one.
///
/// The reuse is what keeps a stack of effects from holding one frame-sized
/// texture per effect for the whole frame (`GpuContext::pool`). A texture only
/// comes back if it matches in size and format, and it arrives cleared, so the
/// caller cannot tell which it got.
fn work_texture(ctx: &GpuContext, w: u32, h: u32, label: &str) -> wgpu::Texture {
    ctx.cleared_work_texture(w, h)
        .unwrap_or_else(|| new_work_texture(ctx, w, h, label))
}

pub(crate) fn overwrite_texture(ctx: &GpuContext, w: u32, h: u32, label: &str) -> wgpu::Texture {
    ctx.recycled_texture(w, h)
        .unwrap_or_else(|| new_work_texture(ctx, w, h, label))
}

fn source_bounded_output(
    ctx: &GpuContext,
    src: &wgpu::Texture,
    w: u32,
    h: u32,
    label: &str,
) -> wgpu::Texture {
    if w <= src.width() && h <= src.height() {
        overwrite_texture(ctx, w, h, label)
    } else {
        work_texture(ctx, w, h, label)
    }
}

/// A work texture of its own, never one from the pool.
///
/// One caller, and it is a rule rather than a preference: `queue.write_texture`
/// is staged and runs at the head of the next submission, not where it was
/// asked for. A recycled texture is only safe because the commands that read it
/// were recorded first, and a queue write would jump every one of them.
fn new_work_texture(ctx: &GpuContext, w: u32, h: u32, label: &str) -> wgpu::Texture {
    new_texture_as(ctx, w, h, ctx.working(), label)
}

fn work_texture_as(
    ctx: &GpuContext,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::Texture {
    if format == ctx.working() {
        work_texture(ctx, w, h, label)
    } else {
        new_texture_as(ctx, w, h, format, label)
    }
}

fn new_texture_as(
    ctx: &GpuContext,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::Texture {
    ctx.work_made.set(ctx.work_made.get().saturating_add(1));
    // Charged to the governor's ledger before the driver is asked, so that what
    // the ledger says is held is what is held (docs/13 §3: "the ledger MUST
    // equal reality"). A texture taken back out of the pool is not charged
    // again — it is the same memory, handed round, which is the pool's whole
    // purpose.
    ctx.charge_vram(crate::texture_bytes(format, w, h));
    ctx.make_texture(&wgpu::TextureDescriptor {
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

impl GpuContext {
    fn effect_shader(&self, label: &str, source: &str) -> wgpu::ShaderModule {
        self.device
            .own_shader(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(at_depth(self.working(), source).into()),
            })
    }

    fn effect_layout(
        &self,
        label: &str,
        groups: &[&wgpu::BindGroupLayout],
    ) -> wgpu::PipelineLayout {
        self.device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                push_constant_ranges: &[],
            })
    }

    fn compute_pipeline(
        &self,
        label: &str,
        layout: Option<&wgpu::PipelineLayout>,
        module: &wgpu::ShaderModule,
        entry: &str,
    ) -> wgpu::ComputePipeline {
        self.device
            .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout,
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
    }
}
