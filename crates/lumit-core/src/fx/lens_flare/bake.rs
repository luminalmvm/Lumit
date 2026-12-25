use super::camera::{add_camera_stack, camera_reflectance, is_camera};
use super::coating::{
    apply_element_coatings, cauchy_ior, fresnel_cos, lens_entry, mix_file_coatings, parse_lens,
    stack_reflectance, surface_design, FlareSurface, Prescription, COATING_AS_FILE,
};
use super::cpu::cpu_flare;
use super::grid::{bake_params, effective_roundness, round_to};
use super::iris::{pupil_table, wants_table};
use super::params::{
    manual_light, sensor_diag_mm, LensFlareParams, BLEND_ADD, DEAD_LIGHT, FOUR_BOUNCE_PROBE_CAP,
    MAX_RENDERED_PAIRS, MAX_SOURCES, NO_BOUNCE, PAIR_MIN_INTENSITY, RING_LAMBDA_UM,
    START_Z_BACKOFF_MM,
};
use super::spectral::bake_reflectance;
use super::starburst::{iris_mask, starburst, vignettes};
use super::trace::{light_direction, pupil_mask, trace_splat};

/// Everything the bake produces: pure function of the bake-relevant subset
/// of [`LensFlareParams`] (see [`bake_key`]), consumed by the GPU (uploaded
/// once, cached) and by the CPU reference directly.
#[derive(Debug, Clone)]
pub struct FlareBaked {
    /// The trace surface table, front to back (no appended sensor row — the
    /// sensor plane is `sensor_z_mm`).
    pub surfaces: Vec<FlareSurface>,
    /// Sensor plane z, mm (the prescription's back focal chain).
    pub sensor_z_mm: f32,
    /// The prescription's stated focal length, mm (light direction, focus).
    pub focal_mm: f32,
    /// Native f-number (from the collection filename; estimated from the
    /// front aperture when unknown).
    pub native_fstop: f32,
    pub front_semi_ap: f32,
    /// The pupil spray's radius, mm: the entrance pupil
    /// `focal / (2 · native_fstop)` with half again as margin (ghost paths
    /// accept rays the imaging pupil rejects), clamped to the front
    /// element. Spraying the whole front bezel instead wastes most rays —
    /// the Master Prime's 63 mm bezel passes ~4% of a full-width spray.
    pub pupil_mm: f32,
    pub start_z_mm: f32,
    /// Ranked ghost paths, brightest first; the frame renders the first
    /// `max_ghosts`. Two-bounce and four-bounce paths share one list and one
    /// ranking — see [`NO_BOUNCE`] for the layout.
    pub pairs: Vec<[u32; 4]>,
    /// Each pair's on-axis image extent as a fraction of the sensor
    /// diagonal, parallel to `pairs`: what sets how coarse its rim's
    /// diffraction fringes are.
    pub spreads: Vec<f32>,
    /// Per-surface spectral reflectance (entry A2): the thin-film
    /// stack's R evaluated on a fixed (lambda, cos theta) grid at bake time,
    /// so the per-frame trace reads a table instead of chaining 2x2 complex
    /// matrices per ray. Layout `[surface][direction][lambda][cos]` with
    /// direction 0 = crossing front-to-back (n1 = the medium before, n2 =
    /// after) and 1 = the reverse - a ghost's phase-2 walk crosses surfaces
    /// backwards, and tabulating both directions beats Snell-conjugating
    /// angles at trace time. Lambda runs [`cie::LAMBDA_MIN`] to
    /// [`cie::LAMBDA_MAX`] over [`REFL_LAMBDA_BINS`] samples; cos theta over
    /// [`REFL_COS_BINS`] bin centres. Uncoated surfaces store plain Fresnel
    /// at the same grid, so the trace has one path.
    pub reflectance: Vec<f32>,
    /// The auto-exposure gain (closed loop): multiplies every splat
    /// so all bundled lenses read comparably at default Intensity.
    pub energy_gain: f32,
    /// The starburst sprite at [`STARBURST_FIELDS`] field angles,
    /// slice-major: `STARBURST_FIELDS × STARBURST_RES² × 3` floats, slice
    /// 0 on-axis and slice `STARBURST_FIELDS − 1` at the sensor corner,
    /// each peak-normalised. One azimuth only (the cat's-eye leans along
    /// +x); the combine rotates the sprite to the light's own azimuth.
    pub starburst: Vec<f32>,
    pub pupil: Vec<f32>,
    pub vignette: Vec<f32>,
}

