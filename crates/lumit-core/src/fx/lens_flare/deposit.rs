use super::trace::{housing, HOUSING_FADE, HOUSING_SPREAD};

/// Floor on a ray's landed footprint as a fraction of its launch cell —
/// which is really a **cap on caustic density**. At a fold the density
/// `cell ÷ landed` genuinely diverges, but the *integral* over a pixel is
/// finite: a discrete ray concentrates that divergence into a few pixels, so
/// an uncapped splat drew a hard chromatic line. Capping at 1/3e-3 ≈ 333×
/// keeps the bright rims and arcs and removes the spikes.
pub const MIN_AREA_FRAC: f32 = 3e-3;

/// Shortest half-axis a splat's footprint may have, px: the anti-alias floor.
/// A ray whose local footprint collapses below a pixel still deposits over
/// roughly one, so a caustic line is a line and not a row of dropped
/// sub-pixel points — the job [`MIN_QUAD_PX`]'s inflation used to do, without
/// the sliver cases that came with connecting rays.
pub const MIN_SPLAT_AXIS_PX: f32 = 0.75;

/// One traced corner: landing px, geometric weight (housing feather × iris
/// mask) and band-integrated rgb; the splat path's working type.
pub(crate) type Corner = ([f32; 2], f32, [f32; 3]);

/// Widest kernel span, px, a splat deposits at full resolution.
/// Past this it moves to a coarser accumulator level — halved once per
/// doubling — so one splat never costs more than about this many pixels
/// squared, however large the ghost. The smoothing that costs is a small
/// part of the splat's own size: invisible on the smooth defocused ghosts
/// that have splats this big, and precisely the deal the owner asked for
/// ("use the grid to speed things up then smooth it"). Spelled in
/// `fx_lens_flare_deposit.wgsl` too, pinned by test.
///
/// It was 48, then 16. Each step down about halves the pixels a wide splat
/// touches, and the finest level still draws every edge.
pub const DEPOSIT_SPAN_PX: f32 = 8.0;

/// Past [`DEPOSIT_SPAN_PX`] a splat only moves down a level while it stays
/// at least this many pixels across at its thinnest there. The long thin
/// splats along a caustic rim are what keep a rim sharp, and coarsened by
/// length alone they came back as a row of beads.
pub const DEPOSIT_THIN_PX: f32 = 4.0;

/// Past this span a splat moves down a level however thin it is, as every
/// splat did before [`DEPOSIT_THIN_PX`]. Without it a long sliver along a
/// fold stays at full size and walks a box thousands of pixels square.
pub const DEPOSIT_SPAN_MAX_PX: f32 = 24.0;

pub const DEPOSIT_FADE_PX: f32 = 4.0;

/// Most accumulator levels a deposit pyramid holds — level 11 is a
/// 2048-fold reduction, past any raster the engine renders. Pinned against
/// the shader's array size by test.
pub const MAX_DEPOSIT_LEVELS: usize = 12;

/// The deposit pyramid's level dimensions for a `w × h` flare buffer: level 0
/// is the buffer itself, each next level halves both axes (rounding up),
/// stopping once a level fits 32 px or the table is full.
/// The GPU mirrors this (`deposit_levels_of`, pinned by test) so the two
/// twins can never disagree about where a level's pixels sit.
pub fn deposit_levels(w: u32, h: u32) -> Vec<(u32, u32)> {
    let (mut lw, mut lh) = (w.max(1), h.max(1));
    let mut out = vec![(lw, lh)];
    while out.len() < MAX_DEPOSIT_LEVELS && lw.max(lh) > 32 {
        lw = lw.div_ceil(2);
        lh = lh.div_ceil(2);
        out.push((lw, lh));
    }
    out
}

