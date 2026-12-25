use crate::fx::lens_library::LENS_LIBRARY;

/// One optical surface, flattened for the trace and mirrored field-for-field
/// by the WGSL struct. The Cauchy pair describes the medium AFTER this
/// surface (1.0/0.0 = air); `coating_layers` is the .lens coating column
/// (0 bare glass, 1 single-layer MgF₂, 2+ multicoat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlareSurface {
    /// Signed sphere radius, mm; 0 = flat.
    pub radius_mm: f32,
    /// Surface vertex z, mm (front vertex at 0, increasing toward sensor).
    pub z_mm: f32,
    /// Clear semi-aperture, mm — rays beyond it die.
    pub semi_ap_mm: f32,
    /// Cauchy A of the medium after this surface (1.0 = air).
    pub cauchy_a: f32,
    /// Cauchy B, µm²; 0 for air.
    pub cauchy_b: f32,
    /// AR coating layer count from the `.lens` file's own column (as f32 for
    /// the POD mirror).
    pub coating_layers: f32,
    /// 1.0 on the aperture-stop surface, else 0.0 (the f-stop scales it).
    pub is_stop: f32,
    /// Which [`coating_design`] this surface is coated with, as f32
    /// for the POD mirror: [`COATING_AS_FILE`] means "whatever the
    /// prescription's own column says", which is what every surface held
    /// before per-element coatings existed.
    ///
    /// It occupies the slot that used to be padding, so the WGSL mirror's
    /// stride is unchanged — and the shader still ignores it, because the
    /// design is already resolved into the baked reflectance table by the
    /// time any ray is traced.
    pub coating_design: f32,
}

#[derive(Clone)]
pub struct Prescription {
    pub focal_mm: f32,
    /// Surfaces front to back with running vertex z.
    pub surfaces: Vec<FlareSurface>,
    /// Sensor plane z (the thickness chain's end), mm.
    pub sensor_z_mm: f32,
}

/// Parse a .lens text (the PhotonsToPhotos format): metadata
/// lines (`name:`, `focal_length:`), then `surfaces:` rows of
/// `radius thickness ior abbe semi_ap coating` with `stop`/`inf` keywords.
/// Malformed rows are skipped; a file with under 3 surfaces is rejected.
pub(crate) fn parse_lens(text: &str) -> Option<Prescription> {
    let lens = crate::fx::lens::rows(text)?;
    let (focal, rows) = (lens.focal_mm, lens.rows);
    let mut z = 0.0_f32;
    let mut surfaces = Vec::with_capacity(rows.len());
    for r in &rows {
        let (a, b) = cauchy_from_abbe(r.ior, r.abbe);
        surfaces.push(FlareSurface {
            radius_mm: r.radius_mm,
            z_mm: z,
            semi_ap_mm: 0.5 * r.semi_ap_mm,
            cauchy_a: a,
            cauchy_b: b,
            coating_layers: r.coating,
            is_stop: if r.stop { 1.0 } else { 0.0 },
            coating_design: COATING_AS_FILE as f32,
        });
        z += r.thickness_mm;
    }
    Some(Prescription {
        focal_mm: focal,
        surfaces,
        sensor_z_mm: z,
    })
}

/// The library entry a params bundle selects (index clamped).
pub fn lens_entry(lens: u32) -> &'static crate::fx::lens_library::LensFile {
    let i = (lens as usize).min(LENS_LIBRARY.len() - 1);
    &LENS_LIBRARY[i]
}

/// The stop-down scale for the working f-stop against the lens's native
/// f-number: 1 wide open, smaller stopped down. Scales the stop surface's
/// semi-aperture and the pupil mask together.
pub fn fstop_scale(native_fstop: f32, fstop: f32) -> f32 {
    if native_fstop <= 0.0 || fstop <= 0.0 {
        return 1.0;
    }
    (native_fstop / fstop).clamp(0.05, 1.0)
}

