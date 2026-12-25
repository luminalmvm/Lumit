use super::plan::{BlurPlan, Channel, GrainPlan, JpegPlan, Plan, ShapePlan, ShiftPlan};
use super::plan::{DAMAGE, JPEG_THREADS};
use super::rows::{BOXES, CROSSES, DASHES, PLUS_SIGNS, RINGS};
use super::sort::sort_pixels;
use crate::fx::cpu;
use crate::fx::noise::{hash01, perlin3};

const TIE: f32 = 1e-4;

pub(super) fn half(v: f32) -> f32 {
    half::f16::from_f32(v).to_f32()
}

pub(super) fn px(rgba: &[f32], w: u32, x: u32, y: u32) -> [f32; 4] {
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

pub(super) fn straight(c: [f32; 4]) -> [f32; 3] {
    if c[3] > 0.0 {
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    } else {
        [0.0; 3]
    }
}

#[must_use]
pub fn composite(d: [f32; 4], s: [f32; 4], mode: u32) -> [f32; 4] {
    let sa = s[3].clamp(0.0, 1.0);
    if sa <= 0.0 {
        return d;
    }
    if mode == 0 {
        let k = 1.0 - sa;
        return [
            s[0] + d[0] * k,
            s[1] + d[1] * k,
            s[2] + d[2] * k,
            sa + d[3] * k,
        ];
    }
    let un = |c: [f32; 4], a: f32| {
        if a > 1e-6 {
            [c[0] / a, c[1] / a, c[2] / a, 1.0]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    };
    let b = cpu::blend_pixel(mode, un(d, d[3]), un(s, sa));
    let mut o = [0.0f32; 4];
    for c in 0..3 {
        o[c] = s[c] * (1.0 - d[3]) + d[c] * (1.0 - sa) + sa * d[3] * b[c];
    }
    o[3] = sa + d[3] - sa * d[3];
    o
}

#[must_use]
pub fn measure(which: u32, c: [f32; 3], a: f32) -> f32 {
    match which {
        0 => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2],
        1 => (c[0] + c[1] + c[2]) / 3.0,
        2 => c[0].min(c[1]).min(c[2]),
        3 => c[0].max(c[1]).max(c[2]),
        4 => c[0],
        5 => c[1],
        6 => c[2],
        _ => a,
    }
}

#[must_use]
pub fn reach(s: &[i32; 8]) -> [i32; 4] {
    if s[0] as u32 == DASHES {
        return [s[1], s[2], s[3], s[4]];
    }
    [s[1] - s[3], s[2] - s[3], s[1] + s[3] + 1, s[2] + s[3] + 1]
}

#[must_use]
pub fn hit(s: &[i32; 8], px: i32, py: i32) -> bool {
    let [kind, x, y, a, b, c, d, _] = *s;
    let kind = kind as u32;
    if kind == DASHES {
        return px >= x && px < a && py >= y && py < b && c > 0 && (px - x) % c < d;
    }
    let (ax, ay) = ((px - x).abs(), (py - y).abs());
    if ax > a || ay > a {
        return false;
    }
    let in_box = |r: i32| ax <= r && ay <= r;
    let on_cross = |t: i32| (ax - ay).abs() * 2 < t + 1;
    match kind {
        RINGS => {
            let d2 = ax * ax + ay * ay;
            d2 <= a * a && (b == 0 || d2 > b * b)
        }
        BOXES => !in_box(b - 1) || b == 0,
        PLUS_SIGNS => ax * 2 < b + 1 || ay * 2 < b + 1,
        CROSSES => on_cross(b),
        _ => !in_box(b - 1) || b == 0 || on_cross(c),
    }
}
pub(super) fn round_all(rgba: &mut [f32]) {
    for v in rgba.iter_mut() {
        *v = half(*v);
    }
}

pub(super) fn put(rgba: &mut [f32], i: usize, c: [f32; 4]) {
    rgba[i * 4..i * 4 + 4].copy_from_slice(&c);
}

pub fn shift_blocks(rgba: &mut [f32], w: u32, h: u32, plan: &ShiftPlan) {
    let src = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i32, y as i32);
            let near = plan.tiles.at(0, xi, yi).iter();
            let mut near = near.map(|&i| &plan.blocks[i as usize]);
            if let Some(b) = near.find(|b| inside(b.as_slice(), xi, yi)) {
                let moved = px(&src, w, (xi - b[4]) as u32, (yi - b[5]) as u32);
                let i = (y * w + x) as usize;
                put(rgba, i, composite(px(&src, w, x, y), moved, plan.blend));
            }
        }
    }
}

