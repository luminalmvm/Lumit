use crate::fx::{cpu, optics::vignette::AUTHORED_FSTOP};

pub const MAX_SAMPLES: usize = 48;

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

pub fn apply_cpu(rgba: &mut [f32], w: u32, h: u32, s: &Seidel) {
    if s.is_identity() {
        return;
    }
    let original = rgba.to_vec();
    let (fw, fh) = (w as f32, h as f32);
    let half = 0.5 * (fw * fw + fh * fh).sqrt();
    let pupil = s.pupil.get(..s.count as usize).unwrap_or(&s.pupil);
    let n = pupil.len().max(1) as f32;
    let channels = [-1.0f32, 0.0, 1.0].map(|k| s.spherical * (1.0 + s.split * k));
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let pos = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (pos.0 - fw * 0.5, pos.1 - fh * 0.5);
            let r = (dx * dx + dy * dy).sqrt();
            let u = if r > 0.0 {
                (dx / r, dy / r)
            } else {
                (0.0, 1.0)
            };
            let height = r / half;
            let mut acc = [0.0f32; 4];
            for &tap in pupil {
                if s.split == 0.0 {
                    let (ox, oy) = s.offset(tap, height, u, s.spherical);
                    let c = cpu::bilinear(&original, w, h, pos.0 - ox, pos.1 - oy);
                    for k in 0..4 {
                        acc[k] += c[k];
                    }
                } else {
                    for (k, sph) in channels.iter().enumerate() {
                        let (ox, oy) = s.offset(tap, height, u, *sph);
                        let c = cpu::bilinear(&original, w, h, pos.0 - ox, pos.1 - oy);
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