/// Cauchy dispersion pair from a prescription's (n_d, V) — impl note §1
/// deviation D1. Returns (A, B[µm²]); air (n ≤ 1 or V ≤ 0) is (n_d, 0).
pub(crate) fn cauchy_from_abbe(n_d: f32, v: f32) -> (f32, f32) {
    if n_d <= 1.0001 || v <= 0.1 {
        return (n_d.max(1.0), 0.0);
    }
    let lam_f = 0.486_13_f64; // hydrogen F line, µm
    let lam_c = 0.656_27_f64; // hydrogen C line, µm
    let lam_d = 0.587_56_f64; // helium d line, µm
    let inv = 1.0 / (lam_f * lam_f) - 1.0 / (lam_c * lam_c);
    let b = (n_d as f64 - 1.0) / (v as f64 * inv);
    let a = n_d as f64 - b / (lam_d * lam_d);
    (a as f32, b as f32)
}

pub fn cauchy_ior(a: f32, b: f32, lambda_nm: f32) -> f32 {
    let um = lambda_nm * 1e-3;
    a + b / (um * um)
}

/// Unpolarised Fresnel reflectance at a dielectric interface, by incidence
/// cosine (the formulation the WGSL mirrors).
pub fn fresnel_cos(cos_i: f32, n1: f32, n2: f32) -> f32 {
    let cos_i = cos_i.abs();
    let eta = n1 / n2;
    let sin2_t = eta * eta * (1.0 - cos_i * cos_i);
    if sin2_t >= 1.0 {
        return 1.0;
    }
    let cos_t = (1.0 - sin2_t).sqrt();
    let rs = (n1 * cos_i - n2 * cos_t) / (n1 * cos_i + n2 * cos_t);
    let rp = (n2 * cos_i - n1 * cos_t) / (n2 * cos_i + n1 * cos_t);
    0.5 * (rs * rs + rp * rp)
}

/// Single-layer thin-film reflectance (Airy summation): coating index
/// `coating_n`, physical thickness `d_nm`.
pub fn coating_reflectance(
    cos_i: f32,
    n1: f32,
    n2: f32,
    coating_n: f32,
    d_nm: f32,
    lambda_nm: f32,
) -> f32 {
    let cos_i = cos_i.abs();
    let sin2_c = (n1 / coating_n) * (n1 / coating_n) * (1.0 - cos_i * cos_i);
    if sin2_c >= 1.0 {
        return fresnel_cos(cos_i, n1, n2);
    }
    let cos_c = (1.0 - sin2_c).sqrt();
    let delta = 2.0 * std::f32::consts::PI * coating_n * d_nm * cos_c / lambda_nm;
    let r01 = (n1 * cos_i - coating_n * cos_c) / (n1 * cos_i + coating_n * cos_c);
    let sin2_2 = (coating_n / n2) * (coating_n / n2) * (1.0 - cos_c * cos_c);
    if sin2_2 >= 1.0 {
        return fresnel_cos(cos_i, n1, n2);
    }
    let cos_2 = (1.0 - sin2_2).sqrt();
    let r12 = (coating_n * cos_c - n2 * cos_2) / (coating_n * cos_c + n2 * cos_2);
    let cos_2d = (2.0 * delta).cos();
    let num = r01 * r01 + r12 * r12 + 2.0 * r01 * r12 * cos_2d;
    let den = 1.0 + r01 * r01 * r12 * r12 + 2.0 * r01 * r12 * cos_2d;
    (num / den).clamp(0.0, 1.0)
}

pub const COATING_DESIGN_NM: f32 = 550.0;
/// Magnesium fluoride — the classic single-layer AR, and the outer layer of
/// every stack below.
pub const MGF2_N: f32 = 1.38;
/// Alumina, the mid-index layer of a broadband stack.
pub const AL2O3_N: f32 = 1.63;
/// Zirconia, the high-index layer.
pub const ZRO2_N: f32 = 2.10;
pub const MAX_COATING_LAYERS: usize = 6;