fn inside(r: &[i32], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

#[must_use]
pub fn shape_pixel(plan: &ShapePlan, set: usize, x: i32, y: i32) -> [f32; 4] {
    let layer = &plan.layers[set];
    let mut near = plan.tiles.at(set, x, y).iter();
    if near.any(|&s| hit(&layer.shapes[s as usize], x, y)) {
        layer.colour
    } else {
        [0.0; 4]
    }
}

pub fn draw_shapes(rgba: &mut [f32], w: u32, h: u32, plan: &ShapePlan) {
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut c = px(rgba, w, x, y);
            for (l, layer) in plan.layers.iter().enumerate() {
                c = composite(c, shape_pixel(plan, l, x as i32, y as i32), layer.blend);
            }
            put(rgba, i, c);
        }
    }
}

pub fn blur_blocks(rgba: &mut [f32], w: u32, b: &BlurPlan) {
    let [l, t, r, bt] = b.area;
    let (aw, ah) = (r - l, bt - t);
    let mut soft = Vec::with_capacity((aw * ah * 4) as usize);
    for y in t..bt {
        let row = ((y * w + l) * 4) as usize;
        soft.extend_from_slice(&rgba[row..row + (aw * 4) as usize]);
    }
    cpu::blur_gaussian(&mut soft, aw, ah, b.size, 1, 1.0);
    round_all(&mut soft);
    for y in t..bt {
        for x in l..r {
            let (xi, yi) = (x as i32, y as i32);
            let mut near = b.tiles.at(0, xi, yi).iter();
            if near.any(|&q| inside(&b.rects[q as usize], xi, yi)) {
                let i = (y * w + x) as usize;
                let j = ((y - t) * aw + (x - l)) as usize;
                rgba[i * 4..i * 4 + 4].copy_from_slice(&soft[j * 4..j * 4 + 4]);
            }
        }
    }
}

pub fn compress_blocks(rgba: &mut [f32], w: u32, h: u32, j: &JpegPlan) {
    let (s, [ahead, above]) = (j.size, j.lead.map(|v| v as u32));
    for by in 0..(h + above).div_ceil(s) {
        for bx in 0..(w + ahead).div_ceil(s) {
            if !damaged(j, bx, by) {
                continue;
            }
            let (x0, y0) = (
                (bx * s).saturating_sub(ahead),
                (by * s).saturating_sub(above),
            );
            let (x1, y1) = (((bx + 1) * s - ahead).min(w), ((by + 1) * s - above).min(h));
            let (cx, cy) = ((x0 + x1 - 1) as f32 * 0.5, (y0 + y1 - 1) as f32 * 0.5);
            let n = (JPEG_THREADS * JPEG_THREADS) as usize;
            let mut acc = vec![[[0.0f32; 4]; 4]; n];
            for ty in 0..JPEG_THREADS {
                for tx in 0..JPEG_THREADS {
                    let a = &mut acc[(ty * JPEG_THREADS + tx) as usize];
                    let mut y = y0 + ty;
                    while y < y1 {
                        let mut x = x0 + tx;
                        while x < x1 {
                            let c = px(rgba, w, x, y);
                            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                            for k in 0..4 {
                                a[0][k] += c[k];
                                a[1][k] += c[k] * dx;
                                a[2][k] += c[k] * dy;
                            }
                            a[3][0] += 1.0;
                            a[3][1] += dx * dx;
                            a[3][2] += dy * dy;
                            x += JPEG_THREADS;
                        }
                        y += JPEG_THREADS;
                    }
                }
            }
            let mut stride = n / 2;
            while stride > 0 {
                for i in 0..stride {
                    let o = acc[i + stride];
                    for (q, oq) in acc[i].iter_mut().zip(o) {
                        for k in 0..4 {
                            q[k] += oq[k];
                        }
                    }
                }
                stride /= 2;
            }
            let [sum, sx, sy, q] = acc[0];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) as usize;
                    let c = px(rgba, w, x, y);
                    let o = flattened(c, sum, sx, sy, q, x as f32 - cx, y as f32 - cy, j);
                    put(rgba, i, o);
                }
            }
        }
    }
}

#[must_use]
pub fn damaged(j: &JpegPlan, bx: u32, by: u32) -> bool {
    hash01(
        j.key,
        DAMAGE,
        bx as i32 - j.skip[0],
        by as i32 - j.skip[1],
        j.step,
    ) < j.damaged
}

#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn flattened(
    c: [f32; 4],
    sum: [f32; 4],
    sx: [f32; 4],
    sy: [f32; 4],
    q: [f32; 4],
    dx: f32,
    dy: f32,
    j: &JpegPlan,
) -> [f32; 4] {
    let n = q[0].max(1.0);
    let gx = if q[1] > 0.0 { 1.0 / q[1] } else { 0.0 };
    let gy = if q[2] > 0.0 { 1.0 / q[2] } else { 0.0 };
    let mut plane = [0.0f32; 4];
    for k in 0..4 {
        plane[k] = sum[k] / n + sx[k] * gx * dx + sy[k] * gy * dy;
    }
    let a = plane[3].clamp(0.0, 1.0);
    let steps = (j.levels - 1) as f32;
    let mut o = [0.0, 0.0, 0.0, a];
    if a > 0.0 {
        for k in 0..3 {
            let v = (plane[k] / a).clamp(0.0, 1.0);
            o[k] = (v * steps + 0.5 + TIE).floor() / steps * a;
        }
    }
    for k in 0..4 {
        o[k] += (c[k] - o[k]) * j.detail;
    }
    o
}

