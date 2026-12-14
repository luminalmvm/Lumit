use crate::GpuContext;
use std::sync::Arc;

/// The CPU bake, as something another thread can own and run.
///
/// An `Arc` rather than a borrowed `&dyn Fn` because the bake may be handed to
/// the bake thread and outlive the frame that asked for it. The caller
/// builds one per flare op per frame — a single small allocation beside a
/// pass that traces hundreds of thousands of rays.
pub type FlareBake = Arc<dyn Fn() -> FlareBakeData + Send + Sync>;

/// The resolved Lens flare op in lumit-gpu's own terms: plain numbers plus
/// the per-frame wavelength table, all derived by the caller (lumit-render)
/// from `lumit_core::fx::lens_flare` so the formulas live in one place.
#[derive(Debug, Clone)]
pub struct LensFlareOp {
    /// Manual light position as a fraction of the raster (x right, y down)
    /// — the caller divides its raster-pixel parameter by the raster.
    /// Still the position the frame-grid probe reasons about, and the centre
    /// of [`Self::manual_lights`].
    pub light_frac: [f32; 2],
    /// Manual mode's light list — one entry per light, whatever its size.
    /// Each entry is `[x, y, r, g, b, ext_x, ext_y]`: position and
    /// half-extent as raster fractions, colour in scene-linear RGB. A zero
    /// extent is a point source; a larger one is an AREA source, which the
    /// trace integrates per ray rather than replicating into samples (the
    /// earlier way, and what this layout's two extra floats replaced).
    /// Empty falls back to a single white light at [`Self::light_frac`].
    pub manual_lights: Vec<[f32; 7]>,
    /// Master gain; 0 short-circuits to the identity.
    pub intensity: f32,
    pub bands: Vec<FlareBand>,
    pub max_ghosts: u32,
    /// 0..1 coating blend.
    pub coating: f32,
    /// Focus distance, metres; the sensor shift derives from it and
    /// the bake's focal length inside the apply.
    pub focus_m: f32,
    /// Working f-stop: the stop-down scale derives from it and the
    /// bake's native f-number inside the apply.
    pub fstop: f32,
    pub blades: u32,
    /// Iris rotation, degrees.
    pub aperture_rotation_deg: f32,
    /// 0..1 iris roundness (the wide-open blend applies inside the apply).
    pub roundness: f32,
    pub round_stops: f32,
    /// 0..1 iris edge softness.
    pub aperture_softness: f32,
    /// Ghost blur radius in raster pixels (px@comp).
    pub ghost_softness: f32,
    pub grid: u32,
    /// Flare-buffer divisor (2 on Draft, else 1).
    pub flare_div: u32,
    /// Raster px per sensor mm at the FULL raster width (lumit_core
    /// `screen_transform(w)`); the flare buffer's own transform scales by
    /// its divisor.
    pub screen_transform: f32,
    pub sensor_w_mm: f32,
    pub starburst_intensity: f32,
    /// Whole-flare scale about the optical centre (ghosts and starbursts).
    pub scale: f32,
    /// Horizontal squeeze about the frame centre.
    pub anamorphic: f32,
    /// Source mode: 0 Manual, 1 Matte, 2 Lights (resolves as Manual until
    /// light layers land).
    pub source: u32,
    /// Matte mode's soft luma gate (lumit_core `threshold_gate`).
    pub threshold: f32,
    pub threshold_softness: f32,
    /// Scene-linear RGB multiplying every light's colour.
    pub light_tint: [f32; 3],
    /// Matte/Lights: whether a detected source's own colour tints its flare.
    pub use_source_colour: bool,
    /// Matte mode: read the matte inverted (`1 − rgb`) when detecting, so its
    /// dark parts are the lights — the uniform matte row's Invert.
    pub matte_invert: bool,
    /// How the flare element combines with the layer under it — an index
    /// into `lumit_core::fx::lens_flare::params::BLEND_OPTIONS`.
    pub blend: u32,
    /// 0..1.
    pub mix: f32,
    /// `lumit_core::fx::lens_flare::grid::bake_key` of the op — the bake cache key.
    pub bake_key: u64,
    pub max_lights: u32,
    pub matte_hides: bool,
    pub glare: f32,
    pub rings: f32,
    pub ring_size_rad: f32,
    pub edge_bloom: f32,
    pub barrel: [f32; 3],
    pub barrel_traced: f32,
    pub sensor_edges: u32,
    pub ghost_tint: [f32; 3],
    pub dust: [[f32; 4]; 16],
    pub dust_depth: [f32; 16],
}

/// One traced wavelength band with its radiometric sub-samples —
/// restated from `lumit_core::fx::lens_flare::spectral::SpectralBand` because this
/// crate does not depend on lumit-core. The geometry is traced once at
/// [`Self::traced_nm`]; the energy is carried at the eight sub-samples,
/// each reading the baked reflectance table at its own wavelength. The
/// caller folds the ghost energy gain and Ghost intensity into
/// [`Self::sub_rgb`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlareBand {
    /// The wavelength the geometry is traced at (dispersion-scaled).
    pub traced_nm: f32,
    /// Reflectance-table lambda index per sub-sample.
    pub sub_idx: [u32; 8],
    /// Linear working RGB weight per sub-sample.
    pub sub_rgb: [[f32; 3]; 8],
}