/// The canonical stack for a `.lens` coating column, **outermost first** —
/// each entry `(refractive index, optical thickness in quarter waves at
/// [`COATING_DESIGN_NM`])`.
///
/// A lens prescription publishes a layer *count*, never the recipe: real
/// coating designs are manufacturer secrets, and the literature is unanimous
/// that they can only be measured, not predicted. What a renderer can
/// do is use the textbook design of each order, which is what these are:
///
/// - **1 layer** — MgF₂ quarter wave, the classic single coating. One
///   reflectance minimum at 550 nm, a broad V.
/// - **2 layers** — a V-coat: high-index quarter under a MgF₂ quarter. Deeper
///   minimum, still one of them.
/// - **3 layers** — the classic broadband W: quarter / half / quarter, which
///   is what gives a real multicoated lens two minima and the green-magenta
///   cast between them.
/// - **4+** — the same W with extra quarter-wave pairs beneath, broadening it
///   further and lowering the mean.
///
/// The shape matters more than the exact recipe: it is the *variation of
/// reflectance with wavelength and angle* that makes ghosts change hue as a
/// light crosses the frame, and a single number cannot produce it at all.
pub fn coating_stack(layers: f32) -> [(f32, f32); MAX_COATING_LAYERS] {
    let none = (0.0, 0.0);
    let n = (layers.round().max(0.0) as usize).min(MAX_COATING_LAYERS);
    let mut out = [none; MAX_COATING_LAYERS];
    match n {
        0 => {}
        1 => out[0] = (MGF2_N, 1.0),
        2 => {
            out[0] = (MGF2_N, 1.0);
            out[1] = (ZRO2_N, 1.0);
        }
        _ => {
            out[0] = (MGF2_N, 1.0);
            out[1] = (ZRO2_N, 2.0);
            out[2] = (AL2O3_N, 1.0);
            // Extra pairs alternate high/low beneath the W, each a quarter
            // wave, which is how broadband stacks are actually extended.
            for (i, slot) in out.iter_mut().enumerate().take(n).skip(3) {
                *slot = if i % 2 == 0 {
                    (AL2O3_N, 1.0)
                } else {
                    (ZRO2_N, 1.0)
                };
            }
        }
    }
    out
}

/// The palette entry meaning "leave this surface's coating as the `.lens`
/// prescription describes it" — the default, and what every surface
/// held before per-element coatings existed.
pub const COATING_AS_FILE: u32 = 0;

pub const COATING_DESIGNS: u32 = 7;

/// Most glass elements a lens may have its coatings set on individually. The
/// bundled library runs 4 to 18; a user `.lens` file with more elements than
/// this keeps its own coating column on the rest, which is the same fallback
/// an unset row takes.
pub const MAX_COATING_ELEMENTS: usize = 20;

/// One coating design: the layer stack, outermost first, and the wavelength
/// its quarter waves are cut at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoatingDesign {
    /// `(refractive index, optical thickness in quarter waves)` per layer,
    /// outermost first; a zero index ends the stack.
    pub stack: [(f32, f32); MAX_COATING_LAYERS],
    pub design_nm: f32,
}