/// The **Fresnel number** of one ghost's own edge diffraction.
///
/// # In plain terms
///
/// A ghost is an out-of-focus picture of the iris, and the edge of an
/// out-of-focus hole is not a clean cut: light bends round the blade and lays
/// down a set of fine bright and dark fringes just inside the rim. How fine
/// they are is set by one number, and this works it out from things the bake
/// already knows — how big the ghost is, and how open the iris is.
///
/// # The derivation
///
/// The Fresnel number of an aperture of radius `a` seen at defocus distance
/// `z` is `F = a²/(λz)`. For a ghost, both of those follow from its size on
/// the sensor. The ghost patch *is* the defocused aperture, so its radius on
/// the sensor is `a`; and the cone that forms it leaves the pupil at the
/// marginal-ray angle, which the working f-number fixes at `1/(2N)` — so the
/// defocus is `z ≈ 2Na`. The `a²` and the `a` in `z` cancel one power:
///
/// ```text
/// F = a² / (λ · 2Na) = a / (2Nλ)
/// ```
///
/// `spread` is the measured image **diameter** as a fraction of the sensor
/// diagonal, so `a = spread · diagonal / 2`.
///
/// **This is why the baked ladder had to go.** Put real numbers in: a 5%-of-
/// frame ghost at f/2.8 is `F ≈ 350`, a frame-filling one `F ≈ 7000`, and the
/// widest washes on the bundled lenses reach `F ≈ 50 000`. The old ladder
/// baked its masks at `F` of 2 to 64 — the ceiling a 256² single-FFT
/// propagator can reach, since its output window is `±(N−1)/(4F)` aperture
/// units and has to cover the aperture. Every visible ghost therefore landed
/// on the bottom three rungs, where the near field is not an edge effect at
/// all but a whole-aperture pattern: measured on the bundled default, the
/// interior of an `F 2` slice ran 4.7× bright at the centre falling to 0.3 at
/// the rim, 2.4× the flat mask's interior on average. Painted across ghosts
/// that fill the frame, that is a broad concentric interference pattern over
/// the whole picture — which is exactly what it looked like.
///
/// At the real Fresnel numbers no FFT can reach the fringes are a rim effect
/// a few percent of the pupil wide, and the correct model for them is the
/// straight-edge asymptotic ([`knife_edge_intensity`]) rather than a
/// propagated aperture image. Same physics, the regime it actually applies
/// in, no table.
#[must_use]
pub fn ghost_fresnel_number(spread: f32, fstop: f32, sensor_w_mm: f32) -> f32 {
    if !(spread.is_finite() && fstop.is_finite()) || spread <= 0.0 || fstop <= 0.0 {
        return 0.0;
    }
    let sensor_diag = sensor_diag_mm(sensor_w_mm);
    // Radius on the sensor in µm, over 2Nλ with λ in µm.
    let a_um = spread * sensor_diag * 0.5 * 1000.0;
    (a_um / (2.0 * fstop * RING_LAMBDA_UM)).clamp(0.0, 1.0e6)
}

/// The Fresnel integrals `C(v)` and `S(v)` (the `π/2` convention:
/// `C(v) = ∫₀ᵛ cos(πt²/2) dt`), by the standard auxiliary-function rational
/// approximation — absolute error under 2e-3, which is far below the blur
/// [`ghost_mask`] averages the profile under.
///
/// Odd in `v`, which is what lets one evaluation serve both sides of the
/// aperture edge: inside it tends to `+½`, outside to `−½`.
#[must_use]
pub fn fresnel_cs(v: f32) -> (f32, f32) {
    let x = v.abs();
    // Abramowitz & Stegun 7.3.32/7.3.33's auxiliary functions.
    let f = (1.0 + 0.926 * x) / (2.0 + 1.792 * x + 3.104 * x * x);
    let g = 1.0 / (2.0 + 4.142 * x + 3.492 * x * x + 6.670 * x * x * x);
    // **The argument is reduced by hand, and it has to be.** `x` reaches the
    // low hundreds deep inside a ghost, so `x²` reaches five figures and the
    // phase `πx²/2` runs to tens of thousands of radians. A CPU `sin` reduces
    // that properly; a GPU one is not required to, and on real hardware does
    // not — the two twins then disagreed by 1.25% of the frame's total energy,
    // spread over every ghost interior, which is exactly the shape of a
    // range-reduction failure. `x²` mod 4 is one f32 multiply and a floor,
    // identical on both sides by IEEE, and leaves both asking for a sine of
    // something under 2π.
    let t = x * x;
    let arg = std::f32::consts::FRAC_PI_2 * (t - 4.0 * (t * 0.25).floor());
    let (s, c) = arg.sin_cos();
    let cc = 0.5 + f * s - g * c;
    let ss = 0.5 - f * c - g * s;
    if v < 0.0 {
        (-cc, -ss)
    } else {
        (cc, ss)
    }
}

