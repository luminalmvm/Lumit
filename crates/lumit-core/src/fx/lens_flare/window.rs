use super::shape::SHAPE_SIDE;

pub const PROBE_SIDE: u32 = 64;
pub const LOOK_SIDE: u32 = 32;

pub fn ghost_grid(base: u32) -> u32 {
    (base.saturating_mul(3).div_ceil(2).div_ceil(8) * 8).clamp(16, 512)
}

pub fn target_px(base: u32, w: u32, h: u32) -> f32 {
    0.58 * (w as f32).hypot(h as f32) / base.max(8) as f32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PupilWindow {
    pub origin: [f32; 2],
    pub step: [f32; 2],
    pub side: u32,
    pub cells: [u32; 2],
    pub shear: [[f32; 2]; 2],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Probe {
    pub(crate) at: [f32; 2],
    pub(crate) fill: f32,
    pub(crate) reach: [f32; 3],
}

impl PupilWindow {
    pub fn full(side: u32) -> Self {
        let side = side.max(2);
        let step = 2.0 / (side - 1) as f32;
        Self {
            origin: [-1.0 - 0.5 * step; 2],
            step: [step; 2],
            side,
            cells: [1; 2],
            shear: [[0.0; 2]; 2],
        }
    }

    pub fn rays(&self) -> [usize; 2] {
        self.cells.map(|n| (self.side / n.max(1)) as usize)
    }

    pub fn at(&self, i: usize, j: usize, at: [f32; 2]) -> (f32, f32) {
        let rays = self.rays();
        let (a, b) = (i / rays[0], j / rays[1]);
        let lead = [8 + 5 * a + 2 * b, 8 + 14 * a + 5 * b].map(|k| (k % 16) as f32 / 16.0);
        let slid = slide(self.shear, at);
        (
            self.origin[0] + ((i % rays[0]) as f32 + lead[0]) * self.step[0] + slid[0],
            self.origin[1] + ((j % rays[1]) as f32 + lead[1]) * self.step[1] + slid[1],
        )
    }

    pub fn cap_share(&self) -> f32 {
        let rays = self.rays().map(|n| n as f32);
        let cells = (self.cells[0] * self.cells[1]) as f32;
        (rays[0] * rays[1] / 256.0).min(1.0) / cells
    }

    pub fn spacing(&self) -> f32 {
        self.step[0].max(self.step[1])
    }
}

pub(crate) fn slide(shear: [[f32; 2]; 2], at: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|k| shear[0][k] * at[0] + shear[1][k] * at[1])
}

pub const NEAR_FILL: f32 = 4.0;
pub const NEAR_SPREAD: f32 = 3.0;

pub const SOFT_GROW: f32 = 2.0;

pub const CELL_GAPS: f32 = 8.0;
pub const CELL_PX: f32 = 2.0;
pub const EDGE_RAYS: f32 = 1.0;

pub fn least_side(cells: u32) -> u32 {
    ((6 * cells).div_ceil(16) * 16).max(16 * cells.min(2))
}

pub fn cells_for(light: f32, pupil: f32, side: u32, grid: u32) -> u32 {
    let want = light * side as f32 / pupil.max(1e-3);
    let mut n = 1;
    while n < SHAPE_SIDE as u32
        && least_side(2 * n) <= grid
        && light > CELL_PX * n as f32
        && (want > CELL_GAPS * (n * n) as f32 || 2.0 * light > pupil * n as f32)
    {
        n *= 2;
    }
    n
}

pub(crate) fn ghost_window(
    land: impl Fn(f32, f32) -> Option<[f32; 2]> + Sync,
    raster: (u32, u32),
    target: f32,
    grid: u32,
) -> Option<PupilWindow> {
    use rayon::prelude::*;
    let n = PROBE_SIDE as usize;
    let step = 2.0 / (PROBE_SIDE - 1) as f32;
    let lim = 1.0 + step;
    let margin = 2.0 * target;
    let size = [raster.0 as f32, raster.1 as f32];
    let seen: Vec<Option<[f32; 2]>> = (0..n * n)
        .into_par_iter()
        .map(|idx| {
            let (i, j) = (idx % n, idx / n);
            let (u, v) = (i as f32 * step - 1.0, j as f32 * step - 1.0);
            if u * u + v * v > lim * lim {
                return None;
            }
            land(u, v).filter(|px| (0..2).all(|k| px[k] >= -margin && px[k] <= size[k] + margin))
        })
        .collect();
    let (mut lo, mut hi) = ([n; 2], [0usize; 2]);
    let (mut land_lo, mut land_hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (idx, px) in seen.iter().enumerate() {
        let Some(px) = px else { continue };
        let cell = [idx % n, idx / n];
        for k in 0..2 {
            let at = px[k].clamp(0.0, size[k]).floor();
            lo[k] = lo[k].min(cell[k]);
            hi[k] = hi[k].max(cell[k]);
            land_lo[k] = land_lo[k].min(at);
            land_hi[k] = land_hi[k].max(at);
        }
    }
    if lo[0] == n {
        return None;
    }
    let cells = [(hi[0] - lo[0] + 2) as f32, (hi[1] - lo[1] + 2) as f32];
    let widest = cells[0].max(cells[1]);
    let across = (land_hi[0] - land_lo[0]).max(land_hi[1] - land_lo[1]);
    let stretch = widest / (widest - 2.0).max(1.0);
    let want = (across * stretch / target).min((grid - 1) as f32).ceil() as u32 + 1;
    let side = (want.div_ceil(8) * 8).clamp(16, grid.max(16));
    let steps = cells.map(|c| c * step / (side - 1) as f32);
    Some(PupilWindow {
        origin: [0, 1].map(|k| (lo[k] as f32 - 1.0) * step - 1.0 - 0.5 * steps[k]),
        step: steps,
        side,
        cells: [1; 2],
        shear: [[0.0; 2]; 2],
    })
}

fn probe_at(idx: usize) -> [f32; 2] {
    [3_242_174_889_u32, 2_447_445_413]
        .map(|k| (idx as u32 + 1).wrapping_mul(k) as f32 / 2_147_483_648.0 - 1.0)
}

pub(crate) fn soft_window(
    land: impl Fn([f32; 2], [f32; 2], [[f32; 2]; 2]) -> Option<Probe> + Sync,
    raster: (u32, u32),
    target: f32,
    grid: u32,
) -> Option<PupilWindow> {
    use rayon::prelude::*;
    let n = PROBE_SIDE as usize;
    let margin = 2.0 * target;
    let size = [raster.0 as f32, raster.1 as f32];
    let look = |n: usize, from: [f32; 2], step: [f32; 2], shear: [[f32; 2]; 2], first: usize| {
        (0..n * n)
            .into_par_iter()
            .filter_map(|idx| {
                let at = probe_at(first + idx);
                let w = [idx % n, idx / n];
                let w = [0, 1].map(|k| from[k] + w[k] as f32 * step[k]);
                let slid = slide(shear, at);
                let u = [0, 1].map(|k| w[k] + slid[k]);
                let lim = 1.0 + step[0].max(step[1]);
                if u[0] * u[0] + u[1] * u[1] > lim * lim {
                    return None;
                }
                land(u, at, shear).map(|p| (w, at, p))
            })
            .collect::<Vec<_>>()
    };
    let step = 2.0 / (PROBE_SIDE - 1) as f32;
    let seen = look(n, [-1.0; 2], [step; 2], [[0.0; 2]; 2], 0);
    let half = 0.5 * size[0].hypot(size[1]);
    let near = |p: &Probe| {
        let out = [0, 1].map(|k| (-p.at[k]).max(p.at[k] - size[k]).max(0.0) / half);
        let over = NEAR_FILL * (p.fill - 1.0).max(0.0);
        let e2 = out[0] * out[0] + out[1] * out[1] + over * over;
        let near = 1.0 / (1.0 + e2);
        if p.fill < 2.0 {
            near * near * near * near
        } else {
            0.0
        }
    };
    let mut sum = [0.0_f32; 14];
    for (u, s, p) in &seen {
        let w = near(p);
        let terms = [
            1.0,
            s[0],
            s[1],
            u[0],
            u[1],
            s[0] * s[0],
            s[0] * s[1],
            s[1] * s[1],
            s[0] * u[0],
            s[0] * u[1],
            s[1] * u[0],
            s[1] * u[1],
            u[0] * u[0],
            u[1] * u[1],
        ];
        for (sum, t) in sum.iter_mut().zip(terms) {
            *sum += w * t;
        }
    }
    if sum[0] <= 0.0 {
        return None;
    }
    let mean = sum.map(|v| v / sum[0]);
    let of = |both: usize, a: usize, b: usize| mean[both] - mean[a] * mean[b];
    let (xx, xy, yy) = (of(5, 1, 1) + 1e-3, of(6, 1, 2), of(7, 2, 2) + 1e-3);
    let det = xx * yy - xy * xy;
    let with = [[of(8, 1, 3), of(9, 1, 4)], [of(10, 2, 3), of(11, 2, 4)]];
    let shear = [
        [0, 1].map(|k| (with[0][k] * yy - with[1][k] * xy) / det),
        [0, 1].map(|k| (with[1][k] * xx - with[0][k] * xy) / det),
    ];
    let step = [0, 1].map(|k| {
        let left = of(12 + k, 3 + k, 3 + k) - shear[0][k] * with[0][k] - shear[1][k] * with[1][k];
        2.0 * (NEAR_SPREAD * left.max(0.0).sqrt() + 2.0 * step) / (LOOK_SIDE - 1) as f32
    });
    let slid = slide(shear, [mean[1], mean[2]]);
    let from = [0, 1].map(|k| mean[3 + k] - slid[k] - 0.5 * step[k] * (LOOK_SIDE - 1) as f32);
    let mut seen = look(LOOK_SIDE as usize, from, step, shear, n * n);
    seen.retain(|(_, _, p)| p.fill < 1.0);
    let bounds = |seen: &[([f32; 2], [f32; 2], Probe)]| {
        let none = ([f32::MAX; 2], [f32::MIN; 2]);
        let (lo, hi) = seen.iter().fold(none, |(lo, hi), (w, ..)| {
            (
                [0, 1].map(|k| lo[k].min(w[k])),
                [0, 1].map(|k| hi[k].max(w[k])),
            )
        });
        (
            [0, 1].map(|k| lo[k] - step[k]),
            [0, 1].map(|k| hi[k] + step[k]),
        )
    };
    let (open_lo, open_hi) = bounds(&seen);
    seen.retain(|(_, _, p)| (0..2).all(|k| p.at[k] >= -margin && p.at[k] <= size[k] + margin));
    if seen.is_empty() {
        return None;
    }
    let (lo, hi) = bounds(&seen);
    let wide = [0, 1].map(|k| hi[k] - lo[k]);
    let middle = |k: usize| {
        (seen
            .iter()
            .map(|(_, _, p)| p.reach[k].max(1e-3).ln())
            .sum::<f32>()
            / seen.len() as f32)
            .exp()
    };
    let light = [0, 1].map(|k| 2.0 * middle(k));
    let pupil = middle(2) * wide[0].max(wide[1]);
    let grow = (light[0].max(light[1]) / target)
        .clamp(1.0, SOFT_GROW * SOFT_GROW)
        .sqrt();
    let want = (pupil * grow / target).clamp(1.0, grid as f32) as u32;
    let side = (want.div_ceil(16) * 16).clamp(16, grid.max(16));
    let cells = light.map(|l| cells_for(l, pupil, side, grid));
    let side = side.max(least_side(cells[0].max(cells[1])));
    let span = [0, 1].map(|k| {
        let rays = side as f32 / cells[k] as f32;
        let between = pupil / rays;
        let pad = EDGE_RAYS * (light[k] / cells[k] as f32).hypot(between) / between;
        let reach = (pad - EDGE_RAYS) * wide[k] / (rays - 2.0 * pad).max(0.5 * rays);
        let from = (lo[k] - reach).max(open_lo[k]);
        let to = (hi[k] + reach).min(open_hi[k]);
        let step = (to - from) / (rays - 2.0 * EDGE_RAYS);
        [from - EDGE_RAYS * step, step]
    });
    Some(PupilWindow {
        origin: span.map(|s| s[0]),
        step: span.map(|s| s[1]),
        side,
        cells,
        shear,
    })
}