/// The coating on one glass element, by palette index.
///
/// # In plain terms
///
/// Look at a real flare and the ghosts are not one colour: there will be a
/// blue one, a purple one, a green one and an amber one in the same train.
/// That is not stylisation — it is the lens. A coated surface reflects
/// whatever its coating fails to suppress, and manufacturers cut different
/// elements for different parts of the spectrum, so **each element's residual
/// reflection has its own colour**. This palette is that choice, per element.
///
/// # Why these particular designs
///
/// An AR coating is a stack of quarter waves cut at some wavelength. The
/// reflectance minimum sits there, so what the surface *does* reflect is the
/// complement — and shifting the design wavelength is the honest way to get a
/// differently coloured ghost, because it is what real coating runs differ in.
/// Every entry here is a textbook design of its order (real recipes are
/// manufacturer secrets and can only be measured), chosen by **measuring** the
/// residual across 420–680 nm at normal incidence and keeping the ones that
/// are both distinctly coloured and, like a real coating, dimmer than bare
/// glass at every wavelength. Their measured band split (red/green/blue share
/// of the reflected energy, bare crown glass being 0.04 flat) is:
///
/// | # | design | peak R | r / g / b |
/// |---|---|---|---|
/// | 1 | uncoated | 0.040 | flat |
/// | 2 | MgF₂ quarter, 520 nm | 0.018 | 0.38 / 0.35 / 0.27 |
/// | 3 | MgF₂ + Al₂O₃ quarters, 520 nm | 0.019 | 0.55 / 0.12 / 0.32 |
/// | 4 | broadband W, 520 nm | 0.004 | 0.37 / 0.38 / 0.25 |
/// | 5 | broadband W, 480 nm | 0.013 | 0.81 / 0.09 / 0.09 |
/// | 6 | broadband W, 560 nm | 0.025 | 0.07 / 0.14 / 0.79 |
///
/// which is, in the words a person would use: straw, magenta, green, amber,
/// blue. The stacks are written out rather than taken from
/// [`coating_stack`]'s layer ladder, because that ladder's 2-, 4- and 6-layer
/// rungs extend the W with extra quarter-wave pairs and **measure brighter
/// than bare glass** (0.06 to 0.31 peak) — they are a plausible-looking
/// extension rather than a real design. Nothing exercises them: every bundled
/// prescription's coating column is 0 or 1.
///
/// `file_layers` is the prescription's own coating column, used by
/// [`COATING_AS_FILE`] alone.
#[must_use]
pub fn coating_design(choice: u32, file_layers: f32) -> CoatingDesign {
    let none = (0.0, 0.0);
    let (stack, design_nm) = match choice {
        // 1 — bare glass. Bright, neutral, uncoated: pre-war glass, and the
        // reason old lenses flare white.
        1 => ([none; MAX_COATING_LAYERS], COATING_DESIGN_NM),
        // 2 — the classic single MgF₂ quarter wave: one broad shallow V, and
        // the straw cast every coated lens of the 1950s shows.
        2 => ([(MGF2_N, 1.0), none, none, none, none, none], 520.0),
        // 3 — two quarters, MgF₂ over alumina: the deep magenta-purple bloom
        // of a mid-century coated surface, seen head-on.
        3 => (
            [(MGF2_N, 1.0), (AL2O3_N, 1.0), none, none, none, none],
            520.0,
        ),
        // 4 — the broadband W (quarter / half / quarter), cut in the green:
        // two minima, the faintest residual of the set, and the green cast a
        // modern multicoated surface throws.
        5 => (
            [
                (MGF2_N, 1.0),
                (ZRO2_N, 2.0),
                (AL2O3_N, 1.0),
                none,
                none,
                none,
            ],
            480.0,
        ),
        6 => (
            [
                (MGF2_N, 1.0),
                (ZRO2_N, 2.0),
                (AL2O3_N, 1.0),
                none,
                none,
                none,
            ],
            560.0,
        ),
        4 => (
            [
                (MGF2_N, 1.0),
                (ZRO2_N, 2.0),
                (AL2O3_N, 1.0),
                none,
                none,
                none,
            ],
            520.0,
        ),
        // 0 and anything unknown — the prescription's own column.
        _ => (coating_stack(file_layers), COATING_DESIGN_NM),
    };
    CoatingDesign { stack, design_nm }
}

