use crate::fx::{cpu, optics::vignette::AUTHORED_FSTOP};

pub const MAX_SAMPLES: usize = 48;
pub const HALVINGS: u32 = 7;
pub const BLUR_TILE: u32 = 8;
const EVERY_HALVING_IS_WHOLE: u32 = 1 << HALVINGS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seidel {
    pub spherical: f32,
    pub split: f32,
    pub coma: f32,
    pub astig_x: f32,
    pub astig_y: f32,
    pub field: f32,
    pub squeeze: f32,
    pub pupil: [[f32; 4]; MAX_SAMPLES],
    pub count: u32,
    pub mix: f32,
}

pub fn fstop_scales(fstop: f32) -> [f32; 3] {
    let n = AUTHORED_FSTOP / fstop.max(0.1);
    [
        (n * n * n).clamp(0.0, 8.0),
        (n * n).clamp(0.0, 5.0),
        n.clamp(0.0, 3.0),
    ]
}

pub fn pupil(samples: u32) -> ([[f32; 4]; MAX_SAMPLES], u32) {
    let m = samples.div_ceil(4).clamp(1, MAX_SAMPLES as u32 / 4);
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let mut out = [[0.0; 4]; MAX_SAMPLES];
    for (i, quad) in out.chunks_exact_mut(4).take(m as usize).enumerate() {
        let rho = ((i as f64 + 0.5) / f64::from(m)).sqrt();
        let phi = i as f64 * golden;
        let (x, y) = ((rho * phi.cos()) as f32, (rho * phi.sin()) as f32);
        let rr = (rho * rho) as f32;
        quad.copy_from_slice(&[
            [x, y, rr, 0.0],
            [-y, x, rr, 0.0],
            [-x, -y, rr, 0.0],
            [y, -x, rr, 0.0],
        ]);
    }
    (out, 4 * m)
}

impl Seidel {
    pub fn is_identity(&self) -> bool {
        self.mix == 0.0
            || [
                self.spherical,
                self.coma,
                self.astig_x,
                self.astig_y,
                self.field,
            ] == [0.0; 5]
    }

    pub fn taps_lie_apart(&self) -> bool {
        let spherical = 3.0 * self.spherical * (1.0 + self.split.abs());
        let bends = spherical + self.field + 2.0 * self.coma.abs();
        self.spread((bends + self.astig_x) * (bends + self.astig_y + 4.0 * self.coma.abs())) > 1.0
    }

    fn spread(&self, stretch: f32) -> f32 {
        stretch.abs() * self.squeeze * std::f32::consts::PI / self.count.max(1) as f32
    }

    fn halvings_to_match_tap_gap(
        &self,
        tap: [f32; 4],
        h: f32,
        u: (f32, f32),
        spherical: f32,
    ) -> f32 {
        let [px, py, rr, _] = tap;
        let a = py * u.0 - px * u.1;
        let b = px * u.0 + py * u.1;
        let k = 2.0 * self.coma * h;
        let xx = spherical * (rr + 2.0 * a * a) + (self.field + self.astig_x) * h * h - k * b;
        let yy = spherical * (rr + 2.0 * b * b) + (self.field + self.astig_y) * h * h - 3.0 * k * b;
        let xy = 2.0 * spherical * a * b - k * a;
        0.5 * self.spread(xx * yy - xy * xy).max(1.0).log2()
    }

    pub fn offset(&self, tap: [f32; 4], h: f32, u: (f32, f32), spherical: f32) -> (f32, f32) {
        let [px, py, rr, _] = tap;
        let a = py * u.0 - px * u.1;
        let b = px * u.0 + py * u.1;
        let hh = h * h;
        let dx = (self.field + self.astig_x) * hh * a - 2.0 * self.coma * h * a * b;
        let dy = (self.field + self.astig_y) * hh * b - self.coma * h * (3.0 * b * b + a * a);
        (
            (spherical * rr * px + u.0 * dy - u.1 * dx) * self.squeeze,
            spherical * rr * py + u.1 * dy + u.0 * dx,
        )
    }
}

struct Copies(Vec<(Vec<f32>, u32, u32)>);

