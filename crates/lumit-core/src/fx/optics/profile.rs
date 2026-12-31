use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::fx::{lens, lens_flare::grid::lens_text_hash, optics::vignette};

pub const FULL_FRAME_MM: f32 = 36.0;
const FORMAT_MM: (f64, f64) = (36.0, 24.0);
const GAIN: f64 = 33.0;
const DISTORTION_RAYS: usize = 12;
const ILLUMINATION_FIELDS: usize = 8;
const ILLUMINATION_RINGS: usize = 24;
pub const TABLE_BASE: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub k1: f32,
    pub k2: f32,
    pub k3: f32,
    pub k1_vertical: f32,
    pub squeeze: f32,
    pub natural: f32,
    pub falloff: f32,
    pub aspect: f32,
    pub clip: f32,
    pub fringe: f32,
    pub spherical: f32,
    pub coma: f32,
    pub astigmatism: f32,
    pub field_curvature: f32,
    pub breathing: f32,
    pub reference_fstop: f32,
    pub bokeh_squeeze: f32,
    pub stretch: f32,
    pub bloom_squeeze: f32,
    pub cat_eye: f32,
    pub swirl: f32,
    pub iris: Option<Iris>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Iris {
    pub blades: f32,
    pub roundness: f32,
    pub rotation: f32,
    pub wear: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LensProfile {
    pub name: String,
    pub focals: Vec<(f32, Look)>,
    pub wide_open_fstop: f32,
}

impl Look {
    fn lerp(&self, b: &Look, t: f32) -> Look {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Look {
            k1: m(self.k1, b.k1),
            k2: m(self.k2, b.k2),
            k3: m(self.k3, b.k3),
            k1_vertical: m(self.k1_vertical, b.k1_vertical),
            squeeze: m(self.squeeze, b.squeeze),
            natural: m(self.natural, b.natural),
            falloff: m(self.falloff, b.falloff),
            aspect: m(self.aspect, b.aspect),
            clip: m(self.clip, b.clip),
            fringe: m(self.fringe, b.fringe),
            spherical: m(self.spherical, b.spherical),
            coma: m(self.coma, b.coma),
            astigmatism: m(self.astigmatism, b.astigmatism),
            field_curvature: m(self.field_curvature, b.field_curvature),
            bokeh_squeeze: m(self.bokeh_squeeze, b.bokeh_squeeze),
            stretch: m(self.stretch, b.stretch),
            cat_eye: m(self.cat_eye, b.cat_eye),
            swirl: m(self.swirl, b.swirl),
            ..*self
        }
    }
}

impl LensProfile {
    pub fn at(&self, focal_mm: f32) -> Option<Look> {
        let first = self.focals.first()?;
        let last = self.focals.last()?;
        if focal_mm > first.0 && focal_mm < last.0 {
            let i = self.focals.iter().position(|(f, _)| *f >= focal_mm)?;
            let (lo, hi) = (self.focals.get(i.checked_sub(1)?)?, self.focals.get(i)?);
            return Some(lo.1.lerp(&hi.1, (focal_mm - lo.0) / (hi.0 - lo.0)));
        }
        let (end, mut look) = if focal_mm >= last.0 { *last } else { *first };
        if focal_mm > 0.0 && end != focal_mm {
            let s = (end / focal_mm).powi(2);
            for k in [
                &mut look.k1,
                &mut look.k2,
                &mut look.k3,
                &mut look.k1_vertical,
            ] {
                *k = (*k * s).clamp(-0.95, 0.95);
            }
            look.falloff *= end / focal_mm;
        }
        Some(look)
    }
}

type Sections = BTreeMap<String, BTreeMap<String, f32>>;

#[derive(serde::Deserialize)]
struct Preset {
    name: String,
    #[serde(default)]
    squeeze: Option<f32>,
    #[serde(default)]
    wide_open_fstop: f32,
    #[serde(default)]
    reference_fstop: Option<f32>,
    #[serde(default)]
    finishing: Sections,
    by_focal: BTreeMap<String, Sections>,
}

impl Preset {
    fn profile(self) -> LensProfile {
        let fin = |s: &str, k: &str, d: f32| {
            self.finishing
                .get(s)
                .and_then(|m| m.get(k))
                .copied()
                .unwrap_or(d)
        };
        let iris = self.finishing.contains_key("aperture").then(|| Iris {
            blades: fin("aperture", "blades", 6.0),
            roundness: fin("aperture", "roundness", 0.0),
            rotation: fin("aperture", "rotation", 0.0),
            wear: fin("aperture", "wear", 0.0),
        });
        let (breathing, bloom_squeeze) = (
            fin("breathing", "amount", 0.0),
            fin("flare", "bloom_squeeze", 1.0),
        );
        let reference_fstop = self.reference_fstop.unwrap_or(2.8);
        let mut focals: Vec<(f32, Look)> = self
            .by_focal
            .iter()
            .filter_map(|(key, t)| {
                let g = |s: &str, k: &str, d: f32| {
                    t.get(s).and_then(|m| m.get(k)).copied().unwrap_or(d)
                };
                let k1 = g("distortion", "k1", 0.0);
                let look = Look {
                    k1,
                    k2: g("distortion", "k2", 0.0),
                    k3: g("distortion", "mustache", 0.0),
                    k1_vertical: g("distortion", "k1_v", k1),
                    squeeze: g("distortion", "squeeze", self.squeeze.unwrap_or(1.0)),
                    natural: g("vignette", "amount", 0.0),
                    falloff: g("vignette", "falloff", 2.0),
                    aspect: g("vignette", "aspect", 1.0),
                    clip: g("vignette", "optical", 0.0),
                    fringe: g("ca", "amount", 0.0),
                    spherical: g("aberration", "spherical", 0.0),
                    coma: g("aberration", "coma", 0.0),
                    astigmatism: g("aberration", "astigmatism", 0.0),
                    field_curvature: g("aberration", "field_curvature", 0.0),
                    breathing,
                    reference_fstop,
                    bokeh_squeeze: g("defocus", "aspect", 1.0),
                    stretch: g("aberration", "anamorphic", 1.0),
                    bloom_squeeze,
                    cat_eye: g("defocus", "cateye", 0.0),
                    swirl: g("aberration", "swirl", 0.0),
                    iris,
                };
                Some((key.parse::<f32>().ok()?, look))
            })
            .collect();
        focals.sort_by(|a, b| a.0.total_cmp(&b.0));
        LensProfile {
            name: self.name,
            focals,
            wide_open_fstop: if self.wide_open_fstop.is_finite() {
                self.wide_open_fstop.max(0.0)
            } else {
                0.0
            },
        }
    }
}

pub fn presets() -> &'static [LensProfile] {
    static PRESETS: OnceLock<Vec<LensProfile>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        serde_json::from_str::<Vec<Preset>>(include_str!("../../../lens_presets.json"))
            .map(|all| all.into_iter().map(Preset::profile).collect())
            .unwrap_or_default()
    })
}

