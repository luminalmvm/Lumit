use super::iris::FlareIrisData;
use crate::GpuContext;
use std::sync::{Arc, Mutex};

/// The CPU bake, in its two halves.
///
/// The glass is the slow one: an `Arc` rather than a borrowed `&dyn Fn` because
/// it may be handed to the bake thread and outlive the frame that asked for it.
/// The iris is quick enough to be asked for inside the frame, and is told the
/// lens's native f-number, which only the glass knows.
#[derive(Clone)]
pub struct FlareBake {
    pub glass: Arc<dyn Fn() -> FlareBakeData + Send + Sync>,
    pub iris: Arc<dyn Fn(f32) -> FlareIrisData + Send + Sync>,
}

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
    /// extent is a point source; a larger one is an area source, flared cell
    /// by cell from [`Self::even_area`].
    /// Empty falls back to a single white light at [`Self::light_frac`].
    pub manual_lights: Vec<[f32; 7]>,
    pub even_area: Vec<[f32; 8]>,
    pub px_scale: f32,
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
    /// `lumit_core::fx::lens_flare::grid::bake_key` of the op: the lens and the
    /// iris in front of it.
    pub bake_key: u64,
    /// The lens alone, which is what the slow half of the bake is kept under.
    pub glass_key: u64,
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
    /// How much of each entrance-pupil point's light the lens's own stops let
    /// past, per field angle: what the starburst's iris is seen through.
    pub vignette: Vec<f32>,
}

/// What the caller needs of a cached bake to say which walls of the barrel
/// send light onto the picture this frame. The maths stays in lumit-core, which
/// this crate deliberately does not depend on.
pub struct FlareProbeBake<'a> {
    /// Surface rows in the `FlareBakeData` layout.
    pub surfaces: &'a [[f32; 8]],
    /// Sensor plane z, mm.
    pub sensor_z_mm: f32,
    /// Focal length, mm.
    pub focal_mm: f32,
    pub native_fstop: f32,
    /// Pupil spray radius, mm.
    pub pupil_mm: f32,
    /// Ray start z, mm.
    pub start_z_mm: f32,
}

pub(super) type PackedReflectance = Mutex<Option<(Vec<u32>, wgpu::Buffer)>>;

pub(super) struct GpuGlass {
    pub(super) surfaces: wgpu::Buffer,
    pub(super) vignette: wgpu::Buffer,
    reflectance: Vec<f32>,
    pub(super) packed: PackedReflectance,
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
}

const REFL_LAMBDA_BINS: usize = 69;
const REFL_COS_BINS: usize = 16;

impl GpuGlass {
    pub(super) fn pack(
        &self,
        ctx: &GpuContext,
        bands: &[FlareBand],
        pupil: &[f32],
        packed: &PackedReflectance,
    ) -> wgpu::Buffer {
        use wgpu::util::DeviceExt;
        let subs: Vec<u32> = bands.iter().flat_map(|b| b.sub_idx).collect();
        if let Ok(held) = packed.lock() {
            if let Some((_, buffer)) = held.as_ref().filter(|(key, _)| *key == subs) {
                return buffer.clone();
            }
        }
        let rows = self.surface_count as usize * 2;
        let mut out = Vec::with_capacity(rows * REFL_COS_BINS * subs.len() + pupil.len() + 4);
        for row in 0..rows {
            for cos in 0..REFL_COS_BINS {
                out.extend(subs.iter().map(|&lambda| {
                    let at = (row * REFL_LAMBDA_BINS + lambda as usize) * REFL_COS_BINS + cos;
                    self.reflectance.get(at).copied().unwrap_or(0.0)
                }));
            }
        }
        out.extend_from_slice(pupil);
        out.resize(out.len().div_ceil(4).max(1) * 4, 0.0);
        let buffer = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-reflectance"),
                contents: bytemuck::cast_slice(&out),
                usage: wgpu::BufferUsages::STORAGE,
            });
        if let Ok(mut held) = packed.lock() {
            *held = Some((subs, buffer.clone()));
        }
        buffer
    }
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

pub const SHAPE_CELLS: usize = 961;
pub const SHAPE_SPARE: f32 = 8.0 / 7.0;

/// Copies of the starburst, each half the size of the one before.
pub(super) const STAR_LEVELS: u32 = 6;

pub(super) const NO_BOUNCE: u32 = u32::MAX;
pub type ProbeAnswer = Vec<u32>;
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

pub(super) type LightRow = [f32; 8];

pub(super) const LIGHT_BYTES: u64 = 32;

/// The lights buffer of a frame whose lights are placed: the rows, then the
/// one map every area light shares. Second is whether any light has an area.
pub(super) fn placed_lights(op: &LensFlareOp) -> (Vec<LightRow>, u32, bool) {
    let max = MAX_SOURCES as usize;
    let mut rows = vec![[0.0; 8]; 2 * max];
    let [r, g, b] = op.light_tint;
    let alone = [[op.light_frac[0], op.light_frac[1], r, g, b, 0.0, 0.0]];
    let lights = if op.manual_lights.is_empty() {
        &alone[..]
    } else {
        &op.manual_lights[..op.manual_lights.len().min(max)]
    };
    let mut any = false;
    for (k, &[x, y, r, g, b, ex, ey]) in lights.iter().enumerate() {
        let soft = (ex > 0.0 || ey > 0.0) && op.even_area.len() == SHAPE_CELLS;
        any |= soft;
        rows[k] = [x, y, r, g, b, ex, ey, 0.0];
        rows[max + k] = [
            x,
            y,
            ex * SHAPE_SPARE,
            ey * SHAPE_SPARE,
            0.0,
            f32::from(u8::from(soft)),
            0.0,
            0.0,
        ];
    }
    if any {
        rows.extend_from_slice(&op.even_area);
    }
    (rows, lights.len() as u32, any)
}

pub(super) fn upload_glass(ctx: &GpuContext, data: FlareBakeData) -> GpuGlass {
    use wgpu::util::DeviceExt;
    let table = |label: &str, contents: &[u8]| {
        ctx.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
    };
    let passes: Vec<u16> = data
        .vignette
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16)
        .collect();
    GpuGlass {
        surfaces: table(
            "fx-lens-flare-surfaces",
            bytemuck::cast_slice(&data.surfaces),
        ),
        vignette: table("fx-lens-flare-vignette", bytemuck::cast_slice(&passes)),
        reflectance: data.reflectance,
        packed: Mutex::new(None),
        surface_count: data.surfaces.len() as u32,
        surface_rows: data.surfaces,
        ghosts: data.ghosts,
        spreads: data.spreads,
        sensor_z_mm: data.sensor_z_mm,
        focal_mm: data.focal_mm,
        native_fstop: data.native_fstop,
        pupil_mm: data.pupil_mm,
        start_z_mm: data.start_z_mm,
        energy_gain: data.energy_gain,
    }
}

pub(super) fn float_atlas(ctx: &GpuContext, width: u32, height: u32) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-lens-flare-starburst"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: STAR_LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    })
}
