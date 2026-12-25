use crate::fx::{cpu, maths};

const TAPS: usize = maths::SPECTRAL_MAX_SAMPLES as usize;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fringe {
    pub amount_px: f32,
    pub taps: [[f32; 4]; TAPS],
    pub count: u32,
    pub falloff: f32,
    pub centre: f32,
    pub mix: f32,
}

pub fn classic(amount_px: f32, tints: [[f32; 3]; 3], mix: f32) -> Fringe {
    let mut taps = [[0.0; 4]; TAPS];
    for ((tap, tint), t) in taps.iter_mut().zip(tints).zip([-1.0, 0.0, 1.0]) {
        *tap = [tint[0], tint[1], tint[2], t];
    }
    plain(amount_px, taps, 3, mix)
}

pub fn spectral(amount_px: f32, samples: i32, tints: [[f32; 3]; 3], mix: f32) -> Fringe {
    let (taps, count) = maths::spectral_basis_uniform(samples, tints);
    plain(amount_px, taps, count, mix)
}

fn plain(amount_px: f32, taps: [[f32; 4]; TAPS], count: u32, mix: f32) -> Fringe {
    Fringe {
        amount_px,
        taps,
        count,
        falloff: 1.0,
        centre: 0.0,
        mix,
    }
}

impl Fringe {
    pub fn shaped(mut self, falloff: f32, centre: f32, red_bias: f32, blue_bias: f32) -> Fringe {
        for tap in &mut self.taps {
            tap[3] *= if tap[3] < 0.0 { red_bias } else { blue_bias };
        }
        Fringe {
            falloff,
            centre,
            ..self
        }
    }
}

pub fn field_scale(r: f32, falloff: f32, centre: f32) -> f32 {
    if falloff == 1.0 && centre == 0.0 {
        return 1.0;
    }
    if r <= centre {
        return 0.0;
    }
    ((r - centre) / (1.0 - centre)).powf(falloff) / r
}

pub fn apply_cpu(rgba: &mut [f32], w: u32, h: u32, f: &Fringe, matte: &[f32]) {
    let original = rgba.to_vec();
    let (fw, fh) = (w as f32, h as f32);
    let half = 0.5 * (fw * fw + fh * fh).sqrt();
    let k = f.amount_px / half;
    let (cx, cy) = (fw * 0.5, fh * 0.5);
    let taps = f.taps.get(..f.count as usize).unwrap_or(&f.taps);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let pos = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (pos.0 - cx, pos.1 - cy);
            let ks = k * field_scale((dx * dx + dy * dy).sqrt() / half, f.falloff, f.centre);
            let m = cpu::matte_strength(matte, i);
            let (ox, oy) = (dx * ks * m, dy * ks * m);
            let mut acc = [0.0f32; 3];
            for tap in taps {
                let s = cpu::bilinear(&original, w, h, pos.0 + tap[3] * ox, pos.1 + tap[3] * oy);
                for c in 0..3 {
                    acc[c] += tap[c] * s[c];
                }
            }
            let split = [acc[0], acc[1], acc[2], original[i + 3]];
            for c in 0..4 {
                rgba[i + c] = original[i + c] * (1.0 - f.mix) + split[c] * f.mix;
            }
        }
    }
}