/// Which pyramid level a splat with kernel reach `ext` (px each way, level
/// 0) and half-axes `a1`, `a2` deposits at: the shallowest whose span is
/// within [`DEPOSIT_SPAN_PX`], unless the splat would be thinner than
/// [`DEPOSIT_THIN_PX`] there (see [`DEPOSIT_SPAN_MAX_PX`]). By repeated
/// exact halving, not a logarithm, and in squares rather than roots: the
/// shader does the identical loop, so the two twins pick the same level for
/// every splat.
pub fn deposit_level(
    ext_x: f32,
    ext_y: f32,
    a1: [f32; 2],
    a2: [f32; 2],
    det: f32,
    fade: f32,
    level_count: u32,
) -> u32 {
    let mut span = 2.0 * ext_x.max(ext_y);
    // The kernel's width across its longer axis is 6·|det|/|longer axis|.
    // Squared on both sides, and the floor doubles with each level.
    let thin2 = 36.0 * det * det;
    let long2 = (a1[0] * a1[0] + a1[1] * a1[1]).max(a2[0] * a2[0] + a2[1] * a2[1]);
    let mut floor2 = DEPOSIT_THIN_PX * DEPOSIT_THIN_PX * 4.0 * long2;
    let mut level = 0u32;
    let mut texels = fade;
    while level + 1 < level_count
        && (span > DEPOSIT_SPAN_MAX_PX
            || (span > DEPOSIT_SPAN_PX && thin2 >= floor2 && texels >= DEPOSIT_FADE_PX))
    {
        span *= 0.5;
        texels *= 0.5;
        floor2 *= 4.0;
        level += 1;
    }
    level
}

/// The CPU reference's deposit pyramid: one f32 RGB buffer per
/// level of [`deposit_levels`]. The GPU's is one flat fixed-point buffer
/// with per-level offsets; same shape, same arithmetic per level.
pub(crate) struct DepositLevels {
    pub(crate) dims: Vec<(u32, u32)>,
    pub(crate) bufs: Vec<Vec<f32>>,
}

impl DepositLevels {
    pub(crate) fn new(w: u32, h: u32) -> Self {
        let dims = deposit_levels(w, h);
        let bufs = dims
            .iter()
            .map(|&(lw, lh)| vec![0.0_f32; (lw * lh * 3) as usize])
            .collect();
        Self { dims, bufs }
    }

