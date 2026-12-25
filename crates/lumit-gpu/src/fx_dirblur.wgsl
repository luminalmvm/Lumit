struct Params {
    slope: vec2<f32>,
    pad: vec2<f32>,
    fine: vec2<f32>,
    count: f32,
    start: f32,
    length: f32,
    edge: u32,
    mix_amt: f32,
    matte_on: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;
@group(0) @binding(5) var smp: sampler;

fn read(spot: vec2<f32>, n: vec2<f32>) -> vec4<f32> {
    var at = spot;
    var k = 1.0;
    if (p.edge == 0u) {
        let c = clamp(at + 0.5, vec2<f32>(0.0), vec2<f32>(1.0)) * clamp(n + 0.5 - at, vec2<f32>(0.0), vec2<f32>(1.0));
        k = c.x * c.y;
    } else if (p.edge == 2u) {
        at = abs(at - 0.5);
        at = min(at, 2.0 * (n - 1.0) - at) + 0.5;
    }
    return textureSampleLevel(src, smp, at / n, 0.0) * k;
}

fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn streak(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(src));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var len = p.length;
    if (p.matte_on != 0.0) {
        len *= matte_k(xy);
    }
    let o = textureLoad(orig, xy, 0);
    if (len <= 1.0) {
        textureStore(dst, xy, o);
        return;
    }
    let n = vec2<f32>(size);
    let at = vec2<f32>(xy) + 0.5;
    let taps = min(ceil(len), p.count);
    let step = p.slope * (len / taps);
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < taps; i += 1.0) {
        acc += read(at + step * (i + 0.5 - 0.5 * taps), n);
    }
    textureStore(dst, xy, mix(o, acc / taps, p.mix_amt));
}

@compute @workgroup_size(8, 8)
fn streak_near(@builtin(global_invocation_id) gid: vec3<u32>) {
    let room = textureDimensions(dst);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    let n = vec2<f32>(textureDimensions(src));
    let at = (vec2<f32>(gid.xy) + 0.5) / p.fine - p.pad;
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < p.count; i += 1.0) {
        acc += read(at + p.slope * (i + p.start), n);
    }
    textureStore(dst, vec2<i32>(gid.xy), acc / p.count);
}

@compute @workgroup_size(8, 8)
fn streak_far(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(dst));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let inv = p.fine / vec2<f32>(textureDimensions(src));
    let at = vec2<f32>(xy) + 0.5 + p.pad;
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < p.count; i += 1.0) {
        acc += textureSampleLevel(src, smp, (at + p.slope * (i + p.start)) * inv, 0.0);
    }
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), acc / p.count, p.mix_amt));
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