pub fn preset(lens_model: u32) -> Option<&'static LensProfile> {
    presets().get(lens_model.checked_sub(TABLE_BASE)? as usize)
}

pub fn traced(text: &str) -> Option<Arc<LensProfile>> {
    static TRACED: Mutex<Vec<(u64, Option<Arc<LensProfile>>)>> = Mutex::new(Vec::new());
    let hash = lens_text_hash(text);
    if let Some(hit) = TRACED.lock().ok().and_then(|list| {
        list.iter()
            .find(|(h, _)| *h == hash)
            .map(|(_, p)| p.clone())
    }) {
        return hit;
    }
    let profile = from_prescription(text).map(Arc::new);
    if let Ok(mut list) = TRACED.lock() {
        if list.len() >= 32 {
            list.remove(0);
        }
        list.push((hash, profile.clone()));
    }
    profile
}

type V = [f64; 3];

#[derive(Debug, Clone, Copy)]
struct Surface {
    radius: f64,
    c: f64,
    t: f64,
    n: f64,
    dn: f64,
    semi: f64,
}

#[derive(Debug, Clone, Default)]
struct Ray {
    y: Vec<f64>,
    u: Vec<f64>,
    out: Vec<f64>,
}

struct Paraxial {
    efl: f64,
    image_z: f64,
    ep_z: f64,
    ep_radius: f64,
    fnumber: f64,
    na: f64,
    marginal: Ray,
    chief: Ray,
    lagrange: f64,
}

