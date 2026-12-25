use super::bake::FlareBaked;
use super::barrel::{bounce, BARREL};
use super::coating::{cauchy_ior, fresnel_cos, surface_reflectance, FlareSurface};
use super::params::{NO_BOUNCE, SENSOR_MM};
use super::spectral::{refl_lookup, SpectralBand, SPECTRAL_SUB};

/// Snell refraction in vector form: incidence `i` and normal `n` (opposing
/// the ray) unit vectors, `o = n1/n2`. Total internal reflection returns
/// None.
// Negated comparison deliberate: NaN reads as dead (see `intersect`).
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub(crate) fn refract3(i: [f32; 3], n: [f32; 3], o: f32) -> Option<[f32; 3]> {
    let cos_i = -(i[0] * n[0] + i[1] * n[1] + i[2] * n[2]);
    let sin2_t = o * o * (1.0 - cos_i * cos_i);
    if sin2_t >= 1.0 {
        return None;
    }
    let k = o * cos_i - (1.0 - sin2_t).sqrt();
    let v = [
        o * i[0] + k * n[0],
        o * i[1] + k * n[1],
        o * i[2] + k * n[2],
    ];
    let sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if !(sq > 1e-18) || !sq.is_finite() {
        return None;
    }
    let inv = 1.0 / sq.sqrt();
    Some([v[0] * inv, v[1] * inv, v[2] * inv])
}