/// The intensity a straight diffracting edge casts, relative to the
/// unobstructed beam, at normalised distance `v` inside the geometric edge
/// (negative is outside, in the geometric shadow).
///
/// `I(v) = ½[(C(v) + ½)² + (S(v) + ½)²]` — the textbook knife-edge result. It
/// is 1 deep inside, exactly ¼ on the geometric edge, and rings above 1 just
/// inside it: the first fringe peaks at about 1.37 at `v ≈ 1.22`, then 1.20,
/// then 1.15, dying away as the edge is left behind. Outside it decays
/// smoothly to nothing rather than cutting off, which is the light real
/// diffraction throws past the blade.
///
/// **The interior is flat by construction**, and that is the whole point of
/// the change: whatever else this profile does, it cannot tint or shade the
/// middle of a ghost.
#[must_use]
pub fn knife_edge_intensity(v: f32) -> f32 {
    let (c, s) = fresnel_cs(v);
    0.5 * ((c + 0.5) * (c + 0.5) + (s + 0.5) * (s + 0.5))
}

/// The blur, in `v` units, below which the rim fringes are fully drawn and
/// above which they have averaged away to the plain iris edge.
///
/// Fringes narrower than the thing sampling them do not appear — they
/// **alias**, and an aliased fringe train is a beat pattern spread across the
/// whole ghost, which is the other half of what the baked masks put on
/// screen. The honest answer when they cannot be resolved is their average,
/// and a diffraction profile averages to the geometric edge it surrounds. So
/// the mask crosses from one to the other over this window rather than
/// drawing fringes it cannot carry.
const RING_WASH: (f32, f32) = (0.5, 2.0);

/// The iris mask one ray sees, with the ghost's own edge diffraction on it —
/// the shared twin of `fx_lens_flare_trace.wgsl`'s `ghost_mask`.
///
/// `fresnel` is the path's [`ghost_fresnel_number`]; at 0 this is exactly
/// [`pupil_mask`] and nothing changes. `blur` is how far apart, in pupil
/// units, the things looking at this mask are — the ray grid's step — and it
/// is what decides whether the fringes can be drawn at all.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn ghost_mask(
    u: f32,
    v: f32,
    blades: u32,
    rot_rad: f32,
    roundness: f32,
    softness: f32,
    fresnel: f32,
    blur: f32,
) -> f32 {
    let analytic = pupil_mask(u, v, blades, rot_rad, roundness, softness);
    if !fresnel.is_finite() || fresnel <= 0.0 {
        return analytic;
    }
    let r = (u * u + v * v).sqrt();
    let blades = blades.clamp(3, 16);
    let sector = std::f32::consts::TAU / blades as f32;
    let apothem = (std::f32::consts::PI / blades as f32).cos();
    let angle = v.atan2(u) - rot_rad;
    let mut a = angle % sector;
    if a < 0.0 {
        a += sector;
    }
    // The same radial bound `pupil_mask` uses, and the cosine that turns a
    // radial gap into the PERPENDICULAR distance to the blade — which is the
    // distance a straight-edge profile is a function of. Exact for the
    // polygon (the edge sits at `apothem`, so `bound − r` along the radius is
    // `(apothem − r cos α)/cos α`), and 1 for a fully round iris.
    let cos_a = (a - sector * 0.5).cos();
    let poly_bound = apothem / cos_a;
    let roundness = roundness.clamp(0.0, 1.0);
    let bound = poly_bound + (1.0 - poly_bound) * roundness;
    let cos_fac = cos_a + (1.0 - cos_a) * roundness;
    // v units: the profile's own scale is `1/√(2F)` of the pupil radius.
    let scale = (2.0 * fresnel).sqrt();
    let ringed = knife_edge_intensity((bound - r) * cos_fac * scale);
    // A soft blade edge smears its own fringes exactly as a coarse ray grid
    // does, so the two enter the same way: whichever is wider decides.
    let soft = (softness.clamp(0.0, 1.0) * bound).max(1e-4);
    let blur_v = blur.max(0.0).max(soft) * scale;
    let t = ((blur_v - RING_WASH.0) / (RING_WASH.1 - RING_WASH.0)).clamp(0.0, 1.0);
    let wash = t * t * (3.0 - 2.0 * t);
    ringed + (analytic - ringed) * wash
}