pub fn from_prescription(text: &str) -> Option<LensProfile> {
    let rows = lens::rows(text)?;
    let s: Vec<Surface> = rows
        .rows
        .iter()
        .map(|r| {
            let (radius, n, abbe) = (f64::from(r.radius_mm), f64::from(r.ior), f64::from(r.abbe));
            Surface {
                radius,
                c: if radius == 0.0 { 0.0 } else { 1.0 / radius },
                t: f64::from(r.thickness_mm),
                n,
                dn: if abbe <= 1e-6 || n <= 1.0 + 1e-9 {
                    0.0
                } else {
                    (n - 1.0) / abbe
                },
                semi: f64::from(r.semi_ap_mm) * 0.5,
            }
        })
        .collect();
    let stop = rows.rows.iter().position(|r| r.stop).or_else(|| {
        s.iter()
            .enumerate()
            .min_by(|a, b| a.1.semi.total_cmp(&b.1.semi))
            .map(|(i, _)| i)
    })?;
    let half_diag = FORMAT_MM.0.hypot(FORMAT_MM.1) / 2.0;
    let half_width = FORMAT_MM.0 / 2.0;
    let px = paraxial(&s, stop, half_diag)?;
    let sums = seidel(&s, &px);
    let k = -1.0 / px.na;
    let knob = |mm: f64| (GAIN * mm.abs() / half_diag).clamp(0.0, 1.0) as f32;

    let curve: Vec<(f64, f64)> = (1..=DISTORTION_RAYS)
        .filter_map(|i| {
            let h = half_diag * i as f64 / DISTORTION_RAYS as f64;
            let (o, d) = aim(&s, stop, &px, (h / px.efl).atan())?;
            Some((h, trace(&s, o, d, false, px.image_z)?))
        })
        .collect();
    let (k1, k2) = fit_k1_k2(&curve, half_width);
    let illumination = illumination(&s, stop, &px, half_diag);
    let falloff = half_width / px.efl.abs();
    let clip = (0..=100)
        .map(|step| f64::from(step) / 100.0)
        .map(|opt| {
            let err: f64 = illumination
                .iter()
                .map(|(h, seen)| {
                    let open = f64::from(vignette::pupil((h / half_width) as f32, 0.9, 0.7));
                    (1.0 - opt * (1.0 - open) - seen).powi(2)
                })
                .sum();
            (opt, err)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0.0, |(opt, _)| opt);

    let look = Look {
        k1: k1 as f32,
        k2: k2 as f32,
        k3: 0.0,
        k1_vertical: k1 as f32,
        squeeze: 1.0,
        natural: 1.0,
        falloff: falloff as f32,
        aspect: 1.0,
        clip: clip as f32,
        fringe: ((k * sums[6]).abs() / (2.0 * half_diag)) as f32,
        spherical: knob(k * sums[0] / 2.0),
        coma: knob(k * 1.5 * sums[1]),
        astigmatism: knob(k * sums[2]),
        field_curvature: knob(k * (sums[2] + sums[3]) / 2.0),
        breathing: if internal_focus(&rows.name) {
            0.35
        } else {
            1.0
        },
        reference_fstop: px.fnumber as f32,
        bokeh_squeeze: 1.0,
        stretch: 1.0,
        bloom_squeeze: 1.0,
        cat_eye: 0.0,
        swirl: 0.0,
        iris: None,
    };
    let finite = [
        look.k1,
        look.k2,
        look.falloff,
        look.clip,
        look.fringe,
        look.spherical,
        look.coma,
        look.astigmatism,
        look.field_curvature,
        look.reference_fstop,
        px.efl as f32,
    ]
    .iter()
    .all(|v| v.is_finite());
    (finite && px.fnumber > 0.0).then(|| LensProfile {
        name: rows.name.clone(),
        focals: vec![(px.efl as f32, look)],
        wide_open_fstop: px.fnumber as f32,
    })
}

fn internal_focus(name: &str) -> bool {
    let upper = name.to_uppercase();
    let tag = upper.replace('-', "_");
    tag.contains("_IF_") || tag.ends_with("_IF") || upper.contains(" IF ")
}

fn paraxial_ray(s: &[Surface], y0: f64, u0: f64) -> Ray {
    let mut ray = Ray::default();
    let (mut y, mut u, mut n) = (y0, u0, 1.0);
    for s in s {
        ray.y.push(y);
        ray.u.push(u);
        let out = (n * u - y * (s.n - n) * s.c) / s.n;
        ray.out.push(out);
        y += s.t * out;
        u = out;
        n = s.n;
    }
    ray.y.push(y);
    ray.u.push(u);
    ray
}

fn mix(a: &Ray, b: &Ray, ca: f64, cb: f64) -> Ray {
    let f = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| ca * x + cb * y).collect();
    Ray {
        y: f(&a.y, &b.y),
        u: f(&a.u, &b.u),
        out: f(&a.out, &b.out),
    }
}