/// The bake handed across the crate seam: plain buffers, no lumit-core
/// types. Produced by the caller from `lumit_core::fx::lens_flare::bake::bake`
/// only when the cache misses (the `bake` argument of
/// [`FxEngine::lens_flare`] is lazy).
#[derive(Debug, Clone)]
pub struct FlareBakeData {
    /// Surface rows: radius, z, semi_ap, cauchy_a, cauchy_b,
    /// coating_layers, is_stop, pad — the WGSL `Surface` layout.
    pub surfaces: Vec<[f32; 8]>,
    /// Ranked ghost pairs, brightest first.
    pub ghosts: Vec<[u32; 4]>,
    /// Each pair's image spread (fraction of the sensor diagonal), parallel
    /// to `ghosts` — the adaptive grid budget's input.
    pub spreads: Vec<f32>,
    /// Sensor plane z, mm.
    pub sensor_z_mm: f32,
    /// Focal length, mm — the in-shader light direction's z.
    pub focal_mm: f32,
    /// Native f-number (the stop-down and wide-open-roundness reference).
    pub native_fstop: f32,
    /// Pupil spray radius, mm.
    pub pupil_mm: f32,
    /// Ray start z, mm.
    pub start_z_mm: f32,
    /// The bake's auto-exposure gain, multiplied into every ghost's energy.
    pub energy_gain: f32,
    /// The per-surface spectral reflectance table, flat in the
    /// lumit-core layout: `[surface][direction 0 = forward, 1 = reverse]
    /// [lambda 69][cos 16]`. The trace kernel reads it in place of solving a
    /// thin-film stack per ray.
    pub reflectance: Vec<f32>,
    /// Starburst sprite, `sb_fields × sb_res²` RGB triplets, slice-major.
    pub starburst: Vec<f32>,
    pub sb_res: u32,
    /// Field-angle slices in `starburst`: the sprite is baked at
    /// several field angles, because the mechanical stops clip the iris
    /// into a cat's-eye off-axis, and the combine blends the two slices
    /// bracketing each light. Uploaded as one atlas `sb_res` wide by
    /// `sb_res × sb_fields` tall; 0 is read as 1 (a single on-axis slice).
    pub sb_fields: u32,
    pub pupil_side: u32,
}

/// What the frame-time spread probe reads from a cached bake,
/// handed back across the crate seam to the caller's `probe` closure (the
/// same lazy-callback pattern as the bake itself — the formulas stay in
/// lumit-core, which this crate deliberately does not depend on).
pub struct FlareProbeBake<'a> {
    /// Surface rows in the `FlareBakeData` layout.
    pub surfaces: &'a [[f32; 8]],
    /// Ranked ghost pairs, brightest first.
    pub ghosts: &'a [[u32; 4]],
    /// Sensor plane z, mm.
    pub sensor_z_mm: f32,
    /// Focal length, mm.
    pub focal_mm: f32,
    pub native_fstop: f32,
    /// Pupil spray radius, mm.
    pub pupil_mm: f32,
    /// Ray start z, mm.
    pub start_z_mm: f32,
    /// Each pair's bake-time image spread, parallel to `ghosts` — the rung
    /// floor the probe's budget plan raises from.
    pub spreads: &'a [f32],
    /// How many ranked pairs this frame renders — the probe stops there.
    pub pair_count: usize,
}

pub(super) struct GpuBaked {
    pub(super) surfaces: wgpu::Buffer,
    pub(super) reflectance: wgpu::Buffer,
    pub(super) surface_count: u32,
    /// The raw surface rows, retained for [`FlareProbeBake`] —
    /// a few hundred bytes beside the uploaded buffer.
    pub(super) surface_rows: Vec<[f32; 8]>,
    pub(super) ghosts: Vec<[u32; 4]>,
    pub(super) spreads: Vec<f32>,
    pub(super) sensor_z_mm: f32,
    pub(super) focal_mm: f32,
    pub(super) native_fstop: f32,
    pub(super) pupil_mm: f32,
    pub(super) start_z_mm: f32,
    pub(super) energy_gain: f32,
    pub(super) starburst: wgpu::Texture,
    pub(super) pupil_side: u32,
}

/// How many blend modes the combine kernel's `flare_blend` implements — the
/// length of `lumit_core::fx::lens_flare::params::BLEND_OPTIONS`, pinned by
/// test. An index past the last option clamps rather than faulting.
pub const BLEND_COUNT: u32 = 13;

