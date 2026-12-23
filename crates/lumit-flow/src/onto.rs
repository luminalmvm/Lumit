use crate::{FlowField, Gray};

const SAME: f32 = 0.5;
const LUMA_SIGMA2: f32 = 0.0025;

type Planes = (Vec<f32>, Vec<f32>, Vec<f32>);

pub fn field_onto(f: &FlowField, conf: &[f32], luma: &Gray, guide: &Gray) -> Planes {
    let (w, h) = (guide.w, guide.h);
    if (f.w, f.h) == (w, h) {
        return (f.u.clone(), f.v.clone(), conf.to_vec());
    }
    if (luma.w, luma.h) != (f.w, f.h) || conf.len() != f.u.len() {
        return crate::field_to_size(f, conf, w, h);
    }
    let within = |x: i32, y: i32| {
        let at = |v: i32, n: usize| v.clamp(0, n as i32 - 1) as usize;
        at(y, f.h) * f.w + at(x, f.w)
    };
    let field = |i: usize| [f.u[i], f.v[i], conf[i]];
    let ratio = (f.w as f32 / w as f32, f.h as f32 / h as f32);
    let scale = w as f32 / f.w as f32;
    let mut out = vec![[0f32; 3]; w * h];
    crate::rows::rows(&mut out, w, |y, row| {
        let cy = ((y as f32 + 0.5) * ratio.1 - 0.5).clamp(0.0, (f.h - 1) as f32);
        for (x, to) in row.iter_mut().enumerate() {
            let cx = ((x as f32 + 0.5) * ratio.0 - 0.5).clamp(0.0, (f.w - 1) as f32);
            let (ax, ay) = (cx.floor() as i32, cy.floor() as i32);
            let (tx, ty) = (cx - ax as f32, cy - ay as f32);
            let near = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| field(within(ax + i, ay + j)));
            let [c00, c10, c01, c11] = near;
            let mut s = [0, 1, 2].map(|k| {
                (c00[k] * (1.0 - tx) + c10[k] * tx) * (1.0 - ty)
                    + (c01[k] * (1.0 - tx) + c11[k] * tx) * ty
            });
            let spread = |k: usize| {
                let (low, high) = near
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c[k]), h.max(c[k])));
                high - low
            };
            if spread(0).max(spread(1)) > SAME {
                let own = guide.data[y * w + x];
                let around: [_; 16] = std::array::from_fn(|n| {
                    let (qx, qy) = (ax + n as i32 % 4 - 1, ay + n as i32 / 4 - 1);
                    let i = within(qx, qy);
                    let away = |q: i32, c: f32| (1.0 - (q as f32 - c).abs() / 2.0).max(0.0);
                    let d = luma.data[i] - own;
                    let weight = away(qx, cx) * away(qy, cy) * (-(d * d) / LUMA_SIGMA2).exp();
                    (field(i), weight)
                });
                let mut most = 1e-6;
                for (lead, _) in &around {
                    let (mut sum, mut total) = ([0f32; 3], 0f32);
                    for (c, weight) in &around {
                        let (du, dv) = (c[0] - lead[0], c[1] - lead[1]);
                        let wgt = weight * (-(du * du + dv * dv)).exp();
                        for (s, c) in sum.iter_mut().zip(c) {
                            *s += c * wgt;
                        }
                        total += wgt;
                    }
                    if total > most {
                        most = total;
                        s = sum.map(|s| s / total);
                    }
                }
            }
            *to = [s[0] * scale, s[1] * scale, s[2].clamp(0.0, 1.0)];
        }
    });
    let plane = |k: usize| out.iter().map(|s| s[k]).collect();
    (plane(0), plane(1), plane(2))
}
