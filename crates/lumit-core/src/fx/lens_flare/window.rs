pub const PROBE_SIDE: u32 = 64;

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
}

impl PupilWindow {
    pub fn full(side: u32) -> Self {
        let side = side.max(2);
        Self {
            origin: [-1.0; 2],
            step: [2.0 / (side - 1) as f32; 2],
            side,
        }
    }

    pub fn at(&self, i: usize, j: usize) -> (f32, f32) {
        (
            self.origin[0] + i as f32 * self.step[0],
            self.origin[1] + j as f32 * self.step[1],
        )
    }

    pub fn spacing(&self) -> f32 {
        self.step[0].max(self.step[1])
    }
}

pub(crate) fn ghost_window(
    land: impl Fn(usize, usize, f32, f32) -> Option<[f32; 2]> + Sync,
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
            land(i, j, u, v)
                .filter(|px| (0..2).all(|k| px[k] >= -margin && px[k] <= size[k] + margin))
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
    let reach = (land_hi[0] - land_lo[0]).max(land_hi[1] - land_lo[1]);
    let stretch = widest / (widest - 2.0).max(1.0);
    let want = (reach * stretch / target).min((grid - 1) as f32).ceil() as u32 + 1;
    let side = (want.div_ceil(8) * 8).clamp(16, grid.max(16));
    Some(PupilWindow {
        origin: [
            (lo[0] as f32 - 1.0) * step - 1.0,
            (lo[1] as f32 - 1.0) * step - 1.0,
        ],
        step: [
            cells[0] * step / (side - 1) as f32,
            cells[1] * step / (side - 1) as f32,
        ],
        side,
    })
}
