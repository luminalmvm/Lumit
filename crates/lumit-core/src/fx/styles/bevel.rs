use crate::fx::cpu::blur_gaussian;

pub const BEVEL_MAX_PX: f32 = 256.0;
const NONE: f32 = 1000.0;
const CLEAR: f32 = 0.004;
const SOLID: f32 = 0.996;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BevelParams {
    pub light: [f32; 3],
    pub gain: f32,
    pub highlight: [f32; 4],
    pub shadow: [f32; 4],
    pub reach: i32,
    pub ramp: f32,
    pub bias: f32,
    pub height_blur_px: f32,
    pub chisel: bool,
    pub pillow: bool,
    pub inside: bool,
    pub outside: bool,
    pub softness_px: f32,
    pub mix: f32,
}

fn to_edge(alpha: &impl Fn(i32, i32) -> f32, [x, y]: [i32; 2], [dx, dy]: [i32; 2]) -> f32 {
    let (qx, qy) = (x + dx, y + dy);
    let a = alpha(qx, qy);
    let at = |ox: i32, oy: i32| alpha(qx + ox, qy + oy);
    let gx = at(1, -1) + 2.0 * at(1, 0) + at(1, 1) - at(-1, -1) - 2.0 * at(-1, 0) - at(-1, 1);
    let gy = at(-1, 1) + 2.0 * at(0, 1) + at(1, 1) - at(-1, -1) - 2.0 * at(0, -1) - at(1, -1);
    let len = (gx * gx + gy * gy).sqrt();
    let (dx, dy) = (dx as f32, dy as f32);
    if len < 1e-3 {
        return ((dx * dx + dy * dy).sqrt() - (a - 0.5).abs()).abs();
    }
    let (nx, ny) = (gx / len, gy / len);
    let (long, short) = (nx.abs().max(ny.abs()), nx.abs().min(ny.abs()));
    let corner = 0.5 * short / long;
    let edge = if a < corner {
        0.5 * (long + short) - (2.0 * long * short * a).sqrt()
    } else if a <= 1.0 - corner {
        (0.5 - a) * long
    } else {
        -0.5 * (long + short) + (2.0 * long * short * (1.0 - a)).sqrt()
    };
    let across = -dx * nx - dy * ny - edge;
    let along = ((dx * ny - dy * nx).abs() - 0.7).max(0.0);
    (across * across + along * along).sqrt()
}

fn nearest(alpha: &[f32], w: i32, h: i32, reach: i32) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(alpha.len());
    for y in 0..h {
        for x in 0..w {
            let mut best = [NONE, 0.0, NONE, 0.0];
            let mut least = [NONE; 2];
            for k in -reach..=reach {
                let at = x + k;
                let a = if at < 0 || at >= w {
                    0.0
                } else {
                    alpha[(y * w + at) as usize]
                };
                let (off, far) = (k as f32, k.abs() as f32);
                if a < SOLID && far + a - 0.5 < least[0] {
                    least[0] = far + a - 0.5;
                    best[0] = off;
                    best[1] = a;
                }
                if a > CLEAR && far + 0.5 - a < least[1] {
                    least[1] = far + 0.5 - a;
                    best[2] = off;
                    best[3] = a;
                }
            }
            out.push(best);
        }
    }
    out
}

fn ramp(alpha: &[f32], w: i32, h: i32, p: &BevelParams) -> Vec<f32> {
    let near = nearest(alpha, w, h, p.reach);
    let alpha_at = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= w || y >= h {
            0.0
        } else {
            alpha[(y * w + x) as usize]
        }
    };
    let mut out = Vec::with_capacity(alpha.len() * 4);
    for y in 0..h {
        for x in 0..w {
            let inside = alpha[(y * w + x) as usize] >= 0.5;
            let mut least = NONE;
            let mut to = None;
            for k in -p.reach..=p.reach {
                let at = y + k;
                let n = if at < 0 || at >= h {
                    [0.0, 0.0, NONE, 0.0]
                } else {
                    near[(at * w + x) as usize]
                };
                let (off, past) = if inside {
                    (n[0], n[1] - 0.5)
                } else {
                    (n[2], 0.5 - n[3])
                };
                let far = (off * off + (k * k) as f32).sqrt() + past;
                if off < NONE && far < least {
                    least = far;
                    to = Some([off as i32, k]);
                }
            }
            let far = to.map_or(NONE, |to| to_edge(&alpha_at, [x, y], to));
            let d = if inside { far } else { -far };
            out.extend([(p.bias + d * p.ramp).clamp(0.0, 1.0); 4]);
        }
    }
    out
}

fn shade(height: &[f32], alpha: &[f32], w: i32, h: i32, p: &BevelParams) -> Vec<f32> {
    let at =
        |x: i32, y: i32| height[((y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) * 4 + 3) as usize];
    let mut out = Vec::with_capacity(height.len());
    for y in 0..h {
        for x in 0..w {
            let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x - 1, y)
                - at(x - 1, y + 1))
                / 8.0;
            let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x, y - 1)
                - at(x + 1, y - 1))
                / 8.0;
            let gain = if p.pillow {
                p.gain * (2.0 * alpha[(y * w + x) as usize] - 1.0)
            } else {
                p.gain
            };
            let (nx, ny) = (-gx * gain, -gy * gain);
            let [lx, ly, lz] = p.light;
            let lit = (nx * lx + ny * ly + lz) / (nx * nx + ny * ny + 1.0).sqrt() - lz;
            let bright = (lit / (1.0 - lz).max(1e-3)).clamp(0.0, 1.0) * p.highlight[3];
            let dark = (-lit).clamp(0.0, 1.0) * p.shadow[3];
            for c in 0..3 {
                out.push(p.highlight[c] * bright + p.shadow[c] * dark);
            }
            out.push(bright + dark);
        }
    }
    out
}

pub fn bevel_emboss(rgba: &mut [f32], w: u32, h: u32, p: &BevelParams) {
    let (wi, hi) = (w as i32, h as i32);
    let alpha: Vec<f32> = rgba.chunks_exact(4).map(|q| q[3]).collect();
    let (mut height, edge) = if p.chisel {
        (ramp(&alpha, wi, hi, p), 1)
    } else {
        (rgba.to_vec(), 0)
    };
    blur_gaussian(&mut height, w, h, p.height_blur_px, edge, 1.0);
    let mut paint = shade(&height, &alpha, wi, hi, p);
    if p.softness_px > 0.0 {
        blur_gaussian(&mut paint, w, h, p.softness_px, 1, 1.0);
    }
    let [inside, outside] = [p.inside, p.outside].map(|on| f32::from(u8::from(on)));
    for (px, k) in rgba.chunks_exact_mut(4).zip(paint.chunks_exact(4)) {
        let a = px[3];
        let spread = a * inside + (1.0 - a) * outside;
        for c in 0..3 {
            let over = px[c] * (1.0 - k[3] * inside) + k[c] * spread;
            px[c] = px[c] * (1.0 - p.mix) + over * p.mix;
        }
        let over = a + k[3] * (1.0 - a) * outside;
        px[3] = a * (1.0 - p.mix) + over * p.mix;
    }
}