    /// Sum the levels into a `w × h × 3` buffer: level 0 lands exactly (its
    /// texels are the output pixels), each coarser level is bilinearly
    /// upsampled — the WGSL `resolve` op for op.
    pub(crate) fn resolve(&self, out: &mut [f32]) {
        let (w, h) = self.dims[0];
        for (level, &(lw, lh)) in self.dims.iter().enumerate() {
            let buf = &self.bufs[level];
            let s = (1u32 << level) as f32;
            for y in 0..h as usize {
                let pos_y = ((y as f32 + 0.5) / s - 0.5).max(0.0);
                let y0 = (pos_y as usize).min(lh as usize - 1);
                let y1 = (y0 + 1).min(lh as usize - 1);
                let fy = (pos_y - y0 as f32).clamp(0.0, 1.0);
                for x in 0..w as usize {
                    let pos_x = ((x as f32 + 0.5) / s - 0.5).max(0.0);
                    let x0 = (pos_x as usize).min(lw as usize - 1);
                    let x1 = (x0 + 1).min(lw as usize - 1);
                    let fx = (pos_x - x0 as f32).clamp(0.0, 1.0);
                    let tap = |lx: usize, ly: usize, c: usize| buf[(ly * lw as usize + lx) * 3 + c];
                    let idx = (y * w as usize + x) * 3;
                    for c in 0..3 {
                        let top = tap(x0, y0, c) + (tap(x1, y0, c) - tap(x0, y0, c)) * fx;
                        let bot = tap(x0, y1, c) + (tap(x1, y1, c) - tap(x0, y1, c)) * fx;
                        out[idx + c] += top + (bot - top) * fy;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rim {
    pub(crate) room: f32,
    pub(crate) grid: [f32; 2],
    pub(crate) light: [f32; 2],
}

impl Rim {
    fn spread(&self) -> f32 {
        let [a, b] = self.grid;
        let [c, d] = self.light;
        a * a + b * b + c * c + d * d
    }

    fn passes(&self) -> f32 {
        housing(self.room, softened(self.spread()))
    }
}

fn softened(spread: f32) -> f32 {
    (1.0 + spread / (HOUSING_SPREAD * HOUSING_SPREAD)).sqrt()
}

pub(crate) fn rim_steps(
    corners: &[Option<Corner>],
    room: &[[f32; 2]],
    which: usize,
    side: usize,
    rays: [usize; 2],
    i: usize,
    j: usize,
) -> [f32; 2] {
    let here = corners[j * side + i].map_or([0.0; 2], |c| c.0);
    let step = |lo: Option<usize>, hi: Option<usize>| {
        let far = |k: Option<usize>| {
            k.and_then(|k| corners[k].map(|(p, _, _)| (k, (p[0] - here[0]).hypot(p[1] - here[1]))))
        };
        match (far(lo), far(hi)) {
            (Some(l), Some(h)) if l.1 > h.1 => room[j * side + i][which] - room[l.0][which],
            (_, Some(h)) => room[h.0][which] - room[j * side + i][which],
            (Some(l), None) => room[j * side + i][which] - room[l.0][which],
            (None, None) => 0.0,
        }
    };
    let at = j * side + i;
    [
        step(
            (!i.is_multiple_of(rays[0])).then(|| at - 1),
            (!(i + 1).is_multiple_of(rays[0])).then_some(at + 1),
        ),
        step(
            (!j.is_multiple_of(rays[1])).then(|| at - side),
            (!(j + 1).is_multiple_of(rays[1])).then_some(at + side),
        ),
    ]
    .map(|d| d / 2.0)
}

/// A ray's local footprint axes: the image of one
/// pupil-grid step under the ghost map, read off the neighbouring rays'
/// landings — one-sided at the grid edge or beside a dead ray, and the
/// anti-alias floor when no neighbour survives at all. Half-steps, so the
/// parallelogram `centre ± a1 ± a2` tiles the grid exactly once.
///
/// **The LONGER of the two one-sided differences, not their average**. On a
/// smooth map the two sides agree and this is the central difference it
/// always was. Under an area source they do not: the source offsets hop by
/// design, and wherever the two neighbours happened to land on the same side
/// their average cancelled toward zero — a collapsed splat
/// sitting between two wide gaps, quasi-periodically across the whole
/// ghost, which is exactly the woven mesh the owner photographed. Taking
/// the longer side makes under-coverage impossible; the cost is overlap,
/// and overlap is only blur.
pub(crate) fn ray_axes(
    corners: &[Option<Corner>],
    side: usize,
    rays: [usize; 2],
    i: usize,
    j: usize,
) -> ([f32; 2], [f32; 2]) {
    let at = |x: usize, y: usize| corners[y * side + x].map(|(p, _, _)| p);
    let axis = |lo: Option<[f32; 2]>, here: [f32; 2], hi: Option<[f32; 2]>| -> Option<[f32; 2]> {
        match (lo, hi) {
            (Some(a), Some(b)) => {
                let lov = [here[0] - a[0], here[1] - a[1]];
                let hiv = [b[0] - here[0], b[1] - here[1]];
                let l2 = lov[0] * lov[0] + lov[1] * lov[1];
                let h2 = hiv[0] * hiv[0] + hiv[1] * hiv[1];
                Some(if l2 > h2 { lov } else { hiv })
            }
            (None, Some(b)) => Some([b[0] - here[0], b[1] - here[1]]),
            (Some(a), None) => Some([here[0] - a[0], here[1] - a[1]]),
            (None, None) => None,
        }
    };
    let here = at(i, j).unwrap_or([0.0, 0.0]);
    let ax = axis(
        (!i.is_multiple_of(rays[0])).then(|| at(i - 1, j)).flatten(),
        here,
        (!(i + 1).is_multiple_of(rays[0]))
            .then(|| at(i + 1, j))
            .flatten(),
    );
    let ay = axis(
        (!j.is_multiple_of(rays[1])).then(|| at(i, j - 1)).flatten(),
        here,
        (!(j + 1).is_multiple_of(rays[1]))
            .then(|| at(i, j + 1))
            .flatten(),
    );
    // Half-axes: the splat spans centre ± a, so a full grid step is 2a.
    let half = |v: [f32; 2]| [v[0] / 2.0, v[1] / 2.0];
    match (ax, ay) {
        (Some(x), Some(y)) => (half(x), half(y)),
        (Some(x), None) => {
            let len = (x[0] * x[0] + x[1] * x[1]).sqrt().max(1e-6);
            let n = [
                -x[1] / len * MIN_SPLAT_AXIS_PX,
                x[0] / len * MIN_SPLAT_AXIS_PX,
            ];
            (half(x), n)
        }
        (None, Some(y)) => {
            let len = (y[0] * y[0] + y[1] * y[1]).sqrt().max(1e-6);
            let n = [
                -y[1] / len * MIN_SPLAT_AXIS_PX,
                y[0] / len * MIN_SPLAT_AXIS_PX,
            ];
            (n, half(y))
        }
        (None, None) => ([MIN_SPLAT_AXIS_PX, 0.0], [0.0, MIN_SPLAT_AXIS_PX]),
    }
}

pub(crate) fn band_drift(bands: &[Vec<Option<Corner>>], band: usize, at: usize) -> [f32; 2] {
    let landed = |b: usize| bands.get(b)?.get(at)?.map(|(pos, _, _)| pos);
    let Some(here) = landed(band) else {
        return [0.0; 2];
    };
    let lo = band.checked_sub(1).and_then(landed);
    let hi = landed(band + 1);
    let sides = (u8::from(lo.is_some()) + u8::from(hi.is_some())).max(1);
    let (lo, hi) = (lo.unwrap_or(here), hi.unwrap_or(here));
    [0, 1].map(|c| ((hi[c] - here[c]) + (here[c] - lo[c])) / f32::from(sides))
}

/// The quadratic B-spline, in units of one grid step.
///
/// `3/4 − t²` inside a half step, `(3/2 − |t|)²/2` out to one and a half, zero
/// beyond. It sums to one over any lattice of unit spacing — a partition of
/// unity, like the tent — but unlike the tent it is **C¹**: no kink where one
/// cell meets the next.
///
/// That difference is the whole reason it is here. A tent reconstructs a
/// surface with a crease along every cell boundary, and the eye finds creases
/// even when they are tiny — it is the same Mach-band sensitivity that makes a
/// polygon silhouette visible in smooth shading. Measured on a real frame, the
/// residual against a local mean falls from 2.42% to 1.91%, and the character
/// of what is left changes from a lattice to ordinary image detail.
///
/// It is the standard answer in the simulation literature for exactly this
/// symptom, where it goes by "grid imprinting" or "cell-crossing noise".
#[inline]
fn bspline_q(t: f32) -> f32 {
    let a = t.abs();
    if a <= 0.5 {
        0.75 - a * a
    } else {
        let e = 1.5 - a;
        0.5 * e * e
    }
}

/// Deposit one ray's flux over its footprint: a separable tent centred on the
/// ray, reaching **one full grid step** in each direction, so the tents of
/// neighbouring rays overlap and sum to one. Flux is conserved exactly —
/// except at a caustic, where the density cap (see [`MIN_AREA_FRAC`])
/// deliberately sheds the divergence. The WGSL splat quad and fragment mirror
/// this arithmetic op for op.
///
/// # Why the kernel reaches past its own cell
///
/// `a1` and `a2` are **half**-axes: a full step between neighbouring rays is
/// `2·a1`. The tent used to have a support of `±a1`, half a step — so
/// two neighbouring tents met exactly at the point where both had fallen to
/// zero. That is not a partition of unity; it is a lattice of separate
/// pyramids with a seam of zero along every cell boundary. Summed over the
/// grid it reconstructs a **woven grid of dark lines at the ray spacing**,
/// with brighter ridges along the two pupil axes through each ghost's centre,
/// and stepped rims where the seams cross a silhouette. Energy was still
/// conserved, which is why every flux test passed and the artefact was
/// visible on screen anyway.
///
/// A linear B-spline partitions unity when its support is **twice** the sample
/// spacing — tents at spacing `h` reaching `±h`. Here the spacing is `2·a1`,
/// so the reach is `±2·a1`, which is what the kernel below evaluates. The
/// integral grows by 4 with it, so the peak is divided by 4 and the deposited
/// flux is unchanged; `area` and the density cap keep their meaning in
/// half-axis units, untouched.
///
/// The kernel widened again, to the quadratic B-spline's one and a half
/// steps, because a tent is only C⁰ and the crease at each cell boundary is
/// itself visible. Nine cells a splat against the original one, and that is
/// the price of a reconstruction that does not print its own sampling grid on
/// the picture.
///
/// A span cap limits what one splat may COST: a splat whose kernel span
/// exceeds [`DEPOSIT_SPAN_PX`] deposits into a coarser level of the pyramid
/// instead — same kernel, same peak (a density per level-0 pixel is a density
/// at any level), evaluated at texels a power of two apart and read back
/// through the resolve's bilinear upsample. The floors, the guard and the
/// density cap all run at level 0 BEFORE the level is chosen, exactly as
/// the GPU runs them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn splat_ray(
    levels: &mut DepositLevels,
    centre: [f32; 2],
    a1_in: [f32; 2],
    a2_in: [f32; 2],
    drift: [f32; 2],
    smear: [[f32; 2]; 2],
    flux_rgb: [f32; 3],
    cap_area_px: f32,
    rims: Option<[Rim; 2]>,
) {
    let floor_axis = |a: [f32; 2], fallback: [f32; 2]| -> [f32; 2] {
        let len = (a[0] * a[0] + a[1] * a[1]).sqrt();
        if len < 1e-6 {
            return fallback;
        }
        if len < MIN_SPLAT_AXIS_PX {
            let f = MIN_SPLAT_AXIS_PX / len;
            [a[0] * f, a[1] * f]
        } else {
            a
        }
    };
    let mut a1 = floor_axis(a1_in, [MIN_SPLAT_AXIS_PX, 0.0]);
    let mut a2 = floor_axis(a2_in, [0.0, MIN_SPLAT_AXIS_PX]);
    // Near-parallel axes are a fold seen edge-on: the footprint collapses
    // even though both axes are long. Push a2's across-component up to the
    // floor so the deposit is at least a pixel-wide line, not a zero-area
    // parallelogram whose flux vanishes.
    let mut det = a1[0] * a2[1] - a1[1] * a2[0];
    let a1_len = (a1[0] * a1[0] + a1[1] * a1[1]).sqrt().max(1e-6);
    if det.abs() < MIN_SPLAT_AXIS_PX * a1_len {
        let n = [-a1[1] / a1_len, a1[0] / a1_len];
        let sign = if det >= 0.0 { 1.0 } else { -1.0 };
        a2 = [
            a2[0] + n[0] * MIN_SPLAT_AXIS_PX * sign,
            a2[1] + n[1] * MIN_SPLAT_AXIS_PX * sign,
        ];
        det = a1[0] * a2[1] - a1[1] * a2[0];
    }
    let grid = [a1, a2];
    let mut widen = |reach: [f32; 2]| -> f32 {
        let along = [
            (reach[0] * a2[1] - reach[1] * a2[0]) / det,
            (reach[1] * a1[0] - reach[0] * a1[1]) / det,
        ];
        let grown = (1.0 + along[0] * along[0] + along[1] * along[1]).sqrt();
        let (k1, k2) = (along[0] / (grown + 1.0), along[1] / (grown + 1.0));
        a1 = [a1[0] + reach[0] * k1, a1[1] + reach[1] * k1];
        a2 = [a2[0] + reach[0] * k2, a2[1] + reach[1] * k2];
        det *= grown;
        grown
    };
    let grown = widen([drift[0] * 0.5, drift[1] * 0.5]);
    for reach in smear {
        widen(reach);
    }
    let mut slope = [0.0_f32; 2];
    let mut wide = 1.0_f32;
    let mut room = f32::MAX;
    let mut fade = f32::MAX;
    let mut rest = 1.0_f32;
    if let Some([a, b]) = rims {
        let (pa, pb) = (a.passes(), b.passes());
        let rim = if pa <= pb { a } else { b };
        rest = pa.max(pb);
        let ways = [
            (rim.grid[0], grid[0]),
            (rim.grid[1], grid[1]),
            (rim.light[0], smear[0]),
            (rim.light[1], smear[1]),
        ];
        let c = [0, 1].map(|k| ways.iter().map(|(m, v)| m * v[k]).sum::<f32>());
        slope = [
            (c[0] * a2[1] - c[1] * a2[0]) / det,
            (c[1] * a1[0] - c[0] * a1[1]) / det,
        ];
        let left = (rim.spread() - slope[0] * slope[0] - slope[1] * slope[1]).max(0.0);
        wide = softened(left);
        room = rim.room;
        if room + 3.0 * (slope[0].abs() + slope[1].abs()) + 0.5 * HOUSING_FADE * (wide - 1.0) <= 0.0
        {
            return;
        }
        if room - 3.0 * (slope[0].abs() + slope[1].abs()) < 0.5 * HOUSING_FADE * (wide + 1.0) {
            let across = [
                slope[0] * a2[1] - slope[1] * a1[1],
                slope[1] * a1[0] - slope[0] * a2[0],
            ];
            fade = HOUSING_FADE * wide * det.abs() / across[0].hypot(across[1]).max(1e-9);
        }
    }
    // The density cap: the divisor never drops below the launch cell's
    // capped fraction. A soft light's spread counts towards the area.
    let divisor = det.abs().max(1e-6).max(MIN_AREA_FRAC * cap_area_px * grown);
    // Divided by four beside the reach doubling above: the tent over ±2 in
    // each axis integrates to 4x the parallelogram's area, so the flux the
    // ray deposits is exactly what it was.
    let peak = [
        flux_rgb[0] / (4.0 * divisor),
        flux_rgb[1] / (4.0 * divisor),
        flux_rgb[2] / (4.0 * divisor),
    ];
    // Bounding box of the kernel's REACH, which is three half-axes each way.
    let ext_x = 3.0 * (a1[0].abs() + a2[0].abs());
    let ext_y = 3.0 * (a1[1].abs() + a2[1].abs());
    // The pyramid level this splat can afford, and everything
    // scaled into its pixels. The kernel below is unchanged by the scale:
    // (u, v) solve the same system whether both sides carry the 1/s, and
    // `peak` is a density per level-0 pixel, which the resolve's upsample
    // reads back out at level 0.
    let level = deposit_level(ext_x, ext_y, a1, a2, det, fade, levels.dims.len() as u32);
    let s = (1u32 << level) as f32;
    let (lw, lh) = levels.dims[level as usize];
    let out = &mut levels.bufs[level as usize];
    let centre = [centre[0] / s, centre[1] / s];
    let a1 = [a1[0] / s, a1[1] / s];
    let a2 = [a2[0] / s, a2[1] / s];
    let det = det / (s * s);
    let inv_det = 1.0 / det;
    let (ext_x, ext_y) = (ext_x / s, ext_y / s);
    let x0 = ((centre[0] - ext_x).floor().max(0.0)) as i64;
    let x1 = ((centre[0] + ext_x).ceil().min(lw as f32 - 1.0)) as i64;
    let y0 = ((centre[1] - ext_y).floor().max(0.0)) as i64;
    let y1 = ((centre[1] + ext_y).ceil().min(lh as f32 - 1.0)) as i64;
    if x1 < x0 || y1 < y0 {
        return;
    }
    for py in y0..=y1 {
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - centre[0];
            let dy = py as f32 + 0.5 - centre[1];
            // (u, v) in the parallelogram's own frame: solve [a1 a2]·(u,v)ᵀ = d.
            let u = (dx * a2[1] - dy * a2[0]) * inv_det;
            let v = (dy * a1[0] - dx * a1[1]) * inv_det;
            // The quadratic B-spline, in half-axis units where a full grid
            // step is 2. Support is 1.5 steps each way.
            if u.abs() >= 3.0 || v.abs() >= 3.0 {
                continue;
            }
            let mut k = bspline_q(u * 0.5) * bspline_q(v * 0.5);
            if rims.is_some() {
                k *= rest * housing(room + slope[0] * u + slope[1] * v, wide);
            }
            let idx = ((py as u32 * lw + px as u32) * 3) as usize;
            if let Some(px3) = out.get_mut(idx..idx + 3) {
                px3[0] += peak[0] * k;
                px3[1] += peak[1] * k;
                px3[2] += peak[2] * k;
            }
        }
    }
}
