use super::bake::FlareBaked;
use super::coating::{FlareSurface, COATING_AS_FILE};
use super::params::{sensor_diag_mm, LensFlareParams};
use super::trace::trace_splat;

/// The pupil grid one ghost pair gets, from the Quality ladder's base
/// (times the Detail dial) and the pair's image spread. A frame-filling
/// defocused ghost is undersampled by a flat grid and shows its cell facets,
/// so big spreads earn more. The HALF rung for tight blobs is gone: a small
/// ghost is not a cheap ghost — its caustic rim carries structure the
/// blob-size probe cannot see, and the owner's EF 70-200 rendered that rim as
/// sunflower teeth at Ultra. Shared by the CPU reference and the GPU dispatch
/// so both trace the same rays.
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

/// The largest quad cell a frame tolerates, as a fraction of the sensor
/// diagonal: the frame-time probe below raises a pair's grid until
/// its worst cell sits under this. 0.005 of the diagonal is ~5.5 px at
/// 1080p — under the eye's line-detection threshold once 4×MSAA feathers
/// the edge.
pub const FRAME_CELL_FRAC: f32 = 0.005;

/// How far past the bake-spread grid the frame-time probe may push one
/// pair: a fold can demand an unbounded grid, and ray cost is
/// quadratic in the side, so the boost is capped at 3× the rung grid.
pub const FRAME_BOOST_CAP: u32 = 3;

/// Per-pair grid NEED for THIS FRAME's light. The bake spread is a
/// global bounding-box measure and misses folds: a pair whose image stays
/// the same overall size can still stretch 6× locally near a caustic at a
/// corner light, and those cells were the owner's choppy polyline edges.
/// A 12×12 weight-gated probe per renderable pair at the actual light
/// direction (so the grid adapts at runtime to this frame's light)
/// measures the worst adjacent-ray
/// landing distance; cell size shrinks inversely with the grid side, so
/// the side that puts the worst cell under [`FRAME_CELL_FRAC`] is
/// `(G−1) · d_max / target + 1`. Returned per pair (1.0 = no need);
/// [`boost_grid`] applies it WITHOUT ever lowering the bake floor. Manual
/// mode only — Matte lights exist GPU-side, so both twins keep the bake
/// grids there and parity holds.
pub(crate) fn frame_grid_needs(
    baked: &FlareBaked,
    pair_count: usize,
    dir: [f32; 3],
    coating: f32,
    stop_scale: f32,
    sensor_shift_mm: f32,
    sensor_w_mm: f32,
) -> Vec<f32> {
    const G: usize = 12;
    let sensor_diag = sensor_diag_mm(sensor_w_mm);
    let target_mm = FRAME_CELL_FRAC * sensor_diag;
    let unit = |i: usize| (i as f32 / (G - 1) as f32) * 2.0 - 1.0;
    use rayon::prelude::*;
    baked.pairs[..pair_count.min(baked.pairs.len())]
        .par_iter()
        .map(|&path| {
            let mut landings: Vec<Option<[f32; 2]>> = vec![None; G * G];
            for j in 0..G {
                for i in 0..G {
                    let (u, v) = (unit(i), unit(j));
                    if u * u + v * v > 1.0 {
                        continue;
                    }
                    let o = [
                        u * baked.pupil_mm * stop_scale,
                        v * baked.pupil_mm * stop_scale,
                        baked.start_z_mm,
                    ];
                    landings[j * G + i] = trace_splat(
                        baked,
                        path,
                        550.0,
                        o,
                        dir,
                        coating,
                        stop_scale,
                        sensor_shift_mm,
                    )
                    .and_then(|(pos, wgt)| (wgt > 1e-6).then_some(pos));
                }
            }
            let mut d_max = 0.0_f32;
            for j in 0..G {
                for i in 0..G {
                    let Some(a) = landings[j * G + i] else {
                        continue;
                    };
                    for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                        if ni >= G || nj >= G {
                            continue;
                        }
                        if let Some(b) = landings[nj * G + ni] {
                            d_max = d_max.max((a[0] - b[0]).hypot(a[1] - b[1]));
                        }
                    }
                }
            }
            if d_max > 0.0 {
                ((G - 1) as f32 * d_max / target_mm + 1.0).min(4096.0)
            } else {
                1.0
            }
        })
        .collect()
}

/// Apply one pair's frame-time grid need to its bake-spread grid:
/// never below the bake floor, never past [`FRAME_BOOST_CAP`]× it, always
/// inside `pair_grid`'s 8..512 clamp.
pub(crate) fn boost_grid(pair_grid: u32, need: f32) -> u32 {
    let cap = pair_grid.saturating_mul(FRAME_BOOST_CAP);
    pair_grid.max((need.round() as u32).min(cap)).clamp(8, 512)
}

/// Extra rays the frame-time probe may add, as a fraction of the frame's
/// rung baseline. Uncapped, the probe septupled a frame's cost —
/// every fold demanded its 3× grid at once. Half again over the baseline
/// keeps the boost a bounded, predictable spend.
pub const FRAME_RAY_HEADROOM: f32 = 0.5;