#[must_use]
pub fn grain_at(g: &GrainPlan, x: u32, y: u32) -> f32 {
    let (mut f, mut a) = (g.scale, 1.0f32);
    let (mut sum, mut total) = (0.0f32, 0.0f32);
    for o in 0..g.layers {
        let n = perlin3(
            g.seed,
            o,
            ((x as i32 - g.origin[0]) as f32 + 0.5) * f,
            ((y as i32 - g.origin[1]) as f32 + 0.5) * f,
            g.depth,
            0,
        );
        sum += n * a;
        total += a;
        f *= 2.0;
        a *= g.roughness;
    }
    if total > 0.0 {
        sum / total
    } else {
        0.0
    }
}

pub fn add_grain(rgba: &mut [f32], w: u32, h: u32, g: &GrainPlan) {
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let c = px(rgba, w, x, y);
            if c[3] <= 0.0 {
                continue;
            }
            let s = straight(c);
            let n = grain_at(g, x, y);
            let o = [
                (s[0] + n * g.colour[0]) * c[3],
                (s[1] + n * g.colour[1]) * c[3],
                (s[2] + n * g.colour[2]) * c[3],
                c[3],
            ];
            put(rgba, i, o);
        }
    }
}

pub fn warp_lines(rgba: &mut [f32], w: u32, h: u32, off: &[i32]) {
    let src = rgba.to_vec();
    for y in 0..h {
        let o = off.get(y as usize).copied().unwrap_or(0);
        for x in 0..w {
            let sx = i64::from(x) - i64::from(o);
            let c = if sx >= 0 && sx < i64::from(w) {
                px(&src, w, sx as u32, y)
            } else {
                [0.0; 4]
            };
            put(rgba, (y * w + x) as usize, c);
        }
    }
}

pub fn split_channels(rgba: &mut [f32], w: u32, h: u32, chans: &[Channel; 3]) {
    let src = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let a = src[i * 4 + 3];
            let mut o = [0.0f32, 0.0, 0.0, a];
            for (c, ch) in chans.iter().enumerate() {
                let mut sx = i64::from(x);
                let mut sy = i64::from(y);
                if ch.mirror_x {
                    sx = i64::from(w) - 1 - sx;
                }
                if ch.mirror_y {
                    sy = i64::from(h) - 1 - sy;
                }
                sx += i64::from(ch.dx);
                sy += i64::from(ch.dy);
                let on = sx >= 0 && sy >= 0 && sx < i64::from(w) && sy < i64::from(h);
                let mut v = if on && !ch.hide {
                    straight(px(&src, w, sx as u32, sy as u32))[c]
                } else {
                    0.0
                };
                if ch.invert {
                    v = 1.0 - v;
                }
                o[c] = v * a;
            }
            put(rgba, i, o);
        }
    }
}

fn mixed(rgba: &mut [f32], keep: f32, stage: impl FnOnce(&mut [f32])) {
    if keep <= 0.0 {
        stage(rgba);
        return;
    }
    let before = rgba.to_vec();
    stage(rgba);
    for (o, b) in rgba.iter_mut().zip(before) {
        *o += (b - *o) * keep;
    }
}

pub fn run(rgba: &mut [f32], w: u32, h: u32, plan: &Plan) {
    if let Some(s) = &plan.shift {
        mixed(rgba, plan.keep.shift, |rgba| shift_blocks(rgba, w, h, s));
        round_all(rgba);
    }
    if let Some(p) = &plan.sort {
        mixed(rgba, plan.keep.sort, |rgba| sort_pixels(rgba, p));
        round_all(rgba);
    }
    if let Some(s) = &plan.shapes {
        draw_shapes(rgba, w, h, s);
        round_all(rgba);
    }
    if let Some(b) = &plan.blur {
        mixed(rgba, plan.keep.blur, |rgba| blur_blocks(rgba, w, b));
        round_all(rgba);
    }
    if let Some(j) = &plan.jpeg {
        mixed(rgba, plan.keep.jpeg, |rgba| compress_blocks(rgba, w, h, j));
        round_all(rgba);
    }
    if let Some(g) = &plan.grain {
        add_grain(rgba, w, h, g);
        round_all(rgba);
    }
    if let Some(off) = &plan.warp {
        mixed(rgba, plan.keep.warp, |rgba| warp_lines(rgba, w, h, off));
        round_all(rgba);
    }
    if let Some(chans) = &plan.split {
        mixed(rgba, plan.keep.split, |rgba| {
            split_channels(rgba, w, h, chans)
        });
        round_all(rgba);
    }
}