/// The mean flare-buffer brightness the auto-exposure steers every lens
/// toward, measured by actually rendering the CPU reference at thumbnail
/// size inside the bake. Cheaper proxies mispredicted real lenses
/// by orders of magnitude; the closed loop cannot.
const TARGET_PROBE_MEAN: f32 = 0.014;

const PLAIN_COATED_LENSES: [u32; 7] = [2, 3, 11, 12, 13, 17, 18];

fn keeps_own_coating(text: &str) -> bool {
    let name = lens_name(text);
    name.is_some()
        && PLAIN_COATED_LENSES
            .iter()
            .any(|&lens| lens_name(lens_entry(lens).text) == name)
}

fn lens_name(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("name:"))
        .map(str::trim)
}

/// The four-bounce paths worth ray-probing, best bound first.
///
/// In plain terms: a ghost is light that bounced off two surfaces on its way
/// through. Some of it bounces twice more and still lands on the sensor —
/// far fainter, but the sun is ~10⁵ times a normal highlight and a few of
/// those paths focus tightly, so on uncoated glass they are plainly there.
/// The trouble is arithmetic: `N(N−1)/2` two-bounce paths become ~N⁴/4
/// four-bounce ones, and a ray probe each is out of the question.
///
/// So they are pre-ranked by an **upper bound** on the energy the path can
/// carry: the product of the four surfaces' reflectances at normal
/// incidence and 550 nm. It is an upper bound in the coating's own terms —
/// an AR stack is designed to be at its worst on-axis, and the rest of the
/// path only ever removes light — and it is a product of numbers under one,
/// so a partial product bounds the whole. That is what lets the search stop
/// early: once the kept set is full, any `(a, b)` whose pair reflectance
/// cannot beat the worst kept candidate even with the best possible `c` and
/// `d` is skipped whole.
///
/// The bound never decides what renders. It decides only which candidates
/// reach [`bake_with`]'s ray probe, and that probe — the same one, the same
/// [`PAIR_MIN_INTENSITY`] floor — decides the rest.
fn four_bounce_candidates(
    surfs: &[FlareSurface],
    has_interface: &dyn Fn(usize) -> bool,
    camera_gain: f32,
) -> Vec<[u32; 4]> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let n = surfs.len();
    let ifaces: Vec<usize> = (0..n).filter(|&i| has_interface(i)).collect();
    if ifaces.len() < 2 {
        return Vec::new();
    }
    // One normal-incidence reflectance per surface, at the design
    // wavelength: the whole cost of the prefilter, paid once.
    let r0: Vec<f32> = (0..n)
        .map(|i| {
            let s = &surfs[i];
            let n1 = if i == 0 {
                1.0
            } else {
                cauchy_ior(surfs[i - 1].cauchy_a, surfs[i - 1].cauchy_b, 550.0)
            };
            let n2 = cauchy_ior(s.cauchy_a, s.cauchy_b, 550.0);
            let design = surface_design(s);
            if is_camera(s) {
                camera_reflectance(s.coating_layers, n1, n2, 550.0, 1.0) * camera_gain
            } else if design.stack[0].0 <= 0.0 {
                fresnel_cos(1.0, n1, n2)
            } else {
                stack_reflectance(1.0, n1, n2, &design, 550.0)
            }
        })
        .collect();
    let r_max = ifaces.iter().fold(0.0_f32, |m, &i| m.max(r0[i]));
    // A bounded top-K: the heap's root is the WORST kept candidate, so the
    // memory is `FOUR_BOUNCE_PROBE_CAP` entries however many paths the
    // prescription has. The bound travels as its bit pattern because f32 has
    // no total order — non-negative finite floats compare as their bits do —
    // and the tuple breaks ties, so the kept set is one deterministic set
    // rather than whichever equal-bound path was seen first.
    let mut heap: BinaryHeap<(Reverse<u32>, [u32; 4])> = BinaryHeap::new();
    for (ai, &a) in ifaces.iter().enumerate() {
        for &b in &ifaces[ai + 1..] {
            let ab = r0[a] * r0[b];
            if heap.len() >= FOUR_BOUNCE_PROBE_CAP {
                if let Some(&(Reverse(bits), _)) = heap.peek() {
                    if ab * r_max * r_max <= f32::from_bits(bits) {
                        continue;
                    }
                }
            }
            for &c in ifaces.iter().filter(|&&c| c > a) {
                for &d in ifaces.iter().filter(|&&d| d < c) {
                    let bound = ab * r0[c] * r0[d];
                    if bound <= 0.0 || !bound.is_finite() {
                        continue;
                    }
                    heap.push((
                        Reverse(bound.to_bits()),
                        [a as u32, b as u32, c as u32, d as u32],
                    ));
                    if heap.len() > FOUR_BOUNCE_PROBE_CAP {
                        heap.pop();
                    }
                }
            }
        }
    }
    // The heap's drain order is unspecified; the probe's input order is not.
    let mut out: Vec<[u32; 4]> = heap.into_iter().map(|(_, path)| path).collect();
    out.sort_unstable();
    out
}