fn paraxial(s: &[Surface], stop: usize, image_h: f64) -> Option<Paraxial> {
    let last = s.len().checked_sub(1)?;
    let a = paraxial_ray(s, 1.0, 0.0);
    let b = paraxial_ray(s, 0.0, 1.0);
    let u_final = *a.out.last()?;
    if u_final.abs() < 1e-12 {
        return None;
    }
    let efl = -1.0 / u_final;
    let bfd = -a.y.get(last)? / u_final;
    let image_z = s.iter().take(last).map(|s| s.t).sum::<f64>() + bfd;
    let (a_stop, b_stop) = (*a.y.get(stop)?, *b.y.get(stop)?);
    if a_stop.abs() < 1e-12 {
        return None;
    }
    let scale = s.get(stop)?.semi / a_stop;
    let marginal = mix(&a, &b, scale, 0.0);
    let ep_radius = scale.abs();
    let ubar = image_h / efl;
    let y0 = -ubar * b_stop / a_stop;
    let chief = mix(&a, &b, y0, ubar);
    let lagrange =
        chief.u.first()? * marginal.y.first()? - marginal.u.first()? * chief.y.first()?;
    Some(Paraxial {
        efl,
        image_z,
        ep_z: if ubar.abs() > 1e-12 { -y0 / ubar } else { 0.0 },
        ep_radius,
        fnumber: efl.abs() / (2.0 * ep_radius),
        na: s.get(last)?.n * marginal.out.last()?,
        marginal,
        chief,
        lagrange,
    })
}