/// The parameter id of each element's coating row, element 0 first.
/// Spelled out rather than formatted so the schema, the resolve step and the
/// tests all name the same strings and a typo is a compile error.
pub const COATING_ELEMENT_IDS: [&str; MAX_COATING_ELEMENTS] = [
    "coating_el1",
    "coating_el2",
    "coating_el3",
    "coating_el4",
    "coating_el5",
    "coating_el6",
    "coating_el7",
    "coating_el8",
    "coating_el9",
    "coating_el10",
    "coating_el11",
    "coating_el12",
    "coating_el13",
    "coating_el14",
    "coating_el15",
    "coating_el16",
    "coating_el17",
    "coating_el18",
    "coating_el19",
    "coating_el20",
];

/// How many glass elements each bundled lens has, in [`LENS_LIBRARY`] order —
/// what the panel turns each element row's threshold into.
///
/// Parsed rather than tabulated: the library is generated, and a hand-kept
/// second table would be one import away from lying about it.
#[must_use]
pub fn library_element_counts() -> Vec<u32> {
    LENS_LIBRARY
        .iter()
        .map(|l| {
            parse_lens(l.text)
                .map(|p| element_count(&p.surfaces) as u32)
                .unwrap_or(0)
        })
        .collect()
}

#[must_use]
pub fn lenses_with_at_least(n: u32) -> Vec<u32> {
    library_element_counts()
        .into_iter()
        .enumerate()
        .filter(|&(_, c)| c >= n)
        .map(|(i, _)| i as u32)
        .collect()
}

pub const COATING_DESIGN_OPTIONS: &[&str] = &[
    "As the lens file",
    "Uncoated",
    "Single layer, straw",
    "Two layer, magenta",
    "Broadband, green",
    "Broadband, amber",
    "Broadband, blue",
];

/// Which glass element each surface belongs to, parallel to
/// `surfaces`; `−1` for a surface that bounds no glass (the aperture stop,
/// and the last air gap).
///
/// # In plain terms
///
/// A `.lens` prescription is a list of *surfaces*, but what a person points at
/// is a *piece of glass* — "the front element", "the rear group". A row whose
/// medium is glass opens an element; the row after it closes that element.
/// Elements are numbered front to back, which is how every lens diagram in
/// every patent numbers them.
///
/// A cemented pair shares its middle surface. That surface has cement on it,
/// not air, so it carries no anti-reflective coating in reality — it is
/// assigned to the **earlier** element, whose choice therefore governs the
/// pair's outer front face and the join, while the later element governs the
/// join and its own rear face. The join is the one surface where the two
/// choices meet, and it goes to whichever element reached it first; nothing
/// about a cemented interface is visible enough to deserve a control of its
/// own.
#[must_use]
pub fn surface_elements(surfaces: &[FlareSurface]) -> Vec<i32> {
    let mut out = vec![-1_i32; surfaces.len()];
    let mut element = -1_i32;
    for (i, s) in surfaces.iter().enumerate() {
        let glass_after = s.cauchy_a > 1.0001;
        if glass_after {
            element += 1;
            out[i] = element;
        } else if element >= 0 && i > 0 && surfaces[i - 1].cauchy_a > 1.0001 {
            out[i] = element;
        }
    }
    out
}

#[must_use]
pub fn element_count(surfaces: &[FlareSurface]) -> usize {
    surfaces.iter().filter(|s| s.cauchy_a > 1.0001).count()
}

/// Stamp each surface with the palette entry its element was set to.
/// Surfaces belonging to no element, and elements past
/// [`MAX_COATING_ELEMENTS`] or left at [`COATING_AS_FILE`], keep the
/// prescription's own coating column.
pub fn apply_element_coatings(surfaces: &mut [FlareSurface], choices: &[u32]) {
    let elements = surface_elements(surfaces);
    for (s, &element) in surfaces.iter_mut().zip(&elements) {
        let choice = usize::try_from(element)
            .ok()
            .and_then(|e| choices.get(e).copied())
            .unwrap_or(COATING_AS_FILE);
        s.coating_design = choice.min(COATING_DESIGNS - 1) as f32;
    }
}

pub const MIXED_COATINGS: [u32; 4] = [3, 4, 6, 5];