/// Run the full bake for a params bundle — pure, deterministic, CPU-only:
/// parse the prescription, enumerate and rank the ghost pairs, measure
/// per-pair defocus boosts, bake the starburst, close the exposure loop.
pub fn bake(p: &LensFlareParams) -> FlareBaked {
    bake_with(p, None, None)
}

/// [`bake`] with an optional custom .lens text (the `lens_file`
/// parameter): parsed, it replaces the library pick entirely — its native
/// f-number estimated from the geometry, since only the bundled collection
/// carries one in its filename. Unparsable (or absent) degrades to the
/// picked library lens: a labelled fallback, never a fault, and exactly
/// what an unset parameter renders.
pub fn bake_with(
    p: &LensFlareParams,
    lens_text: Option<&str>,
    picture: Option<&[f32]>,
) -> FlareBaked {
    let mut baked = bake_glass(p, lens_text);
    let iris = bake_iris(p, baked.native_fstop, picture);
    baked.starburst = starburst(&iris.mask, &baked.vignette);
    baked.pupil = iris.pupil;
    baked
}

pub struct FlareIris {
    pub mask: Vec<f32>,
    pub pupil: Vec<f32>,
}

pub fn bake_iris(p: &LensFlareParams, native_fstop: f32, picture: Option<&[f32]>) -> FlareIris {
    let p = &bake_params(p);
    let rot = p.aperture_rotation_deg.to_radians();
    let round = round_to(native_fstop, p.extras.round_stops);
    let roundness = effective_roundness(p.roundness, p.fstop, round);
    let pupil = if picture.is_some() || wants_table(&p.extras) {
        pupil_table(&p.extras, p.blades, rot, roundness, picture)
    } else {
        Vec::new()
    };
    let mask = iris_mask(p, rot, roundness, &pupil);
    FlareIris { mask, pupil }
}

