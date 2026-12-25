use super::bake::FlareBaked;
use super::coating::{FlareSurface, COATING_AS_FILE};
use super::params::LensFlareParams;

/// The Quality tier's grid base scaled by the Detail dial, the
/// one place the multiplication lives so the CPU reference and the GPU
/// dispatch cannot disagree about rounding.
pub fn detail_base(tier_base: u32, detail: f32) -> u32 {
    ((tier_base as f32 * detail.clamp(0.25, 4.0)).round() as u32).max(8)
}

/// The Quality tier's traced wavelength count scaled by the Detail dial. The
/// dial must scale BOTH axes of the budget: the owner's EF 70-200 wore a
/// toothed corona that more rays barely touched, because each of Ultra's 32
/// discrete wavelengths paints its own rim and the teeth were the 32 rims
/// fanned radially — spectral banding, dissolved only by more bands. Capped
/// at 64: combos scale linearly with it.
pub fn detail_lambda(tier_lambda: u32, detail: f32) -> u32 {
    ((tier_lambda as f32 * detail.clamp(0.25, 4.0)).round() as u32).clamp(3, 64)
}

pub fn baked_view(
    surfaces: &[[f32; 8]],
    pairs: &[[u32; 4]],
    sensor_z_mm: f32,
    focal_mm: f32,
    native_fstop: f32,
    pupil_mm: f32,
    start_z_mm: f32,
) -> FlareBaked {
    FlareBaked {
        surfaces: surfaces
            .iter()
            .map(|r| FlareSurface {
                radius_mm: r[0],
                z_mm: r[1],
                semi_ap_mm: r[2],
                cauchy_a: r[3],
                cauchy_b: r[4],
                coating_layers: r[5],
                is_stop: r[6],
                coating_design: COATING_AS_FILE as f32,
            })
            .collect(),
        sensor_z_mm,
        focal_mm,
        native_fstop,
        front_semi_ap: 0.0,
        pupil_mm,
        start_z_mm,
        pairs: pairs.to_vec(),
        spreads: Vec::new(),
        energy_gain: 0.0,
        starburst: Vec::new(),
        reflectance: Vec::new(),
        pupil: Vec::new(),
        vignette: Vec::new(),
    }
}

/// The flare buffer's dimensions once padding for Squeeze/Scale is applied. A
/// squeeze or Scale below 1 samples PAST the base buffer in the combine, and
/// the zero-outside tap honestly showed nothing there — the owner's "cuts to
/// black at the edges". The buffer renders larger instead, up to 2× per axis
/// (the working Squeeze floor is 0.5), with the geometry centred so the
/// combine only adds a constant offset. Mirrored in lumit-gpu (pinned by
/// test); the clamps match `cpu_combine`'s.
pub fn flare_pad_dims(fw: u32, fh: u32, squeeze: f32, scale: f32) -> (u32, u32) {
    let squeeze = squeeze.clamp(0.25, 4.0);
    let fscale = scale.clamp(0.05, 20.0);
    let px = (1.0 / (squeeze * fscale)).clamp(1.0, 2.0);
    let py = (1.0 / fscale).clamp(1.0, 2.0);
    (
        ((fw as f32) * px).ceil() as u32,
        ((fh as f32) * py).ceil() as u32,
    )
}

/// The effective iris roundness for a working f-stop: wide open a
/// real iris retracts behind the housing's circular bore, so ghosts go
/// round whatever the blade count; about three stops down the polygon is fully
/// back.
pub fn effective_roundness(roundness: f32, fstop: f32, native_fstop: f32) -> f32 {
    let native = native_fstop.max(0.7);
    let wide_open = (1.0 - (fstop / native - 1.0).clamp(0.0, 2.0) / 2.0).clamp(0.0, 1.0);
    roundness.max(wide_open)
}

pub fn round_to(native_fstop: f32, round_stops: f32) -> f32 {
    native_fstop * (0.5 * round_stops.max(0.0)).exp2()
}

/// A twentieth of a stop — the step [`bake_params`] snaps the working
/// f-number to. A stop is a factor of √2 in f-number, so the step is
/// `2^(1/40)`, about 1.7%.
pub const FSTOP_BAKE_STEP_STOPS: f32 = 0.05;

/// The step the remaining continuous iris dials snap to (degrees for the
/// rotation, a fraction of the 0..1 range for roundness and softness).
pub const APERTURE_ROTATION_BAKE_STEP_DEG: f32 = 0.5;
pub const APERTURE_BAKE_STEP: f32 = 1.0 / 256.0;

fn snap(v: f32, step: f32) -> f32 {
    if !v.is_finite() {
        return v;
    }
    // `+ 0.0` folds -0.0 onto 0.0: a rotation keyframed through zero can land
    // on the negative one, and the key hashes bits, so the two would ask the
    // cache for the same iris under different names.
    (v / step).round() * step + 0.0
}