fn seidel(s: &[Surface], px: &Paraxial) -> [f64; 7] {
    let h = px.lagrange;
    let mut sum = [0.0; 7];
    let (mut n, mut dn) = (1.0, 0.0);
    let (m, c) = (&px.marginal, &px.chief);
    for (i, surf) in s.iter().enumerate() {
        let (Some(&y), Some(&u), Some(&up), Some(&yb), Some(&ub)) =
            (m.y.get(i), m.u.get(i), m.out.get(i), c.y.get(i), c.u.get(i))
        else {
            break;
        };
        let a = n * (y * surf.c + u);
        let ab = n * (yb * surf.c + ub);
        let d_un = up / surf.n - u / n;
        let s3 = -ab * ab * y * d_un;
        let s4 = -h * h * surf.c * (1.0 / surf.n - 1.0 / n);
        let d_dn = surf.dn / surf.n - dn / n;
        let terms = [
            -a * a * y * d_un,
            -a * ab * y * d_un,
            s3,
            s4,
            if a.abs() > 1e-9 * ab.abs().max(1.0) {
                -(ab / a) * (s3 + s4)
            } else {
                0.0
            },
            a * y * d_dn,
            ab * y * d_dn,
        ];
        for (total, t) in sum.iter_mut().zip(terms) {
            *total += t;
        }
        n = surf.n;
        dn = surf.dn;
    }
    sum
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn along(p: V, d: V, t: f64) -> V {
    [p[0] + t * d[0], p[1] + t * d[1], p[2] + t * d[2]]
}

fn hit_surface(p: V, d: V, z: f64, radius: f64) -> Option<V> {
    if radius == 0.0 {
        if d[2].abs() < 1e-12 {
            return None;
        }
        return Some(along(p, d, (z - p[2]) / d[2]));
    }
    let o = [p[0], p[1], p[2] - (z + radius)];
    let b = dot(o, d);
    let disc = b * b - (dot(o, o) - radius * radius);
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    [-b - sq, -b + sq]
        .into_iter()
        .filter(|&t| t > 1e-9)
        .map(|t| along(p, d, t))
        .min_by(|a, b| (a[2] - z).abs().total_cmp(&(b[2] - z).abs()))
}

fn step(p: &mut V, d: &mut V, n: &mut f64, z: f64, s: &Surface, clip: bool) -> Option<()> {
    let hit = hit_surface(*p, *d, z, s.radius)?;
    if clip && hit[0].hypot(hit[1]) > s.semi {
        return None;
    }
    let mut nrm = if s.radius == 0.0 {
        [0.0, 0.0, 1.0]
    } else {
        let v = [hit[0], hit[1], hit[2] - (z + s.radius)];
        let l = dot(v, v).sqrt();
        if l < 1e-12 {
            return None;
        }
        [v[0] / l, v[1] / l, v[2] / l]
    };
    if dot(nrm, *d) > 0.0 {
        nrm = [-nrm[0], -nrm[1], -nrm[2]];
    }
    if (s.n - *n).abs() > 1e-12 {
        let eta = *n / s.n;
        let ci = -dot(*d, nrm);
        let k = 1.0 - eta * eta * (1.0 - ci * ci);
        if k < 0.0 {
            return None;
        }
        let f = eta * ci - k.sqrt();
        *d = [
            eta * d[0] + f * nrm[0],
            eta * d[1] + f * nrm[1],
            eta * d[2] + f * nrm[2],
        ];
        *n = s.n;
    }
    *p = hit;
    Some(())
}

fn trace(s: &[Surface], mut p: V, mut d: V, clip: bool, image_z: f64) -> Option<f64> {
    let (mut z, mut n) = (0.0, 1.0);
    for surf in s {
        step(&mut p, &mut d, &mut n, z, surf, clip)?;
        z += surf.t;
    }
    if d[2].abs() < 1e-12 {
        return None;
    }
    Some(p[1] + (image_z - p[2]) / d[2] * d[1])
}

fn stop_height(s: &[Surface], stop: usize, mut p: V, mut d: V) -> Option<f64> {
    let (mut z, mut n) = (0.0, 1.0);
    for (i, surf) in s.iter().enumerate() {
        if i == stop {
            if d[2].abs() < 1e-12 {
                return None;
            }
            return Some(p[1] + (z - p[2]) / d[2] * d[1]);
        }
        step(&mut p, &mut d, &mut n, z, surf, false)?;
        z += surf.t;
    }
    None
}

fn aim(s: &[Surface], stop: usize, px: &Paraxial, theta: f64) -> Option<(V, V)> {
    let d = [0.0, theta.sin(), theta.cos()];
    let start_z = -(px.ep_z.abs() + s.iter().map(|s| s.t).sum::<f64>() + 10.0);
    let seed = px.ep_z * theta.tan();
    let launch = |y: f64| y - (px.ep_z - start_z) * (d[1] / d[2]);
    let at = |y: f64| stop_height(s, stop, [0.0, launch(y), start_z], d);
    let reach = px.ep_radius.max(1.0) * 3.0;
    let crosses = |a: f64, b: f64| (a <= 0.0 && 0.0 <= b) || (b <= 0.0 && 0.0 <= a);
    let mut prev: Option<(f64, f64)> = None;
    let mut bracket = None;
    for i in 0..=96 {
        let y = seed - reach + 2.0 * reach * f64::from(i) / 96.0;
        let Some(f) = at(y) else {
            prev = None;
            continue;
        };
        if let Some((py, pf)) = prev {
            if crosses(pf, f) {
                bracket = Some((py, pf, y));
                break;
            }
        }
        prev = Some((y, f));
    }
    let (mut lo, mut flo, mut hi) = bracket?;
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        let fm = at(mid)?;
        if fm.abs() < 1e-12 * px.ep_radius.max(1.0) {
            lo = mid;
            hi = mid;
            break;
        }
        if crosses(flo, fm) {
            hi = mid;
        } else {
            lo = mid;
            flo = fm;
        }
    }
    Some(([0.0, launch(0.5 * (lo + hi)), start_z], d))
}

