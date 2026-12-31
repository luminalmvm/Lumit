use super::{rasterise, signed_distance, BezierPath};

const REACH: f32 = 8.0;
const FINER: f32 = 4.0;
const WIDEST: f32 = 1.0e6;

#[derive(Clone, Copy)]
pub(super) struct Raster {
    pub w: u32,
    pub h: u32,
    pub sx: f64,
    pub sy: f64,
}

pub(super) fn pad(path: &BezierPath, to: Raster, reach: f32) -> u32 {
    let mut over = f64::NEG_INFINITY;
    for v in &path.vertices {
        for (dx, dy) in [(0.0, 0.0), v.tan_in, v.tan_out] {
            let (x, y) = ((v.pos.0 + dx) * to.sx, (v.pos.1 + dy) * to.sy);
            for past in [-x, x - f64::from(to.w), -y, y - f64::from(to.h)] {
                over = over.max(past);
            }
        }
    }
    if over < 0.0 {
        return 0;
    }
    over.min(f64::from(reach.abs())).ceil() as u32 + 2
}

pub(super) fn padded(path: &BezierPath, to: Raster, pad: u32) -> (BezierPath, Raster) {
    let mut placed = path.clone();
    for v in &mut placed.vertices {
        v.pos.0 += f64::from(pad) / to.sx;
        v.pos.1 += f64::from(pad) / to.sy;
    }
    let (w, h) = (to.w + 2 * pad, to.h + 2 * pad);
    (placed, Raster { w, h, ..to })
}

pub(super) fn cropped<T: Copy>(wide: Vec<T>, to: Raster, pad: u32) -> Vec<T> {
    if pad == 0 {
        return wide;
    }
    let (w, pad) = (to.w as usize, pad as usize);
    if w == 0 {
        return Vec::new();
    }
    wide.chunks_exact(w + 2 * pad)
        .skip(pad)
        .take(to.h as usize)
        .flat_map(|row| row[pad..pad + w].iter().copied())
        .collect()
}

pub(super) fn grown(path: &BezierPath, to: Raster, by: f32) -> Vec<u8> {
    let pad = if by == 0.0 { 0 } else { pad(path, to, by) };
    let (path, wide) = padded(path, to, pad);
    let mut cov = rasterise(&path, wide.w, wide.h, wide.sx, wide.sy);
    expand(&mut cov, wide.w as usize, wide.h as usize, by);
    cropped(cov, to, pad)
}

fn expand(cov: &mut [u8], w: usize, h: usize, by: f32) {
    if by == 0.0 {
        return;
    }
    let dist = signed_distance(cov, w, h);
    for (o, d) in cov.iter_mut().zip(dist) {
        *o = (((0.5 + (d + by)).clamp(0.0, 1.0)) * 255.0).round() as u8;
    }
}

pub(super) fn even(path: &BezierPath, to: Raster, expansion: f32, width: f32) -> Vec<u8> {
    let Raster { w, h, sx, sy } = to;
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let radius = width.clamp(0.0, WIDEST) * 0.5;
    let step = (radius / REACH).ceil().max(1.0);
    let radius = radius / step;
    let finer = step.min(FINER);
    let mut pad = radius.ceil() as u32 + 2;
    if expansion != 0.0 {
        pad += (self::pad(path, to, expansion) as f32 / step).ceil() as u32;
    }
    let cells = |n: u32| (n as f32 / step).ceil() as u32 + 2 * pad;
    let (gw, gh) = (cells(w), cells(h));

    let k = f64::from(finer / step);
    let inset = f64::from(pad) * f64::from(step);
    let mut placed = path.clone();
    for v in &mut placed.vertices {
        v.pos.0 += inset / sx;
        v.pos.1 += inset / sy;
    }
    let n = finer as u32;
    let (fw, fh) = (gw * n, gh * n);
    let mut fine = rasterise(&placed, fw, fh, sx * k, sy * k);
    expand(
        &mut fine,
        fw as usize,
        fh as usize,
        expansion * finer / step,
    );
    let grid = shrink(&fine, gw as usize, gh as usize, n as usize);
    let soft = disc_average(&grid, gw as usize, gh as usize, radius);
    enlarge(&soft, gw as usize, pad as f32, step, w as usize, h as usize)
}

const RUNGS: [f32; 18] = [
    1.0, 4.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0, 1024.0, 2048.0, 4096.0, 8192.0, 16384.0,
    32768.0, 65536.0, 131_072.0, 524_288.0, WIDEST,
];

pub(super) fn varied(path: &BezierPath, to: Raster, expansion: f32, widths: &[f32]) -> Vec<u8> {
    let mut out = vec![0u8; widths.len()];
    let mut used = [false; RUNGS.len()];
    let rungs: Vec<u8> = widths
        .iter()
        .map(|width| {
            let i = RUNGS[1..RUNGS.len() - 1]
                .iter()
                .take_while(|rung| *rung <= width)
                .count();
            used[i] = true;
            i as u8
        })
        .collect();
    let mut last: Option<(usize, Vec<u8>)> = None;
    for i in (0..RUNGS.len() - 1).filter(|i| used[*i]) {
        let (lo, hi) = (RUNGS[i], RUNGS[i + 1]);
        let narrow = match last.take() {
            Some((at, plane)) if at == i => plane,
            _ => even(path, to, expansion, lo),
        };
        let wide = even(path, to, expansion, hi);
        for (p, o) in out.iter_mut().enumerate() {
            if usize::from(rungs[p]) == i {
                let t = (1.0 - lo / widths[p].clamp(lo, hi)) / (1.0 - lo / hi);
                let (a, b) = (f32::from(narrow[p]), f32::from(wide[p]));
                *o = (a + (b - a) * t).round() as u8;
            }
        }
        last = Some((i + 1, wide));
    }
    out
}

