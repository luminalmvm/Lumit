// Directional blur (docs/08-EFFECTS.md §3.8): a line integral along an
// angle. Mirrors lumit_core::fx::cpu::blur_directional op-for-op (§1.6: the
// CPU is the oracle): the same tap count (host-computed, dir_blur_taps),
// the same evenly spaced bilinear taps in the same order, box weighted and
// normalised over the full kernel whatever the edge policy. The unit
// direction arrives host-computed (WGSL cos/sin are not correctly rounded).

struct Params {
    dx: f32,        // unit streak direction (host-computed)
    dy: f32,
    length: f32,    // full streak length, raster px
    taps: i32,
    edge: u32,      // 0 transparent, 1 repeat, 2 mirror
    mix_amt: f32,   // 0..1, blended against the unprocessed input
    matte_on: f32,
    _pad1: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

// The Matte (docs/08 §2.6), bound for every kernel on this layout and
// read only under `matte_on` — bound to `src` when there is none, since a
// texture binding cannot be left empty.
@group(0) @binding(4) var matte: texture_2d<f32>;

// This pixel's matte strength (== cpu::matte_strength): premultiplied Rec. 709
// luma, clamped. The Channel pick and Invert already happened, once, at the
// seam (fx_matte_prepare.wgsl).
fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

// Resolve a tap index under the edge policy; -1 means transparent (no tap).
// == fx_blur.wgsl's edge_idx and cpu::edge_index.
fn edge_idx(i: i32, len: i32) -> i32 {
    if (i >= 0 && i < len) {
        return i;
    }
    if (p.edge == 1u) {
        return clamp(i, 0, len - 1);
    }
    if (p.edge == 2u) {
        var m = i;
        if (m < 0) {
            m = -m;
        } else {
            m = 2 * (len - 1) - m;
        }
        return clamp(m, 0, len - 1);
    }
    return -1;
}

// One integer tap under the edge policy; transparent corners contribute 0
// while keeping their bilinear weight (== the cpu::bilinear_edge rule).
fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let xi = edge_idx(x, size.x);
    let yi = edge_idx(y, size.y);
    let c = clamp(vec2<i32>(xi, yi), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return select(textureLoad(src, c, 0), vec4<f32>(0.0), xi < 0 || yi < 0);
}

fn bilinear_edge(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    let c00 = tap(x0i, y0i, size);
    let c10 = tap(x0i + 1, y0i, size);
    let c01 = tap(x0i, y0i + 1, size);
    let c11 = tap(x0i + 1, y0i + 1, size);
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

@compute @workgroup_size(8, 8)
fn dir_blur(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let nf = f32(p.taps);
    // The matte scales Length per pixel: the same taps, packed
    // closer — a genuinely shorter streak, not a long one faded back.
    var length = p.length;
    if (p.matte_on != 0.0) {
        length = length * matte_k(xy);
    }
    var acc = vec4<f32>(0.0);
    for (var k = 0; k < p.taps; k++) {
        let t = ((f32(k) + 0.5) / nf - 0.5) * length;
        acc += bilinear_edge(pos.x + t * p.dx, pos.y + t * p.dy, size);
    }
    let o = textureLoad(src, xy, 0);
    let v = acc / nf;
    textureStore(dst, xy, mix(o, v, p.mix_amt));
}

var<workgroup> streak: array<vec4<f32>, 1022>;
var<workgroup> fractional: atomic<u32>;

fn line_pixel(index: i32, end: i32, row: i32, vertical: bool) -> vec4<f32> {
    let q = edge_idx(index, end);
    let at = vec2<i32>(max(q, 0), row);
    let value = textureLoad(src, select(at, at.yx, vertical), 0);
    return select(value, vec4<f32>(0.0), q < 0);
}

struct LineSum {
    value: vec4<f32>,
    right: vec4<f32>,
    next: i32,
}

fn add_tap(sum: ptr<function, LineSum>, k: f32, nf: f32, length: f32, pos: f32, direction: f32, start: i32) {
    let t = (k / nf - 0.5) * length * direction;
    let coord = (pos + t) - 0.5;
    let base = floor(coord);
    let f = coord - base;
    let i = i32(base - f32(start));
    let right = streak[i + 1];
    var left = (*sum).right;
    if (i != (*sum).next) {
        left = streak[i];
    }
    (*sum).next = i + 1;
    (*sum).right = right;
    (*sum).value += left * (1.0 - f) + (*sum).right * f;
}

@compute @workgroup_size(256)
fn dir_line(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let vertical = p.dx == 0.0;
    let size = vec2<i32>(textureDimensions(src));
    let end = select(size.x, size.y, vertical);
    let first = i32(group.x) * 256;
    let offset = i32(lane);
    let index = first + offset;
    let row = i32(group.y);
    let halo = i32(ceil(p.length * 0.5));
    let direction = select(p.dx, p.dy, vertical);
    let nf = f32(p.taps);
    let point = vec2<i32>(index, row);
    let xy = select(point, point.yx, vertical);
    let unit_step = p.matte_on == 0.0 && p.length == nf && direction == 1.0 && first >= halo;
    if (lane == 0u) { atomicStore(&fractional, 0u); }
    workgroupBarrier();
    if (unit_step) {
        for (var k = offset; k < p.taps; k += 256) {
            let t = ((f32(k) + 0.5) / nf - 0.5) * p.length;
            if (f32(first) + 0.5 + t != f32(first + k + 1) - 0.5 * nf) {
                atomicStore(&fractional, 1u);
            }
        }
    }
    workgroupBarrier();
    let aligned = unit_step && atomicLoad(&fractional) == 0u;
    let left = select(halo, p.taps / 2, aligned);
    for (var i = offset; i < 256 + halo * 2; i += 256) {
        let start = first + i - left;
        var sample = line_pixel(start, end, row, vertical);
        if (aligned && p.taps % 2 == 0) {
            sample = sample * 0.5 + line_pixel(start + 1, end, row, vertical) * 0.5;
        }
        streak[i] = sample;
    }
    workgroupBarrier();
    if (index >= end) { return; }
    if (aligned) {
        var sum = vec4<f32>(0.0);
        for (var i = offset; i < offset + p.taps; i++) {
            sum += streak[i];
        }
        textureStore(dst, xy, mix(textureLoad(src, xy, 0), sum / nf, p.mix_amt));
        return;
    }
    var length = p.length;
    if (p.matte_on != 0.0) { length *= matte_k(xy); }
    let pos = f32(index) + 0.5;
    var line: LineSum;
    line.next = -1;
    var k = 0.5;
    for (; k + 1.0 < nf; k += 2.0) {
        add_tap(&line, k, nf, length, pos, direction, first - halo);
        add_tap(&line, k + 1.0, nf, length, pos, direction, first - halo);
    }
    for (; k < nf; k += 1.0) {
        add_tap(&line, k, nf, length, pos, direction, first - halo);
    }
    textureStore(dst, xy, mix(streak[offset + halo], line.value / nf, p.mix_amt));
}