pub fn mix_file_coatings(surfaces: &mut [FlareSurface]) {
    let elements = surface_elements(surfaces);
    let mut column = vec![0.0_f32; surfaces.len()];
    for (s, &element) in surfaces.iter().zip(&elements) {
        let Ok(element) = usize::try_from(element) else {
            continue;
        };
        if let Some(c) = column.get_mut(element) {
            *c = c.max(s.coating_layers);
        }
    }
    let mut glass_before = false;
    for (s, &element) in surfaces.iter_mut().zip(&elements) {
        let glass_after = s.cauchy_a > 1.0001;
        let join = glass_before && glass_after;
        glass_before = glass_after;
        let Ok(element) = usize::try_from(element) else {
            continue;
        };
        let single = column
            .get(element)
            .is_some_and(|&c| (0.5..1.5).contains(&c));
        if single && !join && s.coating_design < 0.5 {
            s.coating_design = MIXED_COATINGS[element % MIXED_COATINGS.len()] as f32;
        }
    }
}

/// Complex multiply, as `(re, im)` — the whole of the complex arithmetic the
/// transfer matrix needs, spelled out rather than pulled in as a dependency.
#[inline]
fn cmul(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// Reflectance of a multi-layer thin-film stack by the **characteristic
/// transfer matrix** — the standard treatment, and the one thing that gets
/// ghost colour right.
///
/// Per layer the phase thickness is `δ = 2π n d cos θ / λ` and the optical
/// admittance `η = n cos θ` (s polarisation) or `n / cos θ` (p); the layer's
/// characteristic matrix is `[[cos δ, i sin δ / η], [i η sin δ, cos δ]]`.
/// Chaining them and closing on the substrate's admittance gives `Y = C / B`,
/// whence `r = (η₀ − Y) / (η₀ + Y)`. Both polarisations are computed and
/// averaged, which is what unpolarised light asks for.
///
/// **Why the angle matters as much as the wavelength.** `δ` carries a `cos θ`,
/// so the whole reflectance band shifts *blue* as the angle of incidence
/// rises. Flare rays strike interfaces at large and varied angles, so this is
/// the dominant term — and it is exactly the observed effect that a ghost
/// changes hue as its source moves off axis. No scalar coating strength can
/// express it.
pub fn stack_reflectance(
    cos_i: f32,
    n1: f32,
    n2: f32,
    design: &CoatingDesign,
    lambda_nm: f32,
) -> f32 {
    let stack = &design.stack;
    let cos_i = cos_i.abs().clamp(1e-6, 1.0);
    // The stack is written outermost first, so it has to face the thinner
    // medium, which is the air. Light leaving the glass meets it from the
    // inside, and taken as written the coating sat the wrong way round: it
    // reflected 12 to 18% where it should reflect under 1%, in the
    // complement of its colour. Clear films reflect the same from either
    // side, so that crossing is worked out from the air side instead.
    if n1 > n2 {
        let s = n1 / n2.max(1e-6) * (1.0 - cos_i * cos_i).max(0.0).sqrt();
        if s >= 1.0 {
            return 1.0;
        }
        return stack_reflectance((1.0 - s * s).sqrt(), n2, n1, design, lambda_nm);
    }
    let sin_i = n1 * (1.0 - cos_i * cos_i).max(0.0).sqrt();
    let cos_in_medium = |n: f32| -> Option<f32> {
        let s = sin_i / n.max(1e-6);
        let c2 = 1.0 - s * s;
        (c2 > 0.0).then(|| c2.sqrt())
    };
    let Some(cos_sub) = cos_in_medium(n2) else {
        // Total internal reflection somewhere in the stack: the film model
        // has nothing to say, so fall back to the bare interface.
        return fresnel_cos(cos_i, n1, n2);
    };

    let mut total = 0.0;
    for pol in 0..2 {
        let admittance = |n: f32, c: f32| if pol == 0 { n * c } else { n / c };
        let eta0 = admittance(n1, cos_i);
        let eta_sub = admittance(n2, cos_sub);
        let mut m = [(1.0f32, 0.0f32), (0.0, 0.0), (0.0, 0.0), (1.0, 0.0)];
        let mut valid = true;
        for &(n, quarters) in stack.iter() {
            if n <= 0.0 || quarters <= 0.0 {
                continue;
            }
            let Some(cos_l) = cos_in_medium(n) else {
                valid = false;
                break;
            };
            let d_nm = quarters * design.design_nm.max(1.0) / (4.0 * n);
            let delta = 2.0 * std::f32::consts::PI * n * d_nm * cos_l / lambda_nm.max(1e-6);
            let eta = admittance(n, cos_l);
            let (cd, sd) = (delta.cos(), delta.sin());
            let l = [(cd, 0.0), (0.0, sd / eta), (0.0, eta * sd), (cd, 0.0)];
            let a = [
                (
                    cmul(m[0], l[0]).0 + cmul(m[1], l[2]).0,
                    cmul(m[0], l[0]).1 + cmul(m[1], l[2]).1,
                ),
                (
                    cmul(m[0], l[1]).0 + cmul(m[1], l[3]).0,
                    cmul(m[0], l[1]).1 + cmul(m[1], l[3]).1,
                ),
                (
                    cmul(m[2], l[0]).0 + cmul(m[3], l[2]).0,
                    cmul(m[2], l[0]).1 + cmul(m[3], l[2]).1,
                ),
                (
                    cmul(m[2], l[1]).0 + cmul(m[3], l[3]).0,
                    cmul(m[2], l[1]).1 + cmul(m[3], l[3]).1,
                ),
            ];
            m = a;
        }
        if !valid {
            return fresnel_cos(cos_i, n1, n2);
        }
        let b = (m[0].0 + m[1].0 * eta_sub, m[0].1 + m[1].1 * eta_sub);
        let c = (m[2].0 + m[3].0 * eta_sub, m[2].1 + m[3].1 * eta_sub);
        let num = (eta0 * b.0 - c.0, eta0 * b.1 - c.1);
        let den = (eta0 * b.0 + c.0, eta0 * b.1 + c.1);
        let dm = den.0 * den.0 + den.1 * den.1;
        if dm <= 1e-20 {
            return fresnel_cos(cos_i, n1, n2);
        }
        total += (num.0 * num.0 + num.1 * num.1) / dm;
    }
    (total * 0.5).clamp(0.0, 1.0)
}

/// Reflectance of one lens surface: uncoated Fresnel blended toward that
/// surface's AR coating by the Coating dial. The design comes from the
/// surface's own [`FlareSurface::coating_design`] — the element's
/// palette choice, or the prescription's own column where the row is left as
/// the file — resolved by [`coating_design`] and evaluated by
/// [`stack_reflectance`] (superseding the single-layer-times-a-quarter
/// approximation).
pub fn surface_reflectance(
    cos_i: f32,
    n1: f32,
    n2: f32,
    design_choice: f32,
    file_layers: f32,
    lambda_nm: f32,
    coating_mix: f32,
) -> f32 {
    if file_layers < -0.5 {
        return super::camera::camera_reflectance(file_layers, n1, n2, lambda_nm, cos_i);
    }
    let plain = fresnel_cos(cos_i, n1, n2);
    if coating_mix <= 0.0 {
        return plain;
    }
    let design = coating_design(design_choice.round().max(0.0) as u32, file_layers);
    if design.stack[0].0 <= 0.0 {
        return plain;
    }
    let coated = stack_reflectance(cos_i, n1, n2, &design, lambda_nm);
    (plain + (coated - plain) * coating_mix.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

/// One surface's resolved coating design — the palette entry its
/// element was set to, falling back to the prescription's own column.
#[must_use]
pub fn surface_design(s: &FlareSurface) -> CoatingDesign {
    coating_design(s.coating_design.round().max(0.0) as u32, s.coating_layers)
}