/// The aperture the **bake** sees, which is the frame's aperture with
/// its continuous dials snapped to a step fine enough not to be seen.
///
/// In plain terms: the bake precomputes one thing that depends on the iris, the
/// starburst sprite (a Fourier transform of the hole's shape). An *animated*
/// f-stop asks for a slightly different iris on every single frame. Snapping
/// the dials means a run of frames shares one sprite: a half-stop ramp needs
/// about ten of them.
///
/// What is *not* snapped is everything the frame itself computes — the ghost
/// trace's own stop scale, the iris mask it draws each ghost's rim with, the
/// wide-open blend it applies there. Those stay continuous, so the
/// ghosts move and shrink smoothly as the iris closes; what steps is the
/// starburst's shape, by about 1.7% of the f-number a step.
///
/// Applied inside the keys and the bakes alike, so a key and the
/// bake it names can never disagree about which aperture was used.
#[must_use]
pub fn bake_params(p: &LensFlareParams) -> LensFlareParams {
    let mut q = *p;
    q.fstop = if p.fstop.is_finite() && p.fstop > 0.0 {
        // Stops, not f-numbers: an even step in f-number would be far finer
        // than it needs to be wide open and far coarser than it may be at
        // f/22. One stop is a factor of √2, hence the halves.
        let stops = 2.0 * p.fstop.log2();
        (snap(stops, FSTOP_BAKE_STEP_STOPS) * 0.5).exp2()
    } else {
        p.fstop
    };
    q.aperture_rotation_deg = snap(p.aperture_rotation_deg, APERTURE_ROTATION_BAKE_STEP_DEG);
    q.roundness = snap(p.roundness, APERTURE_BAKE_STEP);
    q.aperture_softness = snap(p.aperture_softness, APERTURE_BAKE_STEP);
    let ex = &mut q.extras;
    for v in [
        &mut ex.sensor_ghosts,
        &mut ex.wear,
        &mut ex.interior_dust,
        &mut ex.fibres,
        &mut ex.dust_strength,
        &mut ex.round_stops,
    ] {
        *v = snap(*v, APERTURE_BAKE_STEP);
    }
    if ex.interior_dust <= 0.0 && ex.fibres <= 0.0 {
        ex.dust_strength = 1.0;
    }
    if ex.body == 0 {
        ex.sensor_ghosts = 1.0;
    }
    q
}

/// The bake-relevant parameter subset hashed into the cache key: everything
/// the baked tables depend on, quantised through `to_bits` so equal floats
/// key equally. Light position, intensities, dispersion, coating, quality
/// and mix are frame-time inputs and deliberately absent — animating them
/// never rebakes.
pub fn bake_key(p: &LensFlareParams) -> u64 {
    bake_key_with(p, None)
}

/// [`bake_key`] with a custom prescription in play: the `lens_file`
/// override's content hash folds in, so editing the file (or clearing it)
/// rebakes and two different files never share a cache slot.
pub fn bake_key_with(p: &LensFlareParams, lens_text_hash: Option<u64>) -> u64 {
    // The aperture as the bake will see it, never as the frame holds
    // it: two f-stops inside one step bake identically, so they must key
    // identically or the cache would hand one of them the other's optics.
    let q = &bake_params(p);
    let ex = &q.extras;
    [
        q.fstop,
        q.aperture_rotation_deg,
        q.roundness,
        q.aperture_softness,
        ex.wear,
        ex.interior_dust,
        ex.fibres,
        ex.dust_strength,
        ex.round_stops,
    ]
    .into_iter()
    .map(|v| u64::from(v.to_bits()))
    .chain([u64::from(q.blades), u64::from(ex.shape), ex.aperture_key])
    .fold(glass_key_with(p, lens_text_hash), fold)
}

pub fn glass_key_with(p: &LensFlareParams, lens_text_hash: Option<u64>) -> u64 {
    let q = &bake_params(p);
    let ex = &q.extras;
    [
        u64::from(q.lens),
        u64::from(ex.body),
        u64::from(ex.sensor_ghosts.to_bits()),
        u64::from(ex.sensor_w_mm.to_bits()),
    ]
    .into_iter()
    .chain(q.coating_elements.into_iter().map(u64::from))
    .chain(lens_text_hash.into_iter().flat_map(|text| [1, text]))
    .fold(0xcbf2_9ce4_8422_2325_u64, fold)
}

fn fold(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0000_0100_0000_01b3)
}

/// FNV-1a of a custom .lens file's text — [`bake_key_with`]'s ingredient,
/// computed by the caller that read the file (lumit-render, following the
/// LUT pattern of doing the IO outside the engine-pure bake).
pub fn lens_text_hash(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