fn fit_k1_k2(curve: &[(f64, f64)], half_width: f64) -> (f64, f64) {
    let (mut s11, mut s12, mut s22, mut sy1, mut sy2) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(ideal, real) in curve {
        if ideal.abs() < 1e-9 {
            continue;
        }
        let r2 = (ideal / half_width).powi(2);
        let (x1, x2, y) = (r2, r2 * r2, real / ideal - 1.0);
        s11 += x1 * x1;
        s12 += x1 * x2;
        s22 += x2 * x2;
        sy1 += y * x1;
        sy2 += y * x2;
    }
    let det = s11 * s22 - s12 * s12;
    if det.abs() < 1e-30 {
        return (0.0, 0.0);
    }
    ((sy1 * s22 - sy2 * s12) / det, (sy2 * s11 - sy1 * s12) / det)
}

fn illumination(s: &[Surface], stop: usize, px: &Paraxial, half_diag: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = (0..=ILLUMINATION_FIELDS)
        .map(|i| {
            let h = half_diag * i as f64 / ILLUMINATION_FIELDS as f64;
            let Some((o, d)) = aim(s, stop, px, (h / px.efl).atan()) else {
                return (h, if i == 0 { 1.0 } else { 0.0 });
            };
            let (mut total, mut passed) = (0_u32, 0_u32);
            for a in 0..ILLUMINATION_RINGS {
                let frac = ((a as f64 + 0.5) / ILLUMINATION_RINGS as f64).sqrt();
                let spokes = ((8.0 * frac + 4.0) as u32).max(4);
                for b in 0..spokes {
                    let phi = std::f64::consts::TAU * f64::from(b) / f64::from(spokes);
                    let r = px.ep_radius * frac;
                    let start = [o[0] + r * phi.cos(), o[1] + r * phi.sin(), o[2]];
                    total += 1;
                    passed += u32::from(trace(s, start, d, true, px.image_z).is_some());
                }
            }
            (h, f64::from(passed) / f64::from(total.max(1)))
        })
        .collect();
    if let Some(&(_, base)) = out.first().filter(|(_, b)| *b > 1e-6) {
        for (_, v) in &mut out {
            *v /= base;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_bundled_lens_gives_a_finite_profile() {
        for lens in &crate::fx::lens_library::LENS_LIBRARY {
            let profile = super::from_prescription(lens.text);
            assert!(
                profile.is_some_and(|p| p.at(50.0).is_some()),
                "{}",
                lens.name
            );
        }
        assert_eq!(super::presets().len(), 30);
        for p in super::presets() {
            for focal in [10.0, 50.0, 60.0, 400.0] {
                let look = p.at(focal);
                assert!(look.is_some(), "{}", p.name);
                let Some(look) = look else { continue };
                let iris = look
                    .iris
                    .map_or([0.0; 4], |i| [i.blades, i.roundness, i.rotation, i.wear]);
                assert!(
                    [
                        look.k1,
                        look.k2,
                        look.k3,
                        look.falloff,
                        look.fringe,
                        look.spherical
                    ]
                    .iter()
                    .chain(&iris)
                    .all(|v| v.is_finite()),
                    "{}",
                    p.name
                );
            }
        }
    }
}