pub(crate) fn reflect3(i: [f32; 3], n: [f32; 3]) -> [f32; 3] {
    let d = 2.0 * (i[0] * n[0] + i[1] * n[1] + i[2] * n[2]);
    let v = [i[0] - d * n[0], i[1] - d * n[1], i[2] - d * n[2]];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / len, v[1] / len, v[2] / len]
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lean {
    pub pos: [f32; 3],
    pub dir: [f32; 3],
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Lean {
    pub fn of_light(
        light: [f32; 2],
        by: [f32; 2],
        aspect_h_over_w: f32,
        focal_mm: f32,
        sensor_w_mm: f32,
    ) -> Self {
        let d = light_direction(light, aspect_h_over_w, focal_mm, sensor_w_mm);
        let v = [
            -by[0] * sensor_w_mm,
            by[1] * aspect_h_over_w * sensor_w_mm,
            0.0,
        ];
        let per = d[2] / focal_mm;
        let along = dot3(d, v);
        Self {
            pos: [0.0; 3],
            dir: [0, 1, 2].map(|k| (v[k] - d[k] * along) * per),
        }
    }

    pub fn of_pupil(by: [f32; 2]) -> Self {
        Self {
            pos: [by[0], by[1], 0.0],
            dir: [0.0; 3],
        }
    }

    fn meet(&mut self, t: f32, dir: [f32; 3], norm: [f32; 3]) {
        let p = [0, 1, 2].map(|k| self.pos[k] + t * self.dir[k]);
        let dt = -dot3(p, norm) / dot3(dir, norm);
        self.pos = [0, 1, 2].map(|k| p[k] + dt * dir[k]);
    }

    fn reflect(&mut self, dir: [f32; 3], norm: [f32; 3], turn: [f32; 3]) {
        let c = dot3(dir, norm);
        let dc = dot3(self.dir, norm) + dot3(dir, turn);
        self.dir = [0, 1, 2].map(|k| self.dir[k] - 2.0 * (c * turn[k] + dc * norm[k]));
    }

    fn refract(&mut self, dir: [f32; 3], norm: [f32; 3], turn: [f32; 3], o: f32) {
        let c = -dot3(dir, norm);
        let dc = -(dot3(self.dir, norm) + dot3(dir, turn));
        let root = (1.0 - o * o * (1.0 - c * c)).max(1e-6).sqrt();
        let k0 = o * c - root;
        let dk = o * dc - o * o * c * dc / root;
        self.dir = [0, 1, 2].map(|k| o * self.dir[k] + dk * norm[k] + k0 * turn[k]);
    }

    pub(super) fn cross(&mut self, t: f32, dir: [f32; 3], norm: [f32; 3], curve: f32, bend: Bend) {
        self.meet(t, dir, norm);
        let turn = self.pos.map(|p| p * curve);
        match bend {
            Bend::Reflect => self.reflect(dir, norm, turn),
            Bend::Refract(o) => self.refract(dir, norm, turn, o),
            Bend::Straight => {}
        }
    }

    pub(super) fn bounce_wall(&mut self, t: f32, dir: [f32; 3], norm: [f32; 3], bore: f32) {
        self.meet(t, dir, norm);
        let turn = [-self.pos[0] / bore, -self.pos[1] / bore, 0.0];
        self.reflect(dir, norm, turn);
    }

    fn land(&self, t: f32, dir: [f32; 3]) -> [f32; 2] {
        let p = [0, 1, 2].map(|k| self.pos[k] + t * self.dir[k]);
        let dt = -p[2] / dir[2];
        let out = [p[0] + dt * dir[0], p[1] + dt * dir[1]];
        if out.iter().all(|v| v.is_finite()) {
            out
        } else {
            [0.0; 2]
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Bend {
    Reflect,
    Refract(f32),
    Straight,
}

struct Hit {
    pos: [f32; 3],
    norm: [f32; 3],
    curve: f32,
    t: f32,
    missed: bool,
}

/// Intersect a ray with one surface: flat plane
/// at the vertex z, else ray–sphere picking the intersection closest to the
/// vertex. The clear semi-aperture clips with a 10% skirt: rays inside it
/// stay formally alive (the housing feather zeroes their weight), so quads
/// at a housing boundary fade instead of dying corner-by-corner — a
/// frame-filling defocused ghost otherwise shows its cull boundary as giant
/// staircase rectangles. Returns (hit position, normal opposing the ray) or
/// None. `semi_ap` is passed separately so the f-stop can scale the stop
/// surface without touching the table.
// The negated comparisons are deliberate: `!(t > eps)` is false for NaN, so
// a degenerate ray reads as dead instead of propagating NaN (the
// guard style the WGSL twin mirrors).
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn intersect(pos: [f32; 3], dir: [f32; 3], radius: f32, z_mm: f32) -> Option<Hit> {
    if dir[2].abs() < 1e-12 {
        return None;
    }
    if radius.abs() < 1e-6 {
        let t = (z_mm - pos[2]) / dir[2];
        if !(t > 1e-6) {
            return None;
        }
        let hit = [
            pos[0] + dir[0] * t,
            pos[1] + dir[1] * t,
            pos[2] + dir[2] * t,
        ];
        let n = if dir[2] > 0.0 {
            [0.0, 0.0, -1.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        return Some(Hit {
            pos: hit,
            norm: n,
            curve: 0.0,
            t,
            missed: false,
        });
    }
    let centre = [0.0, 0.0, z_mm + radius];
    let oc = [pos[0] - centre[0], pos[1] - centre[1], pos[2] - centre[2]];
    let a = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    let b = 2.0 * (oc[0] * dir[0] + oc[1] * dir[1] + oc[2] * dir[2]);
    let c = oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2] - radius * radius;
    let disc = b * b - 4.0 * a * c;
    let mut t = -1.0_f32;
    if disc >= 0.0 {
        let sd = disc.sqrt();
        let inv2a = 0.5 / a;
        let t1 = (-b - sd) * inv2a;
        let t2 = (-b + sd) * inv2a;
        if t1 > 1e-6 && t2 > 1e-6 {
            let z1 = pos[2] + t1 * dir[2];
            let z2 = pos[2] + t2 * dir[2];
            t = if (z1 - z_mm).abs() < (z2 - z_mm).abs() {
                t1
            } else {
                t2
            };
        } else if t1 > 1e-6 {
            t = t1;
        } else if t2 > 1e-6 {
            t = t2;
        }
    }
    if t <= 0.0 {
        // The ray misses the sphere (or it lies behind): continue VIRTUALLY
        // through the surface's vertex plane instead of dying. A
        // miss means the ray is outside the element's glass — physically it
        // hits the mount and is absorbed, so its weight is forced to zero by
        // the caller — but killing it also killed every grid cell touching
        // it, and a ghost bounded by such misses wore its pupil grid as a
        // staircase. The virtual hit keeps the cell geometry defined; the
        // zero weight keeps the light honest.
        let t = (z_mm - pos[2]) / dir[2];
        if !(t > 1e-6) {
            return None;
        }
        let hit = [
            pos[0] + dir[0] * t,
            pos[1] + dir[1] * t,
            pos[2] + dir[2] * t,
        ];
        let n = if dir[2] > 0.0 {
            [0.0, 0.0, -1.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        return Some(Hit {
            pos: hit,
            norm: n,
            curve: 0.0,
            t,
            missed: true,
        });
    }
    let hit = [
        pos[0] + dir[0] * t,
        pos[1] + dir[1] * t,
        pos[2] + dir[2] * t,
    ];
    let inv_r = 1.0 / radius.abs();
    let mut n = [
        (hit[0] - centre[0]) * inv_r,
        (hit[1] - centre[1]) * inv_r,
        (hit[2] - centre[2]) * inv_r,
    ];
    let mut curve = inv_r;
    if n[0] * dir[0] + n[1] * dir[1] + n[2] * dir[2] > 0.0 {
        n = [-n[0], -n[1], -n[2]];
        curve = -inv_r;
    }
    Some(Hit {
        pos: hit,
        norm: n,
        curve,
        t,
        missed: false,
    })
}

/// The light direction for a light at `light` (raster fraction, y down) on
/// a lens of `focal_mm`, aspect `h/w`. Sensor y is up, so the y fraction
/// flips sign; a light at the frame corner enters at the true corner field
/// angle.
pub fn light_direction(
    light: [f32; 2],
    aspect_h_over_w: f32,
    focal_mm: f32,
    sensor_w_mm: f32,
) -> [f32; 3] {
    let half_w = sensor_w_mm / 2.0;
    let x = (light[0] * 2.0 - 1.0) * half_w;
    let y = -(light[1] * 2.0 - 1.0) * aspect_h_over_w * half_w;
    let v = [-x, -y, focal_mm];
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    [v[0] / len, v[1] / len, v[2] / len]
}

/// Where one light sits in the field, for the starburst's cat's-eye slice:
/// `(field fraction, azimuth)` for a light at `light` (raster fraction) on a
/// raster of aspect `h/w`.
///
/// The field fraction is the light's offset in sensor millimetres — the
/// same convention [`light_direction`] projects with, the x fraction against
/// the sensor half-width and the y fraction against that half-width times
/// the raster aspect — over the sensor's half-diagonal, clamped to 1. A
/// light at the frame corner of a 3:2 raster reads 1; a squarer raster
/// reaches the corner sooner and clamps.
///
/// The azimuth is measured on the **raster's** offsets, y DOWN, because
/// what it rotates is the sprite in raster space. Sensor y is up, so this
/// mirrors the true meridional angle — invisible, because the cat's-eye is
/// symmetric about the meridional plane and so is its diffraction pattern.
pub fn starburst_field(light: [f32; 2], aspect_h_over_w: f32) -> (f32, f32) {
    let half_w = SENSOR_MM[0] / 2.0;
    let dx = light[0] - 0.5;
    let dy = light[1] - 0.5;
    let x_mm = 2.0 * dx * half_w;
    let y_mm = 2.0 * dy * aspect_h_over_w * half_w;
    let half_diag = 0.5 * (SENSOR_MM[0] * SENSOR_MM[0] + SENSOR_MM[1] * SENSOR_MM[1]).sqrt();
    let frac = (x_mm.hypot(y_mm) / half_diag).clamp(0.0, 1.0);
    (frac, dy.atan2(dx))
}

/// Trace one pupil sample through one ghost path at one wavelength — the
/// three-phase walk with the four-bounce path's two extra phases,
/// the CPU twin the WGSL splat kernel mirrors op-for-op. `origin` is the ray
/// start (mm), `dir` the unit beam direction; the ray transmits through every
/// surface except the path's bounces, where it reflects (weight × R;
/// transmits weight × (1−R)). Returns the sensor landing (mm, y up) and the
/// accumulated Fresnel weight. A two-bounce path — `[a, b, NO_BOUNCE,
/// NO_BOUNCE]` — executes exactly the statements it always did.
#[allow(clippy::too_many_arguments)]
// Negated comparisons deliberate: NaN reads as dead (see `intersect`).
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn trace_splat(
    baked: &FlareBaked,
    path: [u32; 4],
    lambda_nm: f32,
    origin: [f32; 3],
    dir: [f32; 3],
    coating_mix: f32,
    stop_scale: f32,
    sensor_shift_mm: f32,
) -> Option<([f32; 2], f32)> {
    let (at, weight, ..) = trace_leans(
        baked,
        path,
        lambda_nm,
        origin,
        dir,
        [],
        coating_mix,
        stop_scale,
        sensor_shift_mm,
    )?;
    Some((at, weight))
}

pub type Carried<const N: usize> = ([f32; 2], f32, [[f32; 2]; N], f32);

#[allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]
pub fn trace_leans<const N: usize>(
    baked: &FlareBaked,
    path: [u32; 4],
    lambda_nm: f32,
    origin: [f32; 3],
    dir: [f32; 3],
    leans: [Lean; N],
    coating_mix: f32,
    stop_scale: f32,
    sensor_shift_mm: f32,
) -> Option<Carried<N>> {
    let surfs = &baked.surfaces;
    let n = surfs.len();
    let (a_idx, b_idx) = (path[0] as usize, path[1] as usize);
    let (c_idx, d_idx) = (path[2] as usize, path[3] as usize);
    let four = path[2] != NO_BOUNCE;
    if n < 3 || a_idx >= b_idx || b_idx >= n {
        return None;
    }
    if four && (c_idx >= n || c_idx <= a_idx || d_idx >= c_idx) {
        return None;
    }
    /// The walking ray: position, direction, surviving energy, the medium it
    /// is in, and its worst relative aperture crossing so far. `rrel2` is
    /// tracked SQUARED and rooted once at the end: the worst crossing
    /// is the largest ratio either way — `max` and `sqrt` commute for
    /// non-negative values — so this is the same number for one square root a
    /// ray instead of one per surface, on the hottest loop the effect has.
    /// Rays that graze a housing edge fade smoothly through the 0.95..1
    /// feather at the end instead of the hard clip alone — without it, a
    /// defocused ghost's cull boundary shows as giant staircase quads.
    struct Ray<const N: usize> {
        pos: [f32; 3],
        dir: [f32; 3],
        leans: [Lean; N],
        weight: f32,
        ior: f32,
        rrel2: f32,
    }
    let mut ray = Ray {
        pos: origin,
        dir,
        leans,
        weight: 1.0,
        ior: 1.0,
        rrel2: 0.0,
    };

    let ior_at = |s: &FlareSurface| cauchy_ior(s.cauchy_a, s.cauchy_b, lambda_nm);
    let ior_before = |idx: usize| -> f32 {
        if idx == 0 {
            1.0
        } else {
            ior_at(&surfs[idx - 1])
        }
    };

    // One surface crossing — the body all three phases share, in the exact
    // per-surface arithmetic order the WGSL twin mirrors. `n2` is the medium
    // past the surface in the walk's direction; `reflect` bounces instead of
    // refracting (the ghost pair's two mirror surfaces).
    let step = |ray: &mut Ray<N>, s: &FlareSurface, n2: f32, reflect: bool| -> Option<()> {
        let semi = if s.is_stop > 0.5 {
            s.semi_ap_mm * stop_scale
        } else {
            s.semi_ap_mm
        };
        let Hit {
            pos: hit,
            norm,
            curve,
            t,
            missed,
        } = intersect(ray.pos, ray.dir, s.radius_mm, s.z_mm)?;
        ray.pos = hit;
        if missed {
            // Outside the element's glass entirely: the mount absorbs it.
            // Weight goes to zero through the housing feather; the ray
            // itself continues so its grid cells stay whole.
            ray.rrel2 = ray.rrel2.max(4.0);
        }
        // The feather's denominator is the smaller of the clear aperture
        // and the glass's own lateral extent: a transcribed
        // prescription can claim a clear aperture wider than the sphere it
        // sits on, and rays then MISSED the glass while their feather still
        // read "well inside" — a one-cell hard step at the ghost's bore
        // edge. Clamped, the feather reaches zero before the miss can.
        let semi_r = if s.radius_mm.abs() < 1e-6 {
            semi.max(1e-6)
        } else {
            semi.min(s.radius_mm.abs()).max(1e-6)
        };
        ray.rrel2 = ray
            .rrel2
            .max((ray.pos[0] * ray.pos[0] + ray.pos[1] * ray.pos[1]) / (semi_r * semi_r));
        let n1 = ray.ior;
        let cos_i = (norm[0] * ray.dir[0] + norm[1] * ray.dir[1] + norm[2] * ray.dir[2]).abs();
        let r = surface_reflectance(
            cos_i,
            n1,
            n2,
            s.coating_design,
            s.coating_layers,
            lambda_nm,
            coating_mix,
        );
        let was = ray.dir;
        let mut bend = Bend::Reflect;
        if reflect {
            ray.dir = reflect3(ray.dir, norm);
            ray.weight *= r;
        } else {
            bend = Bend::Straight;
            match refract3(ray.dir, norm, n1 / n2) {
                Some(d) => {
                    ray.dir = d;
                    bend = Bend::Refract(n1 / n2);
                }
                // Total internal reflection: the transmitted energy is
                // already ~0 (Fresnel reaches 1 smoothly on approach), so
                // the ray continues STRAIGHT with its weight forced to
                // zero — the last cell-killer with no feather, and
                // the stair-steps on hard vignetted ghost edges.
                None => ray.rrel2 = ray.rrel2.max(4.0),
            }
            ray.weight *= 1.0 - r;
            ray.ior = n2;
        }
        for lean in &mut ray.leans {
            lean.cross(t, was, norm, curve, bend);
        }
        Some(())
    };

    for (s_idx, s) in surfs.iter().enumerate().take(b_idx + 1) {
        step(&mut ray, s, ior_at(s), s_idx == b_idx)?;
    }
    // Phase 2: backward through b-1..=a, reflecting at a. The mirror at `a`
    // sends the ray forward again, into a's own glass.
    for s_idx in (a_idx..b_idx).rev() {
        let s = &surfs[s_idx];
        let reflect = s_idx == a_idx;
        step(&mut ray, s, ior_before(s_idx), reflect)?;
        if reflect {
            ray.ior = ior_at(s);
        }
    }
    // Phase 3: forward through a+1.., reflecting at c if the path has a
    // third bounce. Without one `end3` is n and `c_idx` the sentinel, which
    // no surface index can equal — so a two-bounce path runs the original
    // phase 3 statement for statement.
    let end3 = if four { c_idx + 1 } else { n };
    for (s_idx, s) in surfs.iter().enumerate().take(end3).skip(a_idx + 1) {
        step(&mut ray, s, ior_at(s), s_idx == c_idx)?;
    }
    if four {
        // Phase 4: backward through c-1..=d, reflecting at d. Phase
        // 2's walk again, one leg further in — same reversed media, same
        // hand-back of the ior at the mirror.
        for s_idx in (d_idx..c_idx).rev() {
            let s = &surfs[s_idx];
            let reflect = s_idx == d_idx;
            step(&mut ray, s, ior_before(s_idx), reflect)?;
            if reflect {
                ray.ior = ior_at(s);
            }
        }
        for s in surfs.iter().skip(d_idx + 1) {
            step(&mut ray, s, ior_at(s), false)?;
        }
    }

    if ray.dir[2].abs() < 1e-12 {
        return None;
    }
    let t = (baked.sensor_z_mm + sensor_shift_mm - ray.pos[2]) / ray.dir[2];
    if !(t > -1e-3) {
        return None;
    }
    let x = ray.pos[0] + ray.dir[0] * t;
    let y = ray.pos[1] + ray.dir[1] * t;
    if !x.is_finite() || !y.is_finite() || !ray.weight.is_finite() {
        return None;
    }
    let ft = ((1.0 - ray.rrel2.sqrt()) / 0.05).clamp(0.0, 1.0);
    Some((
        [x, y],
        ray.weight * (ft * ft * (3.0 - 2.0 * ft)),
        ray.leans.map(|l| l.land(t, ray.dir)),
        ray.rrel2.sqrt(),
    ))
}

/// The STRAIGHT imaging path through the whole stack: no
/// reflections, every surface refracted front to back, returning the same
/// housing/vignette feather [`trace_splat`] applies at the sensor — 1 for a
/// ray that clears every clear aperture comfortably, falling smoothly to 0
/// as it grazes one, `None` for a ray that dies (total internal reflection,
/// or a surface it can never reach).
///
/// This is what shapes the cat's-eye: at a field angle the mechanical stops
/// in front of and behind the iris clip the bundle from opposite sides, so
/// the hole light actually diffracts through is a lens-shaped sliver rather
/// than the iris polygon. The **stop surface is deliberately skipped** when
/// accumulating the feather: the iris is already in the polygon mask
/// [`super::starburst`] multiplies this by, and counting it twice would
/// shrink every aperture image by its own edge.
pub fn trace_transmit(
    baked: &FlareBaked,
    lambda_nm: f32,
    origin: [f32; 3],
    dir: [f32; 3],
) -> Option<f32> {
    let surfs = &baked.surfaces;
    if surfs.len() < 3 {
        return None;
    }
    let mut pos = origin;
    let mut d = dir;
    let mut ior = 1.0_f32;
    let mut rrel2 = 0.0_f32;
    for s in surfs.iter() {
        let Hit {
            pos: hit,
            norm,
            missed,
            ..
        } = intersect(pos, d, s.radius_mm, s.z_mm)?;
        pos = hit;
        if missed {
            // Outside the glass entirely: the mount absorbs it (the same
            // 4.0 `trace_splat` uses, which the feather reads as gone).
            rrel2 = rrel2.max(4.0);
        }
        if s.is_stop <= 0.5 {
            // The feather denominator is `trace_splat`'s exactly: the
            // smaller of the clear aperture and the glass's own lateral
            // extent.
            let semi_r = if s.radius_mm.abs() < 1e-6 {
                s.semi_ap_mm.max(1e-6)
            } else {
                s.semi_ap_mm.min(s.radius_mm.abs()).max(1e-6)
            };
            rrel2 = rrel2.max((pos[0] * pos[0] + pos[1] * pos[1]) / (semi_r * semi_r));
        }
        let n2 = cauchy_ior(s.cauchy_a, s.cauchy_b, lambda_nm);
        d = refract3(d, norm, ior / n2)?;
        ior = n2;
    }
    if !rrel2.is_finite() {
        return None;
    }
    let ft = ((1.0 - rrel2.sqrt()) / 0.05).clamp(0.0, 1.0);
    Some(ft * ft * (3.0 - 2.0 * ft))
}

struct SpectralRay {
    pos: [f32; 3],
    dir: [f32; 3],
    leans: Option<[Lean; 2]>,
    /// Per-sub-sample energy throughput; the geometry is shared.
    thru: [f32; SPECTRAL_SUB],
    ior: f32,
    rrel2: f32,
    near: [f32; 2],
}

/// [`trace_splat`]'s spectral sibling (entry A2): the identical
/// three-phase walk at the band's geometry wavelength, but the ray's energy
/// is carried per radiometric sub-sample — [`SPECTRAL_SUB`] throughputs, one
/// per 1/8th of the band, each reading the baked reflectance table at its
/// own wavelength — and folded against the band's CIE weights at the sensor.
/// Returns `(landing, geometric weight, rgb)`: the geometric weight is the
/// housing feather alone (what the caller multiplies by the iris mask and
/// the splat smooths), the rgb is the band-integrated energy.
///
/// Kept beside [`trace_splat`] as a sibling rather than folded into it: the
/// scalar walk serves the bake's thousands of ranking probes, where 8×
/// radiometry would be spent on answers nothing reads, and this one is the
/// WGSL trace kernel's oracle. The two walks must stay geometry-identical —
/// any edit to one's phases or feathering belongs in both.
// Range loops deliberate: `step` takes the surface INDEX (the reflectance
// table is keyed by it), so iterator-with-enumerate buys nothing here.
#[allow(clippy::too_many_arguments, clippy::needless_range_loop)]
pub fn trace_splat_spectral(
    baked: &FlareBaked,
    path: [u32; 4],
    band: &SpectralBand,
    origin: [f32; 3],
    dir: [f32; 3],
    coating_mix: f32,
    stop_scale: f32,
    sensor_shift_mm: f32,
) -> Option<([f32; 2], f32, [f32; 3])> {
    let at = trace_soft(
        baked,
        path,
        band,
        origin,
        dir,
        None,
        false,
        coating_mix,
        stop_scale,
        sensor_shift_mm,
    )?;
    Some((at.pos, at.weight, at.rgb))
}

pub const GONE: f32 = 1.05;
pub const BENT_BACK: f32 = 1.5;

pub const HOUSING_FADE: f32 = 0.05;
pub const HOUSING_SPREAD: f32 = 0.011_18;

pub fn housing(room: f32, wide: f32) -> f32 {
    let t = (0.5 + (room / HOUSING_FADE - 0.5) / wide).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub pos: [f32; 2],
    pub weight: f32,
    pub room: f32,
    pub closing: [f32; 2],
    pub rgb: [f32; 3],
    pub leans: [[f32; 2]; 2],
}

#[allow(clippy::too_many_arguments, clippy::needless_range_loop)]
pub fn trace_soft(
    baked: &FlareBaked,
    path: [u32; 4],
    band: &SpectralBand,
    origin: [f32; 3],
    dir: [f32; 3],
    leans: Option<[Lean; 2]>,
    direct: bool,
    coating_mix: f32,
    stop_scale: f32,
    sensor_shift_mm: f32,
) -> Option<Landing> {
    let surfs = &baked.surfaces;
    let n = surfs.len();
    let (a_idx, b_idx) = (path[0] as usize, path[1] as usize);
    let (c_idx, d_idx) = (path[2] as usize, path[3] as usize);
    let four = path[2] != NO_BOUNCE;
    let barrel = path[1] == BARREL;
    if n < 3 || (barrel && a_idx >= n) || (!barrel && (a_idx >= b_idx || b_idx >= n)) {
        return None;
    }
    if four && (c_idx >= n || c_idx <= a_idx || d_idx >= c_idx) {
        return None;
    }
    let lambda_nm = band.traced_nm;
    let mut ray = SpectralRay {
        pos: origin,
        dir,
        leans,
        thru: [1.0; SPECTRAL_SUB],
        ior: 1.0,
        rrel2: 0.0,
        near: [0.0; 2],
    };

    let ior_at = |s: &FlareSurface| cauchy_ior(s.cauchy_a, s.cauchy_b, lambda_nm);
    let ior_before = |idx: usize| -> f32 {
        if idx == 0 {
            1.0
        } else {
            ior_at(&surfs[idx - 1])
        }
    };

    // One surface crossing — geometry exactly as `trace_splat`; radiometry
    // per sub-sample from the baked table, blended against plain Fresnel by
    // the frame-time Coating dial. `reverse` says which direction the table
    // is read in (phase 2 crosses surfaces back to front).
    let step = |ray: &mut SpectralRay,
                s_idx: usize,
                n2: f32,
                reflect: bool,
                reverse: bool|
     -> Option<()> {
        let s = &surfs[s_idx];
        let semi = if s.is_stop > 0.5 {
            s.semi_ap_mm * stop_scale
        } else {
            s.semi_ap_mm
        };
        let Hit {
            pos: hit,
            norm,
            curve,
            t,
            missed,
        } = intersect(ray.pos, ray.dir, s.radius_mm, s.z_mm)?;
        ray.pos = hit;
        let semi_r = if s.radius_mm.abs() < 1e-6 {
            semi.max(1e-6)
        } else {
            semi.min(s.radius_mm.abs()).max(1e-6)
        };
        if missed && direct {
            return None;
        }
        let gone = if missed { GONE } else { 0.0 };
        let rrel2 = (ray.pos[0] * ray.pos[0] + ray.pos[1] * ray.pos[1]) / (semi_r * semi_r);
        let nearest = rrel2.max(gone) > ray.rrel2;
        ray.rrel2 = ray.rrel2.max(rrel2.max(gone));
        let n1 = ray.ior;
        let cos_i = (norm[0] * ray.dir[0] + norm[1] * ray.dir[1] + norm[2] * ray.dir[2]).abs();
        // Plain Fresnel at the band wavelength: the smooth part, and the
        // whole answer at Coating 0.
        let plain = fresnel_cos(cos_i, n1, n2);
        let mix = if s.coating_layers < -0.5 {
            1.0
        } else {
            coating_mix.clamp(0.0, 1.0)
        };
        let was = ray.dir;
        let mut bend = Bend::Reflect;
        if reflect {
            ray.dir = reflect3(ray.dir, norm);
            for (k, t) in ray.thru.iter_mut().enumerate() {
                let coated =
                    refl_lookup(&baked.reflectance, s_idx, reverse, band.sub_idx[k], cos_i);
                let r = (plain + (coated - plain) * mix).clamp(0.0, 1.0);
                *t *= r;
            }
        } else {
            bend = Bend::Straight;
            match refract3(ray.dir, norm, n1 / n2) {
                Some(d) => {
                    ray.dir = d;
                    bend = Bend::Refract(n1 / n2);
                }
                None if direct => return None,
                None => ray.rrel2 = ray.rrel2.max(BENT_BACK),
            }
            for (k, t) in ray.thru.iter_mut().enumerate() {
                let coated =
                    refl_lookup(&baked.reflectance, s_idx, reverse, band.sub_idx[k], cos_i);
                let r = (plain + (coated - plain) * mix).clamp(0.0, 1.0);
                *t *= 1.0 - r;
            }
            ray.ior = n2;
        }
        let at = [ray.pos[0], ray.pos[1]].map(|p| p / (semi_r * semi_r));
        for (k, lean) in ray.leans.iter_mut().flatten().enumerate() {
            lean.cross(t, was, norm, curve, bend);
            if nearest {
                ray.near[k] = at[0] * lean.pos[0] + at[1] * lean.pos[1];
            }
        }
        Some(())
    };

    if barrel {
        for s_idx in 0..n {
            if s_idx == a_idx {
                let r = bounce(
                    &surfs[s_idx],
                    &mut ray.pos,
                    &mut ray.dir,
                    ray.leans.as_mut(),
                )?;
                ray.thru.iter_mut().for_each(|t| *t *= r);
            }
            step(&mut ray, s_idx, ior_at(&surfs[s_idx]), false, false)?;
        }
        return land(baked, &ray, band, sensor_shift_mm);
    }
    for s_idx in 0..=b_idx {
        let n2 = ior_at(&surfs[s_idx]);
        step(&mut ray, s_idx, n2, s_idx == b_idx, false)?;
    }
    for s_idx in (a_idx..b_idx).rev() {
        let reflect = s_idx == a_idx;
        let n2 = ior_before(s_idx);
        step(&mut ray, s_idx, n2, reflect, true)?;
        if reflect {
            ray.ior = ior_at(&surfs[s_idx]);
        }
    }
    // Phase 3: forward through a+1.., reflecting at c if the path has a
    // third bounce — the geometry `trace_splat` walks, as this
    // sibling's contract requires.
    let end3 = if four { c_idx + 1 } else { n };
    for s_idx in (a_idx + 1)..end3 {
        let n2 = ior_at(&surfs[s_idx]);
        step(&mut ray, s_idx, n2, s_idx == c_idx, false)?;
    }
    if four {
        // Phase 4: backward through c-1..=d, reflecting at d — reversed
        // media, so the reflectance table is read the other way round.
        for s_idx in (d_idx..c_idx).rev() {
            let reflect = s_idx == d_idx;
            let n2 = ior_before(s_idx);
            step(&mut ray, s_idx, n2, reflect, true)?;
            if reflect {
                ray.ior = ior_at(&surfs[s_idx]);
            }
        }
        for s_idx in (d_idx + 1)..n {
            let n2 = ior_at(&surfs[s_idx]);
            step(&mut ray, s_idx, n2, false, false)?;
        }
    }

    land(baked, &ray, band, sensor_shift_mm)
}

#[allow(clippy::needless_range_loop)]
fn land(
    baked: &FlareBaked,
    ray: &SpectralRay,
    band: &SpectralBand,
    sensor_shift_mm: f32,
) -> Option<Landing> {
    if ray.dir[2].abs() < 1e-12 {
        return None;
    }
    let t = (baked.sensor_z_mm + sensor_shift_mm - ray.pos[2]) / ray.dir[2];
    // Negated deliberately, as in `trace_splat`: NaN must read as dead.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    if !(t > -1e-3) {
        return None;
    }
    let x = ray.pos[0] + ray.dir[0] * t;
    let y = ray.pos[1] + ray.dir[1] * t;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let mut rgb = [0.0_f32; 3];
    for k in 0..SPECTRAL_SUB {
        let thru = ray.thru[k];
        if !thru.is_finite() {
            return None;
        }
        rgb[0] += thru * band.sub_rgb[k][0];
        rgb[1] += thru * band.sub_rgb[k][1];
        rgb[2] += thru * band.sub_rgb[k][2];
    }
    let rrel = ray.rrel2.sqrt();
    let room = 1.0 - rrel;
    Some(Landing {
        pos: [x, y],
        weight: housing(room, 1.0),
        room,
        closing: ray.near.map(|n| -n / rrel.max(1e-6)),
        rgb,
        leans: ray
            .leans
            .map_or([[0.0; 2]; 2], |l| l.map(|l| l.land(t, ray.dir))),
    })
}

/// The pupil mask weight for a unit-disc point: 1 inside the iris shape,
/// feathering to 0 at the edge over `softness`. The polygon bound blends
/// toward the circle by `roundness`. Shared by the pupil grid and the
/// aperture image bake so the starburst and the ghosts agree.
pub fn pupil_mask(u: f32, v: f32, blades: u32, rot_rad: f32, roundness: f32, softness: f32) -> f32 {
    let t = pupil_room(u, v, blades, rot_rad, roundness, softness).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn pupil_room(u: f32, v: f32, blades: u32, rot_rad: f32, roundness: f32, softness: f32) -> f32 {
    let r = (u * u + v * v).sqrt();
    let blades = blades.clamp(3, 16);
    let sector = std::f32::consts::TAU / blades as f32;
    let apothem = (std::f32::consts::PI / blades as f32).cos();
    let angle = v.atan2(u) - rot_rad;
    let mut a = angle % sector;
    if a < 0.0 {
        a += sector;
    }
    let poly_bound = apothem / (a - sector * 0.5).cos();
    let bound = poly_bound + (1.0 - poly_bound) * roundness.clamp(0.0, 1.0);
    let soft = (softness.clamp(0.0, 1.0) * bound).max(1e-4);
    (bound - r) / soft
}