/// The frame's final per-pair grids: each pair's rung grid,
/// raised toward its [`frame_grid_needs`] want under a shared ray budget —
/// [`FRAME_RAY_HEADROOM`] extra over the rung baseline, spent worst local
/// stretch first (ties keep rank order, §2.4 determinism), partial grants
/// when the budget runs short. Computed ONCE per frame in lumit-core and
/// carried across the GPU seam as plain numbers, so the CPU reference and
/// the GPU dispatch cannot disagree about a single ray.
pub fn plan_frame_grids(base_side: u32, spreads: &[f32], needs: &[f32]) -> Vec<u32> {
    let n = needs.len();
    let rung: Vec<u32> = (0..n)
        .map(|i| pair_grid(base_side, spreads.get(i).copied().unwrap_or(1.0)))
        .collect();
    let mut out = rung.clone();
    let sq = |g: u32| u64::from(g) * u64::from(g);
    let baseline: u64 = rung.iter().map(|&g| sq(g)).sum();
    let mut budget = (baseline as f64 * f64::from(FRAME_RAY_HEADROOM)) as u64;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let ra = needs[a] / rung[a] as f32;
        let rb = needs[b] / rung[b] as f32;
        rb.partial_cmp(&ra)
            .unwrap_or(core::cmp::Ordering::Equal)
            .then(a.cmp(&b))
    });
    for i in order {
        let want = boost_grid(rung[i], needs[i]);
        if want <= rung[i] || budget == 0 {
            continue;
        }
        let extra = sq(want) - sq(rung[i]);
        let grant = if extra <= budget {
            want
        } else {
            ((budget + sq(rung[i])) as f64).sqrt().floor() as u32
        };
        let grant = grant.clamp(rung[i], 512);
        budget -= sq(grant) - sq(rung[i]);
        out[i] = grant;
    }
    out
}

/// [`frame_grid_needs`] from the plain buffers the GPU seam carries (the
/// `FlareBakeData` shape): lumit-render runs the probe against the
/// GPU's cached bake without re-baking, so the surface table arrives as raw
/// rows. Fields the probe never reads (native f-stop, front aperture, gain,
/// starburst) are zeroed in the view.
#[allow(clippy::too_many_arguments)]
pub fn frame_grid_needs_from_rows(
    surfaces: &[[f32; 8]],
    pairs: &[[u32; 4]],
    sensor_z_mm: f32,
    focal_mm: f32,
    pupil_mm: f32,
    start_z_mm: f32,
    pair_count: usize,
    dir: [f32; 3],
    coating: f32,
    stop_scale: f32,
    sensor_shift_mm: f32,
    sensor_w_mm: f32,
) -> Vec<f32> {
    let view = baked_view(
        surfaces,
        pairs,
        sensor_z_mm,
        focal_mm,
        0.0,
        pupil_mm,
        start_z_mm,
    );
    frame_grid_needs(
        &view,
        pair_count,
        dir,
        coating,
        stop_scale,
        sensor_shift_mm,
        sensor_w_mm,
    )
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
    }
}

pub fn pair_grid(base: u32, spread: f32) -> u32 {
    let mult = if spread < 0.5 {
        1.0
    } else if spread < 1.5 {
        1.75
    } else {
        2.5
    };
    ((base as f32 * mult).round() as u32).clamp(8, 512)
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
/// In plain terms: the bake precomputes two things that depend on the iris —
/// the starburst sprite (a Fourier transform of the hole's shape) and the
/// auto-exposure gain — and it costs about two thirds of a second. An
/// *animated* f-stop asks for a slightly different iris on every single
/// frame, so without this every frame would want its own bake, none would
/// ever arrive in time, and no frame would ever be worth keeping. Snapping
/// the dials means a run of frames shares one bake: a half-stop ramp needs
/// about ten of them, which the 24-entry bake cache holds comfortably.
///
/// What is *not* snapped is everything the frame itself computes — the ghost
/// trace's own stop scale, the iris mask it draws each ghost's rim with, the
/// wide-open blend it applies there. Those stay continuous, so the
/// ghosts move and shrink smoothly as the iris closes; what steps is the
/// starburst's shape and the exposure, by about 1.7% a step.
///
/// Applied inside both [`bake_key_with`] and [`bake_with`], so a key and the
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
    let p = &bake_params(p);
    let mut h = 0xcbf2_9ce4_8422_2325_u64; // FNV offset basis
    let mut fold = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    fold(p.lens as u64);
    fold(p.fstop.to_bits() as u64);
    fold(p.blades as u64);
    fold(p.aperture_rotation_deg.to_bits() as u64);
    fold(p.roundness.to_bits() as u64);
    fold(p.aperture_softness.to_bits() as u64);
    // The per-element coatings: a bake input, since the reflectance
    // table is built from them.
    for c in p.coating_elements {
        fold(u64::from(c));
    }
    let ex = &p.extras;
    fold(u64::from(ex.body));
    fold(u64::from(ex.shape));
    for v in [
        ex.sensor_ghosts,
        ex.wear,
        ex.interior_dust,
        ex.fibres,
        ex.dust_strength,
        ex.sensor_w_mm,
    ] {
        fold(u64::from(v.to_bits()));
    }
    if ex.aperture_key != 0 {
        fold(ex.aperture_key);
    }
    if ex.round_stops != 0.0 {
        fold(u64::from(ex.round_stops.to_bits()));
    }
    if let Some(text_hash) = lens_text_hash {
        fold(1);
        fold(text_hash);
    }
    h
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