fn shrink(fine: &[u8], w: usize, h: usize, n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    let share = 1.0 / (n * n) as f32;
    for (y, line) in fine.chunks_exact(w * n).enumerate() {
        let row = &mut out[y / n * w..][..w];
        for (o, cells) in row.iter_mut().zip(line.chunks_exact(n)) {
            *o += cells.iter().map(|c| f32::from(*c)).sum::<f32>() * share;
        }
    }
    out
}

fn disc_average(grid: &[f32], w: usize, h: usize, radius: f32) -> Vec<f32> {
    if radius <= 0.0 {
        return grid.to_vec();
    }
    let mut sums = vec![0.0f32; (w + 1) * h];
    for (row, sums) in grid.chunks_exact(w).zip(sums.chunks_exact_mut(w + 1)) {
        let mut total = 0.0;
        for (c, s) in row.iter().zip(&mut sums[1..]) {
            total += c;
            *s = total;
        }
    }
    let slice = |y: f32| {
        let y = y.clamp(-radius, radius);
        (y * (radius * radius - y * y).max(0.0).sqrt() + radius * radius * (y / radius).asin())
            * 0.5
    };
    let reach = radius.ceil() as usize;
    let edge = reach + 1;
    let share = 1.0 / (std::f32::consts::PI * radius * radius);
    let mut out = vec![0.0f32; w * h];
    for y in edge..h.saturating_sub(edge) {
        let span = edge..w - edge;
        let line = &mut out[y * w..][span.clone()];
        for up in 0..=2 * reach {
            let at = up as f32 - reach as f32;
            let half = slice(at + 0.5) - slice(at - 0.5);
            if half <= 0.0 {
                continue;
            }
            let row = &sums[(y + up - reach) * (w + 1)..][..w + 1];
            let (from, to) = (edge as f32 + 0.5 - half, edge as f32 + 0.5 + half);
            let (i, j) = (from as usize, to as usize);
            let (p, q) = (from - i as f32, to - j as f32);
            let n = span.len();
            let (a, b) = (&row[i..][..n], &row[i + 1..][..n]);
            let (c, d) = (&row[j..][..n], &row[(j + 1).min(w + 1 - n)..][..n]);
            for x in 0..n {
                let left = a[x] + (b[x] - a[x]) * p;
                let right = c[x] + (d[x] - c[x]) * q;
                line[x] += (right - left) * share;
            }
        }
    }
    out
}

fn enlarge(soft: &[f32], stride: usize, pad: f32, step: f32, w: usize, h: usize) -> Vec<u8> {
    let place = |i: usize| {
        let at = (i as f32 + 0.5) / step + pad - 0.5;
        (at as usize, at.fract())
    };
    let across: Vec<(usize, f32)> = (0..w).map(place).collect();
    let mut line = vec![0.0f32; stride];
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (row, t) = place(y);
        let (a, b) = soft[row * stride..][..2 * stride].split_at(stride);
        for ((o, a), b) in line.iter_mut().zip(a).zip(b) {
            *o = a + (b - a) * t;
        }
        out.extend(across.iter().map(|&(x, t)| {
            let v = line[x] + (line[x + 1] - line[x]) * t;
            v.clamp(0.0, 255.0).round() as u8
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::anim::Property;
    use crate::mask::{mask_coverage, Mask};

    #[test]
    fn a_feather_wider_than_the_mask_fades_it_out() {
        let mut m = Mask::rectangle(80.0, 80.0, 40.0, 40.0);
        let mut last = 256;
        for width in [10.0, 40.0, 80.0, 132.0, 435.0] {
            m.feather = Property::fixed(width);
            let cov = mask_coverage(&m, 200, 200, 1.0, 1.0, 0.0);
            let middle = i32::from(cov[100 * 200 + 100]);
            assert!(middle <= last, "{width}: {middle} after {last}");
            last = middle;
        }
        assert!(last < 10, "still {last} in the middle");
    }

    #[test]
    fn an_edge_outside_the_layer_still_moves_and_softens() {
        let area = |m: &Mask| {
            let cov = mask_coverage(m, 100, 100, 1.0, 1.0, 0.0);
            cov.iter().map(|c| f64::from(*c) / 255.0).sum::<f64>()
        };
        for (x, y, w, h, by, feather, want) in [
            (0.0, 0.0, 100.0, 100.0, -20.0, 0.0, 3600.0),
            (-30.0, 0.0, 130.0, 200.0, -40.0, 0.0, 3000.0),
            (-30.0, -50.0, 230.0, 200.0, -40.0, 4.0, 9000.0),
            (-60.0, -50.0, 50.0, 200.0, 30.0, 0.0, 2000.0),
        ] {
            let mut m = Mask::rectangle(x, y, w, h);
            m.expansion = Property::fixed(by);
            m.feather = Property::fixed(feather);
            let got = area(&m);
            assert!(
                (got - want).abs() < want * 0.05,
                "{by} on {x},{y}: {got} for {want}"
            );
        }

        let mut m = Mask::rectangle(0.0, 0.0, 100.0, 100.0);
        m.vertex_feather = [0.0, 0.0, 60.0, 0.0].map(Property::fixed).to_vec();
        let cov = mask_coverage(&m, 100, 100, 1.0, 1.0, 0.0);
        let right = [10, 80].map(|y| cov[y * 100 + 96]);
        assert!(right[0] > 200 && right[1] < 170, "{right:?}");
    }
}