pub fn bake_glass(p: &LensFlareParams, lens_text: Option<&str>) -> FlareBaked {
    // The snapped aperture, matching what `bake_key_with` hashed —
    // the two must read the same dials or a cache slot would hold optics its
    // name does not describe.
    let quantised = bake_params(p);
    let p = &quantised;
    let entry = lens_entry(p.lens);
    let custom = lens_text.and_then(parse_lens);
    let from_file = custom.is_some();
    let entry_native = if from_file { 0.0 } else { entry.native_fstop };
    let lens = custom
        .or_else(|| parse_lens(entry.text))
        .unwrap_or_else(|| Prescription {
            // A degenerate fallback biconvex singlet: the library is regression-
            // tested to parse in full, so this exists only to keep the engine
            // panic-free if a future import breaks a file.
            focal_mm: 50.0,
            surfaces: vec![
                FlareSurface {
                    radius_mm: 50.0,
                    z_mm: 0.0,
                    semi_ap_mm: 15.0,
                    cauchy_a: 1.5,
                    cauchy_b: 0.004,
                    coating_layers: 0.0,
                    is_stop: 0.0,
                    coating_design: COATING_AS_FILE as f32,
                },
                FlareSurface {
                    radius_mm: 0.0,
                    z_mm: 4.0,
                    semi_ap_mm: 12.0,
                    cauchy_a: 1.0,
                    cauchy_b: 0.0,
                    coating_layers: 0.0,
                    is_stop: 1.0,
                    coating_design: COATING_AS_FILE as f32,
                },
                FlareSurface {
                    radius_mm: -50.0,
                    z_mm: 8.0,
                    semi_ap_mm: 15.0,
                    cauchy_a: 1.0,
                    cauchy_b: 0.0,
                    coating_layers: 0.0,
                    is_stop: 0.0,
                    coating_design: COATING_AS_FILE as f32,
                },
            ],
            sensor_z_mm: 55.0,
        });
    let mut lens = lens;
    // The per-element coatings are a bake input: they change what
    // every surface reflects, so they are resolved into the surface table
    // before the reflectance table is built from it, and `bake_key` folds
    // them in so a change here rebakes exactly as a lens change does.
    apply_element_coatings(&mut lens.surfaces, &p.coating_elements);
    if !keeps_own_coating(lens_text.filter(|_| from_file).unwrap_or(entry.text)) {
        mix_file_coatings(&mut lens.surfaces);
    }
    add_camera_stack(&mut lens, p.extras.body);
    let front_semi_ap = lens.surfaces[0].semi_ap_mm;
    let native_fstop = if entry_native > 0.0 {
        entry_native
    } else {
        (lens.focal_mm / (2.0 * front_semi_ap.max(0.1))).max(0.7)
    };
    let pupil_mm = (lens.focal_mm / (2.0 * native_fstop) * 1.5)
        .max(1.0)
        .min(front_semi_ap);
    let mut baked = FlareBaked {
        pupil_mm,
        start_z_mm: lens.surfaces[0].z_mm - START_Z_BACKOFF_MM,
        sensor_z_mm: lens.sensor_z_mm,
        focal_mm: lens.focal_mm,
        native_fstop,
        front_semi_ap,
        reflectance: bake_reflectance(&lens.surfaces, p.extras.sensor_ghosts),
        surfaces: lens.surfaces,
        pairs: Vec::new(),
        spreads: Vec::new(),
        energy_gain: 1.0,
        starburst: Vec::new(),
        pupil: Vec::new(),
        vignette: Vec::new(),
    };

    // Enumerate every a<b pair where both surfaces actually change medium
    // (a reflection needs an interface; the stop is air-air and drops out),
    // add the four-bounce paths the prefilter picked out, probe each
    // on-axis, and rank the two kinds together in ONE list — the ranking
    // cannot tell them apart, and on a lens with few pairs (the bundled
    // Biotar runs out after 45) the four-bounce paths reach the rendered
    // set, which is exactly why old glass shows doubled ghosts.
    let n = baked.surfaces.len();
    let ior_at =
        |i: usize| baked.surfaces[i].cauchy_a + baked.surfaces[i].cauchy_b / (0.587_56 * 0.587_56);
    let has_interface = |i: usize| {
        let before = if i == 0 { 1.0 } else { ior_at(i - 1) };
        (before - ior_at(i)).abs() >= 0.001 || is_camera(&baked.surfaces[i])
    };
    let centre = [0.0, 0.0, baked.start_z_mm];
    let axis = [0.0, 0.0, 1.0];
    // Every candidate first, then the probes in parallel (the bake was a
    // one-core wait on a many-core machine). Each pair's probe is
    // independent and `collect` keeps input order, so the ranking sees the
    // same numbers in the same order as the serial loop did — determinism
    // by construction, not by luck (docs/14).
    let mut candidates: Vec<[u32; 4]> = (0..n)
        .filter(|&a| has_interface(a))
        .flat_map(|a| {
            ((a + 1)..n)
                .filter(|&b| has_interface(b))
                .map(move |b| [a as u32, b as u32, NO_BOUNCE, NO_BOUNCE])
        })
        .collect();
    candidates.extend(four_bounce_candidates(
        &baked.surfaces,
        &|i| has_interface(i),
        p.extras.sensor_ghosts,
    ));
    use rayon::prelude::*;
    let ranked: Vec<([u32; 4], f32)> = candidates
        .par_iter()
        .filter_map(|&path| {
            // On-axis brightness probe at the R/G/B wavelengths, full file
            // coating (the Coating dial is frame-time). Four-bounce paths
            // face exactly this probe and exactly this floor: the
            // enumeration bound decided only which of them got here.
            let mut est = 0.0_f32;
            for nm in [650.0, 550.0, 450.0] {
                if let Some((_, w)) = trace_splat(&baked, path, nm, centre, axis, 1.0, 1.0, 0.0) {
                    est += w;
                }
            }
            est /= 3.0;
            let camera_bounces = path
                .iter()
                .filter(|&&i| baked.surfaces.get(i as usize).is_some_and(is_camera))
                .count();
            est *= p.extras.sensor_ghosts.powi(camera_bounces as i32);
            (est >= PAIR_MIN_INTENSITY).then_some((path, est))
        })
        .collect();
    let mut ranked = ranked;
    // Descending probe brightness; ties by path order (deterministic).
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    baked.pairs = ranked.iter().map(|&(g, _)| g).collect();
    // Image extent per pair: an 8×8 on-axis spray's landing bounding box
    // against the sensor diagonal — the adaptive grid budget's input.
    //
    // Measured AFTER the ranking and only for the pairs a frame can reach. It
    // costs 64 traced rays a pair, and a 60-surface prescription leaves well
    // over a thousand surviving pairs of which a frame renders at most
    // `MAX_RENDERED_PAIRS` — so probing them all spent most of the bake
    // measuring ghosts nothing would ever draw. Beyond the cap the spread is
    // the neutral 1.0, the same value an unmeasurable pair has always had.
    let mut spreads = vec![1.0_f32; baked.pairs.len()];
    let sensor_diag = sensor_diag_mm(p.extras.sensor_w_mm);
    let probe_pairs: Vec<[u32; 4]> = baked
        .pairs
        .iter()
        .take(MAX_RENDERED_PAIRS)
        .copied()
        .collect();
    // Two probe directions per pair: on-axis, and a representative
    // off-axis beam (a light a third of the way into the frame). The earlier
    // probe was on-axis only, and some designs land a COMPACT on-axis ghost
    // that fills the frame the moment the light moves off-centre — those
    // pairs were handed the half grid and rendered their wash as 9 px
    // staircase blocks. The budget takes the larger of the two answers.
    let off_axis = light_direction([0.33, 0.30], 0.5625, baked.focal_mm, p.extras.sensor_w_mm);
    let probed: Vec<f32> = probe_pairs
        .par_iter()
        .map(|&pair| {
            const G: u32 = 8;
            let mut spread = 0.0_f32;
            for dir in [axis, off_axis] {
                let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
                let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
                let mut seen = 0u32;
                for gy in 0..G {
                    for gx in 0..G {
                        let u = ((gx as f32 + 0.5) / G as f32) * 2.0 - 1.0;
                        let v = ((gy as f32 + 0.5) / G as f32) * 2.0 - 1.0;
                        if u * u + v * v > 1.0 {
                            continue;
                        }
                        let o = [u * baked.pupil_mm, v * baked.pupil_mm, baked.start_z_mm];
                        // Zero-weight rays are virtual continuations —
                        // real geometry, no light — and must not widen the
                        // measured image extent.
                        if let Some((pos, wgt)) =
                            trace_splat(&baked, pair, 550.0, o, dir, 1.0, 1.0, 0.0)
                        {
                            if wgt <= 1e-6 {
                                continue;
                            }
                            min_x = min_x.min(pos[0]);
                            max_x = max_x.max(pos[0]);
                            min_y = min_y.min(pos[1]);
                            max_y = max_y.max(pos[1]);
                            seen += 1;
                        }
                    }
                }
                if seen >= 2 {
                    spread = spread
                        .max(((max_x - min_x).hypot(max_y - min_y) / sensor_diag).clamp(0.0, 8.0));
                }
            }
            spread
        })
        .collect();
    for (pi, &spread) in probed.iter().enumerate() {
        if spread > 0.0 {
            spreads[pi] = spread;
        }
    }
    baked.spreads = spreads;

    baked.vignette = vignettes(&baked, p.extras.sensor_w_mm);

    // Closed-loop auto exposure: render the reference thumbnail with
    // gain 1 at FIXED frame-time settings — only bake-key inputs may steer
    // the gain, or animating a frame-time dial would rebake — and normalise
    // the mean to the target. Deterministic, and a few milliseconds.
    baked.energy_gain = 1.0;
    let probe_frame = LensFlareParams {
        // The element coatings are already resolved into the surface table,
        // so the probe's own copy is inert — but it is a bake-key input, and
        // carrying the real one keeps "the probe sees the baked lens" true.
        coating_elements: p.coating_elements,
        // Raster pixels of the 96×54 thumbnail (the 0.33/0.30 framing).
        light: [31.7, 16.2],
        // The probe is always one Manual point, whatever the frame's source
        // mode: the gain must be steered by bake-key inputs alone, and the
        // comp's lights are frame-time.
        lights: [DEAD_LIGHT; MAX_SOURCES],
        light_count: 0,
        intensity: 1.0,
        lens: p.lens,
        // The probe is shot at the lens's NATIVE stop, never the working one:
        // the gain is a property of the glass, not of how far the iris is
        // closed. Reading the working stop made the gain roughly `(f/native)²`
        // and it cancelled the stop-down — a lens rendered the same brightness
        // at f/16 as wide open, which no lens does — and it put the working
        // f-number under the exposure half of the bake, so a ramped aperture
        // stepped the whole flare's brightness at every snapped step. Stopped
        // down, the flare now dims as the light the iris passes dims;
        // Intensity is the dial that puts it back.
        fstop: native_fstop,
        focus_m: 100.0,
        blades: 8,
        aperture_rotation_deg: 0.0,
        roundness: 1.0,
        aperture_softness: 0.05,
        ghost_intensity: 1.0,
        // A point source for the exposure probe whatever the user's Source
        // size: the gain must be steered by bake-key inputs alone, and an
        // area source is a frame-time dial.
        source_size: [0.0, 0.0],
        ghost_softness: 0.05,
        max_ghosts: 32,
        dispersion: 1.0,
        coating: 0.6,
        starburst_intensity: 0.0,
        scale: 1.0,
        source: 0,
        threshold: 1.0,
        threshold_softness: 0.25,
        light_tint: [1.0, 1.0, 1.0],
        use_source_colour: true,
        // The probe detects nothing — it is one Manual point — so the Matte
        // row's Invert is inert here, and off keeps the probe a bake input.
        matte_invert: false,
        anamorphic: 1.0,
        quality: 0,
        detail: 1.0,
        blend: BLEND_ADD,
        mix: 1.0,
        extras: super::params::FlareExtras::OFF,
    };
    let (pw, ph) = (96u32, 54u32);
    let (pairs, spreads): (Vec<[u32; 4]>, Vec<f32>) = baked
        .pairs
        .iter()
        .zip(&baked.spreads)
        .filter(|(path, _)| {
            !path
                .iter()
                .any(|&i| baked.surfaces.get(i as usize).is_some_and(is_camera))
        })
        .map(|(&path, &spread)| (path, spread))
        .unzip();
    let all_pairs = std::mem::replace(&mut baked.pairs, pairs);
    let all_spreads = std::mem::replace(&mut baked.spreads, spreads);
    let thumb = cpu_flare(
        &probe_frame,
        &baked,
        pw,
        ph,
        &manual_light(&probe_frame, pw, ph),
    );
    baked.pairs = all_pairs;
    baked.spreads = all_spreads;
    let mean: f32 = thumb.iter().sum::<f32>() / thumb.len().max(1) as f32;
    // The gain ceiling matters: a lens whose every ghost is an
    // extreme defocused wash has almost no probe energy after the
    // giant-quad fade, and an unbounded loop would amplify the residue into
    // a lit-up artefact field. Capped, such a lens renders honestly dim —
    // a bright star and little else, which is what that glass does.
    baked.energy_gain = if mean > 1e-12 {
        (TARGET_PROBE_MEAN / mean).clamp(1e-2, 64.0)
    } else {
        1.0
    };
    baked
}
