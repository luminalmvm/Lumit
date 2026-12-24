use std::f32::consts::PI;

pub const AUTHORED_FSTOP: f32 = 2.8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    pub natural: f32,
    pub falloff: f32,
    pub aspect: f32,
    pub clip: f32,
    pub reach: f32,
    pub plateau: f32,
}

pub fn clip_at_fstop(clip: f32, fstop: f32) -> f32 {
    if fstop <= 0.0 {
        return clip;
    }
    clip * (AUTHORED_FSTOP / fstop).clamp(0.0, 2.5)
}

pub fn pupil(r: f32, reach: f32, plateau: f32) -> f32 {
    if reach <= 0.0 {
        return 1.0;
    }
    let big = 1.0 + plateau.max(0.0);
    let s = (1.0 + big) * reach * r;
    if s <= big - 1.0 || s < 1e-6 {
        return 1.0;
    }
    if s >= big + 1.0 {
        return 0.0;
    }
    let a1 = ((s * s + 1.0 - big * big) / (2.0 * s)).clamp(-1.0, 1.0);
    let a2 = ((s * s + big * big - 1.0) / (2.0 * s * big)).clamp(-1.0, 1.0);
    let tri = ((-s + 1.0 + big) * (s + 1.0 - big) * (s - 1.0 + big) * (s + 1.0 + big))
        .max(0.0)
        .sqrt();
    let area = a1.acos() + big * big * a2.acos() - 0.5 * tri;
    (area / PI).clamp(0.0, 1.0)
}

impl Lens {
    pub fn factor(&self, nx: f32, ny: f32) -> f32 {
        let ya = ny * self.aspect;
        let r2 = nx * nx + ya * ya;
        let fr2 = self.falloff * self.falloff * r2;
        let v = 1.0 / ((1.0 + fr2) * (1.0 + fr2));
        let mut factor = 1.0 + self.natural * (v - 1.0);
        if self.clip > 0.0 {
            factor *= 1.0 - self.clip * (1.0 - pupil(r2.sqrt(), self.reach, self.plateau));
        }
        factor.clamp(0.0, 1.0)
    }
}

pub fn apply_cpu(rgba: &mut [f32], w: u32, h: u32, lens: &Lens, mix: f32) {
    apply_cpu_in(rgba, w, [0.0, 0.0, w as f32, h as f32], lens, mix);
}

pub fn apply_cpu_in(rgba: &mut [f32], w: u32, frame: [f32; 4], lens: &Lens, mix: f32) {
    let [fx, fy, fw, fh] = frame;
    let norm = fw * 0.5;
    if norm <= 0.0 {
        return;
    }
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let x = (i % w as usize) as f32;
        let y = (i / w as usize) as f32;
        let keep = lens.factor(
            (x + 0.5 - (fx + fw * 0.5)) / norm,
            (y + 0.5 - (fy + fh * 0.5)) / norm,
        );
        for c in &mut px[..3] {
            *c = *c * (1.0 - mix) + *c * keep * mix;
        }
    }
}