/// Distinct sources detection may find, and so the light slots the trace
/// carries — must equal `lumit_core::fx::lens_flare::params::MAX_SOURCES` (pinned by
/// test). One source is one slot however large it is: an area
/// source is integrated inside the ray loop, not replicated into samples.
pub const MAX_SOURCES: u32 = 16;

pub(super) const NO_BOUNCE: u32 = u32::MAX;
pub type ProbeAnswer = (Vec<u32>, Vec<u32>);
pub(super) const BARREL: u32 = u32::MAX - 1;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuCombo {
    pub(super) bounce1: u32,
    pub(super) bounce2: u32,
    pub(super) lambda_nm: f32,
    pub(super) barrel: f32,
    /// Index into the band table: the combo names the band, the
    /// band's eight sub-samples carry the colour the combo used to.
    pub(super) band: u32,
    /// The third and fourth bounces of a four-bounce path, or
    /// `NO_BOUNCE` for the two-bounce ghosts that were all this struct held
    /// until then. They took two of the padding slots, so the layout — and
    /// every stride around it — is unchanged.
    pub(super) bounce3: u32,
    pub(super) bounce4: u32,
    /// This ghost's own **Fresnel number**, which sets how fine the
    /// diffraction fringes on its rim are; `0` leaves the plain analytic
    /// polygon. It took the struct's last padding slot, so the layout — and
    /// every stride around it — is again unchanged.
    pub(super) ring_fresnel: f32,
}

/// One radiometric sub-sample in the WGSL `BandSub` layout, at
/// `band * 8 + k`: where in the reflectance table its wavelength sits, and
/// its RGB weight with the frame's energy gain already folded in.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuBandSub {
    lambda_idx: u32,
    r: f32,
    g: f32,
    b: f32,
}

/// The band table for a frame's `op.bands`, with `gain` folded into every
/// sub-sample weight — the trace kernel's binding 8.
pub(super) fn band_subs_of(bands: &[FlareBand], gain: f32) -> Vec<GpuBandSub> {
    let mut out = Vec::with_capacity(bands.len() * 8);
    for band in bands {
        for k in 0..8 {
            let rgb = band.sub_rgb[k];
            out.push(GpuBandSub {
                lambda_idx: band.sub_idx[k],
                r: rgb[0] * gain,
                g: rgb[1] * gain,
                b: rgb[2] * gain,
            });
        }
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuSurface {
    row: [f32; 8],
}

/// One flare source in the WGSL `Light` layout: pos.xy, rgb, the source's
/// half-extent as a raster fraction, one pad.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuLight {
    pub(super) row: [f32; 8],
}

pub(super) fn upload_bake(ctx: &GpuContext, data: &FlareBakeData) -> GpuBaked {
    use wgpu::util::DeviceExt;
    let rows: Vec<GpuSurface> = data
        .surfaces
        .iter()
        .map(|&row| GpuSurface { row })
        .collect();
    let surfaces = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-lens-flare-surfaces"),
            contents: bytemuck::cast_slice(&rows),
            usage: wgpu::BufferUsages::STORAGE,
        });
    // A bake with no surfaces has no table; WGSL cannot bind an empty
    // buffer, so one zero stands in (every lookup then reads out of range
    // and returns 0, exactly as the CPU's `table.get` does).
    let table: &[f32] = if data.reflectance.is_empty() {
        &[0.0]
    } else {
        &data.reflectance
    };
    let reflectance = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-lens-flare-reflectance"),
            contents: bytemuck::cast_slice(table),
            usage: wgpu::BufferUsages::STORAGE,
        });
    let float_texture = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, bytes: &[u8]| {
        ctx.device.create_texture_with_data(
            &ctx.queue,
            &wgpu::TextureDescriptor {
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
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytes,
        )
    };
    // The starburst's RGB triplets pad to rgba32float rows (alpha unused);
    // f32 keeps the CPU/GPU oracle tight.
    let mut rgba = Vec::with_capacity(data.starburst.len() / 3 * 4);
    for rgb in data.starburst.chunks_exact(3) {
        rgba.extend_from_slice(rgb);
        rgba.push(0.0f32);
    }
    // One atlas, the field slices stacked vertically, so `sb_tex`
    // stays a plain 2D texture and the combine offsets its taps by slice.
    let starburst = float_texture(
        "fx-lens-flare-starburst",
        data.sb_res,
        data.sb_res * data.sb_fields.max(1),
        wgpu::TextureFormat::Rgba32Float,
        bytemuck::cast_slice(&rgba),
    );
    GpuBaked {
        surfaces,
        reflectance,
        surface_count: data.surfaces.len() as u32,
        surface_rows: data.surfaces.clone(),
        ghosts: data.ghosts.clone(),
        spreads: data.spreads.clone(),
        sensor_z_mm: data.sensor_z_mm,
        focal_mm: data.focal_mm,
        native_fstop: data.native_fstop,
        pupil_mm: data.pupil_mm,
        start_z_mm: data.start_z_mm,
        energy_gain: data.energy_gain,
        starburst,
        pupil_side: data.pupil_side,
    }
}