impl Copies {
    fn new(rgba: &[f32], w: u32, h: u32, halved: bool) -> Self {
        let mut all = vec![(rgba.to_vec(), w, h)];
        let [pw, ph] = [w, h].map(|n| n.next_multiple_of(EVERY_HALVING_IS_WHOLE));
        for k in 1..=HALVINGS {
            let (tw, th) = (pw >> k, ph >> k);
            let Some((from, fw, fh)) = all.last().filter(|_| halved && tw.max(th) >= 4) else {
                break;
            };
            let mut to = Vec::with_capacity((tw * th * 4) as usize);
            for y in 0..th {
                for x in 0..tw {
                    for c in 0..4 {
                        let at = |dx: u32, dy: u32| {
                            let (sx, sy) = ((2 * x + dx).min(fw - 1), (2 * y + dy).min(fh - 1));
                            from[((sy * fw + sx) * 4 + c) as usize]
                        };
                        to.push(0.25 * (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)));
                    }
                }
            }
            all.push((to, tw, th));
        }
        Self(all)
    }

    fn read(&self, x: f32, y: f32, blur: f32) -> [f32; 4] {
        let level = blur as usize;
        let at = |level: usize| {
            let (rgba, w, h) = &self.0[level.min(self.0.len() - 1)];
            let texel = (1u32 << level.min(self.0.len() - 1)) as f32;
            cpu::bilinear(rgba, *w, *h, x / texel, y / texel)
        };
        let one_copy_near_whole = (2.0 * blur.fract() - 0.5).clamp(0.0, 1.0);
        let (near, far, t) = (at(level), at(level + 1), one_copy_near_whole);
        std::array::from_fn(|c| near[c] * (1.0 - t) + far[c] * t)
    }
}

pub fn apply_cpu(rgba: &mut [f32], w: u32, h: u32, s: &Seidel) {
    if s.is_identity() {
        return;
    }
    let copies = Copies::new(rgba, w, h, s.taps_lie_apart());
    let original = &copies.0[0].0;
    let (fw, fh) = (w as f32, h as f32);
    let half = 0.5 * (fw * fw + fh * fh).sqrt();
    let pupil = s.pupil.get(..s.count as usize).unwrap_or(&s.pupil);
    let n = pupil.len().max(1) as f32;
    let channels = [-1.0f32, 0.0, 1.0].map(|k| s.spherical * (1.0 + s.split * k));
    let place = |x: f32, y: f32| {
        let (dx, dy) = (x - fw * 0.5, y - fh * 0.5);
        let r = (dx * dx + dy * dy).sqrt();
        if r > 0.0 {
            (r / half, (dx / r, dy / r))
        } else {
            (0.0, (0.0, 1.0))
        }
    };
    let middle_of_tile = |x: u32| (x / BLUR_TILE * BLUR_TILE + BLUR_TILE / 2) as f32;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let pos = (x as f32 + 0.5, y as f32 + 0.5);
            let (height, u) = place(pos.0, pos.1);
            let (tile_height, tile_u) = place(middle_of_tile(x), middle_of_tile(y));
            let mut acc = [0.0f32; 4];
            for &tap in pupil {
                if s.split == 0.0 {
                    let (ox, oy) = s.offset(tap, height, u, s.spherical);
                    let blur = s.halvings_to_match_tap_gap(tap, tile_height, tile_u, s.spherical);
                    let c = copies.read(pos.0 - ox, pos.1 - oy, blur);
                    for k in 0..4 {
                        acc[k] += c[k];
                    }
                } else {
                    for (k, sph) in channels.iter().enumerate() {
                        let (ox, oy) = s.offset(tap, height, u, *sph);
                        let blur = s.halvings_to_match_tap_gap(tap, tile_height, tile_u, *sph);
                        let c = copies.read(pos.0 - ox, pos.1 - oy, blur);
                        acc[k] += c[k];
                        if k == 1 {
                            acc[3] += c[3];
                        }
                    }
                }
            }
            for k in 0..4 {
                rgba[i + k] = original[i + k] * (1.0 - s.mix) + acc[k] / n * s.mix;
            }
        }
    }
}
