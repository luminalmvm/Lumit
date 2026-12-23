use super::GlowOctaveOp;
use crate::fx::{work_texture_as, FxEngine};
use crate::GpuContext;
use std::sync::{Mutex, PoisonError};

const REACH: usize = 16;
const TERMS: usize = 5;
const TILE: u32 = 64;
const BAND: u32 = 224;

pub(super) const WORTH_IT: i32 = 7;

type Taps = [[f32; 8]; REACH + 1];
type Split = (Taps, [f32; 8]);

const KEPT: usize = 64;
static SPLITS: Mutex<Vec<([u32; 2], Split)>> = Mutex::new(Vec::new());

fn split(lambda: f32, reach: f32) -> Split {
    let name = [lambda, reach].map(f32::to_bits);
    let splits = || SPLITS.lock().unwrap_or_else(PoisonError::into_inner);
    let held = splits().iter().find(|(n, _)| *n == name).map(|(_, s)| *s);
    held.unwrap_or_else(|| {
        let made = separable(lambda, reach);
        let mut kept = splits();
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((name, made));
        made
    })
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    taps: Taps,
    scale: [f32; 8],
    from_row: i32,
    rows: i32,
    reach: i32,
    spare: i32,
}

fn separable(lambda: f32, reach: f32) -> Split {
    let fold = |i: usize| {
        if i == 0 {
            1.0
        } else {
            std::f64::consts::SQRT_2
        }
    };
    let mut left = [[0.0f64; REACH + 1]; REACH + 1];
    let mut total = 0.0;
    for (i, row) in left.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            let r = ((i * i + j * j) as f64).sqrt();
            let q = r / f64::from(reach);
            if q < 1.0 {
                let s = (q * 3.0 - 2.0).clamp(0.0, 1.0);
                let wt = (-r / f64::from(lambda)).exp() * (1.0 - s * s * (3.0 - 2.0 * s));
                *v = wt * fold(i) * fold(j);
                total += *v * fold(i) * fold(j);
            }
        }
    }
    let mut taps = [[0.0f32; 8]; REACH + 1];
    let mut scale = [0.0f32; 8];
    for term in 0..TERMS {
        let mut v: [f64; REACH + 1] = std::array::from_fn(|i| 1.0 / (1 + i + term) as f64);
        let mut size = 0.0;
        for _ in 0..24 {
            let next = left.map(|row| row.iter().zip(&v).map(|(a, b)| a * b).sum::<f64>());
            let length = next.iter().map(|x| x * x).sum::<f64>().sqrt();
            if length < total * 1e-12 {
                size = 0.0;
                break;
            }
            size = next.iter().zip(&v).map(|(a, b)| a * b).sum::<f64>()
                / v.iter().map(|x| x * x).sum::<f64>();
            v = next.map(|x| x / length);
        }
        if size == 0.0 {
            break;
        }
        for (row, a) in left.iter_mut().zip(v) {
            for (cell, b) in row.iter_mut().zip(v) {
                *cell -= size * a * b;
            }
        }
        let spread: f64 = v.iter().enumerate().map(|(i, x)| x.abs() * fold(i)).sum();
        for (i, tap) in taps.iter_mut().enumerate() {
            tap[term] = (v[i] / fold(i) / spread) as f32;
        }
        scale[term] = (size * spread * spread / total) as f32;
    }
    (taps, scale)
}

impl FxEngine {
    pub(super) fn glow_round(
        &self,
        ctx: &GpuContext,
        coarse: &wgpu::Texture,
        out: &wgpu::Texture,
        o: &GlowOctaveOp,
    ) {
        let fx = self.sampled(ctx);
        let (w, h) = (out.width(), out.height());
        let rows = BAND.min(h);
        let read = rows + 2 * REACH as u32;
        let terms = work_texture_as(ctx, w, read * TERMS as u32, fx.aside, "fx-glow-terms");
        let (taps, scale) = split(o.lambda, o.reach);
        for from in (0..h).step_by(rows as usize) {
            let p = Params {
                taps,
                scale: scale.map(|s| s * o.weight),
                from_row: from as i32,
                rows: rows as i32,
                reach: o.taps.clamp(0, REACH as i32),
                spare: 0,
            };
            let p = bytemuck::bytes_of(&p);
            let groups = [w.div_ceil(TILE), read];
            fx.run_over(ctx, &fx.round_across, [coarse; 4], &terms, p, groups);
            let groups = [w, rows.div_ceil(TILE)];
            fx.run_over(ctx, &fx.round_down, [&terms; 4], out, p, groups);
        }
        ctx.recycle(terms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_terms_add_up_to_the_round_exponential() {
        let whole = [0.1f32, 0.285, 0.57, 0.95, 1.0].map(|l| (l, 16.0 * l));
        let short = [0.7f32, 1.0].map(|l| (l, 6.0 * l));
        for (lambda, reach) in whole.into_iter().chain(short) {
            let (taps, scale) = separable(lambda, reach);
            let at = |i: i32, j: i32| -> f64 {
                (0..TERMS)
                    .map(|k| {
                        let tap = |n: i32| f64::from(taps[n.unsigned_abs() as usize][k]);
                        tap(i) * tap(j) * f64::from(scale[k])
                    })
                    .sum()
            };
            let round = |i: i32, j: i32| -> f64 {
                let r = f64::from(i * i + j * j).sqrt();
                let q = r / f64::from(reach);
                let s = (q * 3.0 - 2.0).clamp(0.0, 1.0);
                if q < 1.0 {
                    (-r / f64::from(lambda)).exp() * (1.0 - s * s * (3.0 - 2.0 * s))
                } else {
                    0.0
                }
            };
            let every = || (-16..=16).flat_map(|i| (-16..=16).map(move |j| (i, j)));
            let total: f64 = every().map(|(i, j)| round(i, j)).sum();
            let off: f64 = every()
                .map(|(i, j)| (at(i, j) - round(i, j) / total).abs())
                .sum();
            assert!(off < 1e-4, "decay {lambda}: off by {off}");
        }
    }
}
