
struct Params {
    i: array<vec4<i32>, 10>,
    f: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var aux: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(5) var<storage, read> rec: array<i32>;
@group(0) @binding(6) var<storage, read_write> order: array<u32>;

const IN_RUN: u32 = 0x80000000u;
const INDEX: u32 = 0x00ffffffu;
const TAU: f32 = 6.28318530717958647692;

const DASH: i32 = 5;

const TIE: f32 = 1e-4;

fn size() -> vec2<i32> {
    return p.i[0].xy;
}

fn load(t: texture_2d<f32>, x: i32, y: i32) -> vec4<f32> {
    return textureLoad(t, vec2<i32>(x, y), 0);
}

fn span_at(skip: i32, x: i32, y: i32) -> vec2<i32> {
    let t = p.i[1];
    let at = t.y + skip + ((y / t.w) * t.x + x / t.w) * 2;
    let first = t.z + rec[at];
    return vec2<i32>(first, first + rec[at + 1]);
}

fn straight(c: vec4<f32>) -> vec3<f32> {
    if (c.a > 0.0) {
        return c.rgb / c.a;
    }
    return vec3<f32>(0.0);
}

fn composite(d: vec4<f32>, s: vec4<f32>, mode: u32) -> vec4<f32> {
    let sa = clamp(s.a, 0.0, 1.0);
    if (sa <= 0.0) {
        return d;
    }
    if (mode == 0u) {
        let k = 1.0 - sa;
        return vec4<f32>(s.rgb + d.rgb * k, sa + d.a * k);
    }
    var ud = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if (d.a > 1e-6) {
        ud = vec4<f32>(d.rgb / d.a, 1.0);
    }
    var us = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if (sa > 1e-6) {
        us = vec4<f32>(s.rgb / sa, 1.0);
    }
    let b = blend_pixel(mode, ud, us);
    let o = s.rgb * (1.0 - d.a) + d.rgb * (1.0 - sa) + sa * d.a * b.rgb;
    return vec4<f32>(o, sa + d.a - sa * d.a);
}

fn mixed(here: vec4<f32>, out: vec4<f32>) -> vec4<f32> {
    let keep = p.f[7].x;
    if (keep <= 0.0) {
        return out;
    }
    return out + (here - out) * keep;
}

@compute @workgroup_size(8, 8, 1)
fn tv_blocks(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    var moved = vec4<f32>(0.0);
    let span = span_at(0, x, y);
    for (var n = span.x; n < span.y; n = n + 1) {
        let b = rec[n] * 8;
        if (x >= rec[b] && y >= rec[b + 1] && x < rec[b + 2] && y < rec[b + 3]) {
            moved = load(src, x - rec[b + 4], y - rec[b + 5]);
            break;
        }
    }
    let here = load(src, x, y);
    textureStore(dst, vec2<i32>(x, y), mixed(here, composite(here, moved, u32(p.i[0].z))));
}

fn measure(which: i32, c: vec3<f32>, a: f32) -> f32 {
    switch which {
        case 0: { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; }
        case 1: { return (c.r + c.g + c.b) / 3.0; }
        case 2: { return min(min(c.r, c.g), c.b); }
        case 3: { return max(max(c.r, c.g), c.b); }
        case 4: { return c.r; }
        case 5: { return c.g; }
        case 6: { return c.b; }
        default: { return a; }
    }
}

fn bright(x: i32, y: i32) -> f32 {
    let c = load(src, x, y);
    return measure(0, straight(c), c.a);
}

@compute @workgroup_size(8, 8, 1)
fn tv_measure(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    let c = load(src, x, y);
    let s = straight(c);
    let m = p.i[1];
    var follow = measure(m.x, s, c.a);
    if (m.w != 0) {
        var ring = 0.0;
        for (var oy = -1; oy <= 1; oy = oy + 1) {
            for (var ox = -1; ox <= 1; ox = ox + 1) {
                if (ox == 0 && oy == 0) {
                    continue;
                }
                ring = ring + bright(clamp(x + ox, 0, wh.x - 1), clamp(y + oy, 0, wh.y - 1));
            }
        }
        follow = abs(measure(0, s, c.a) - ring * 0.125);
    }
    textureStore(dst, vec2<i32>(x, y), vec4<f32>(follow, measure(m.y, s, c.a), measure(m.z, s, c.a), c.a));
}

fn circle_steps(k: u32) -> u32 {
    let across = (2u * k + 1u) * u32(p.i[1].y);
    return clamp((across * 355u + 112u) / 113u, 8u, INDEX);
}

fn length_of(k: u32) -> u32 {
    if (p.i[1].x == 2) {
        return circle_steps(k);
    }
    return u32(p.i[2].x);
}

fn forward(u: u32, v: u32) -> vec2<i32> {
    let wh = size();
    let path = p.i[1].x;
    var pt: vec2<f32>;
    if (path == 0) {
        let du = f32(u) + 0.5 - f32(p.i[2].x) * 0.5;
        let dv = f32(v) + 0.5 - f32(p.i[2].y) * 0.5;
        pt = vec2<f32>(
            p.f[3].x + du * p.f[1].x - dv * p.f[1].y,
            p.f[3].y + du * p.f[1].y + dv * p.f[1].x,
        );
    } else {
        var r = v;
        var i = u;
        var turn = u32(p.i[3].y);
        if (path == 1) {
            r = u;
            i = v;
        } else {
            turn = length_of(v / u32(p.i[1].y));
        }
        let a = TAU * (f32(i) + 0.5) / f32(turn);
        let rr = f32(r) + 0.5;
        pt = vec2<f32>(p.f[1].z + rr * cos(a), p.f[1].w + rr * sin(a));
    }
    pt = floor(pt);
    if (pt.x >= 0.0 && pt.y >= 0.0 && pt.x < f32(wh.x) && pt.y < f32(wh.y)) {
        return vec2<i32>(pt);
    }
    return vec2<i32>(-1, -1);
}

fn inverse(x: i32, y: i32) -> vec2<i32> {
    let path = p.i[1].x;
    var uv: vec2<f32>;
    if (path == 0) {
        let dx = f32(x) + 0.5 - p.f[3].x;
        let dy = f32(y) + 0.5 - p.f[3].y;
        uv = floor(vec2<f32>(
            f32(p.i[2].x) * 0.5 + dx * p.f[1].x + dy * p.f[1].y,
            f32(p.i[2].y) * 0.5 - dx * p.f[1].y + dy * p.f[1].x,
        ));
    } else {
        let dx = f32(x) + 0.5 - p.f[1].z;
        let dy = f32(y) + 0.5 - p.f[1].w;
        var a = atan2(dy, dx);
        if (a < 0.0) {
            a = a + TAU;
        }
        let r = floor(sqrt(dx * dx + dy * dy));
        var turn = f32(p.i[3].y);
        if (path == 2) {
            if (r >= f32(p.i[2].y)) {
                return vec2<i32>(-1, -1);
            }
            turn = f32(length_of(u32(r) / u32(p.i[1].y)));
        }
        let i = min(floor(a / TAU * turn), turn - 1.0);
        if (path == 1) {
            uv = vec2<f32>(r, i);
        } else {
            uv = vec2<f32>(i, r);
        }
    }
    if (uv.x < 0.0 || uv.y < 0.0 || uv.y >= f32(p.i[2].y)) {
        return vec2<i32>(-1, -1);
    }
    return vec2<i32>(uv);
}

fn cell_pixel(i: u32, k: u32) -> vec2<i32> {
    let cell = u32(p.i[1].y);
    return forward(i * cell + cell / 2u, k * cell + cell / 2u);
}

fn sample(i: u32, k: u32) -> vec4<f32> {
    let q = cell_pixel(i, k);
    if (q.x < 0) {
        return vec4<f32>(0.0);
    }
    return load(aux, q.x, q.y);
}

fn joins(s: vec4<f32>) -> bool {
    if (s.w <= 0.0) {
        return false;
    }
    if (p.i[3].w != 0) {
        return s.x < p.f[2].z;
    }
    return s.x >= p.f[2].x && s.x <= p.f[2].y;
}

fn sortable(h: u32) -> u32 {
    var b = h & 0xffffu;
    if (b == 0x8000u) {
        b = 0u;
    }
    if ((b & 0x8000u) != 0u) {
        return ~b & 0xffffu;
    }
    return b | 0x8000u;
}

fn key_word(s: vec4<f32>) -> u32 {
    let bits = pack2x16float(s.yz);
    let w = (sortable(bits) << 16u) | sortable(bits >> 16u);
    if (p.i[3].x != 0) {
        return ~w;
    }
    return w;
}

fn first_of(a: u32, b: u32) -> bool {
    let ka = order[2u * a];
    let kb = order[2u * b];
    if (ka != kb) {
        return ka < kb;
    }
    return (order[2u * a + 1u] & INDEX) < (order[2u * b + 1u] & INDEX);
}

fn swap(a: u32, b: u32) {
    let k = order[2u * a];
    let e = order[2u * a + 1u];
    order[2u * a] = order[2u * b];
    order[2u * a + 1u] = order[2u * b + 1u];
    order[2u * b] = k;
    order[2u * b + 1u] = e;
}

const JOINS: u32 = 0x40000000u;

fn stretch(n: u32) -> vec4<u32> {
    let b = p.i[1].w + 1 + i32(n) * 4;
    return vec4<u32>(vec4<i32>(rec[b], rec[b + 1], rec[b + 2], rec[b + 3]));
}

@compute @workgroup_size(64, 1, 1)
fn tv_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = id.z * 65535u + id.y;
    if (n >= u32(p.i[1].z)) {
        return;
    }
    let part = stretch(n);
    if (id.x >= part.z) {
        return;
    }
    let k = part.x;
    let i = part.y + id.x;
    let s = sample(i, k);
    let at = 2u * (part.w + id.x);
    order[at] = key_word(s);
    order[at + 1u] = i | select(0u, JOINS, joins(s));
}

const WINDOW: u32 = 1024u;
const WINDOW_THREADS: u32 = 128u;
const SEG_RUN: u32 = 0x80000000u;
const SEG_PAD: u32 = 0x7fffffffu;

var<workgroup> wkey: array<u32, 1024>;
var<workgroup> went: array<u32, 1024>;
var<workgroup> wseg: array<u32, 1024>;
var<workgroup> walk_at: u32;
var<workgroup> window_len: u32;
var<workgroup> long_len: u32;

fn w_first(a: u32, b: u32) -> bool {
    let sa = wseg[a] & ~SEG_RUN;
    let sb = wseg[b] & ~SEG_RUN;
    if (sa != sb) {
        return sa < sb;
    }
    if (wkey[a] != wkey[b]) {
        return wkey[a] < wkey[b];
    }
    return (went[a] & INDEX) < (went[b] & INDEX);
}

fn w_swap(a: u32, b: u32) {
    let k = wkey[a];
    let e = went[a];
    let g = wseg[a];
    wkey[a] = wkey[b];
    went[a] = went[b];
    wseg[a] = wseg[b];
    wkey[b] = k;
    went[b] = e;
    wseg[b] = g;
}

fn entry_at(base: u32, i: u32) -> u32 {
    return 2u * (base + i) + 1u;
}

@compute @workgroup_size(128, 1, 1)
fn tv_lines(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) t: u32,
) {
    let which = wg.y * 65535u + wg.x;
    if (which >= u32(p.i[1].z)) {
        return;
    }
    let part = stretch(which);
    let n = part.z;
    let base = part.w;
    let shortest = u32(p.i[2].z);
    let longest = u32(p.i[2].w);
    if (t == 0u) {
        walk_at = 0u;
    }
    loop {
        let pos = workgroupUniformLoad(&walk_at);
        if (pos >= n) {
            break;
        }
        let avail = min(WINDOW, n - pos);
        for (var q = t; q < avail; q = q + WINDOW_THREADS) {
            wkey[q] = order[2u * (base + pos + q)];
            went[q] = order[entry_at(base, pos + q)];
        }
        workgroupBarrier();
        if (t == 0u) {
            var i = 0u;
            var stop = avail;
            var any = false;
            var long_run = false;
            loop {
                if (i >= avail) {
                    break;
                }
                if ((went[i] & JOINS) == 0u) {
                    wseg[i] = pos + i;
                    i = i + 1u;
                    continue;
                }
                let first = i;
                var j = i + 1u;
                var crossed = false;
                loop {
                    if (j - first >= longest) {
                        break;
                    }
                    if (j >= avail) {
                        crossed = pos + avail < n;
                        break;
                    }
                    if (j - first >= shortest && (went[j] & JOINS) == 0u) {
                        break;
                    }
                    j = j + 1u;
                }
                if (crossed) {
                    long_run = first == 0u;
                    stop = first;
                    break;
                }
                for (var q = first; q < j; q = q + 1u) {
                    wseg[q] = (pos + first) | SEG_RUN;
                }
                any = true;
                i = j;
            }
            if (long_run) {
                var g = pos + 1u;
                loop {
                    if (g >= n || g - pos >= longest) {
                        break;
                    }
                    if (g - pos >= shortest && (order[entry_at(base, g)] & JOINS) == 0u) {
                        break;
                    }
                    g = g + 1u;
                }
                long_len = g - pos;
                window_len = 0u;
                walk_at = g;
            } else {
                long_len = 0u;
                window_len = select(0u, stop, any);
                walk_at = pos + stop;
            }
        }
        let run = workgroupUniformLoad(&long_len);
        if (run > 0u) {
            var size = 2u;
            loop {
                if (size >= run) {
                    break;
                }
                size = size * 2u;
            }
            let at = base + pos;
            for (var block = 2u; block <= size; block = block * 2u) {
                for (var stride = block / 2u; stride > 0u; stride = stride / 2u) {
                    for (var q = t; q < size / 2u; q = q + WINDOW_THREADS) {
                        var a: u32;
                        var b: u32;
                        if (stride == block / 2u) {
                            let half = block / 2u;
                            a = (q / half) * block + q % half;
                            b = (q / half) * block + block - 1u - q % half;
                        } else {
                            a = (q / stride) * stride * 2u + q % stride;
                            b = a + stride;
                        }
                        if (b < run && first_of(at + b, at + a)) {
                            swap(at + a, at + b);
                        }
                    }
                    storageBarrier();
                }
            }
            for (var q = t; q < run; q = q + WINDOW_THREADS) {
                let e = entry_at(base, pos + q);
                order[e] = (order[e] & INDEX) | IN_RUN;
            }
        }
        let len = workgroupUniformLoad(&window_len);
        if (len > 0u) {
            var size = 2u;
            loop {
                if (size >= len) {
                    break;
                }
                size = size * 2u;
            }
            for (var q = len + t; q < size; q = q + WINDOW_THREADS) {
                wseg[q] = SEG_PAD;
                wkey[q] = 0xffffffffu;
                went[q] = INDEX;
            }
            workgroupBarrier();
            for (var block = 2u; block <= size; block = block * 2u) {
                for (var stride = block / 2u; stride > 0u; stride = stride / 2u) {
                    for (var q = t; q < size / 2u; q = q + WINDOW_THREADS) {
                        var a: u32;
                        var b: u32;
                        if (stride == block / 2u) {
                            let half = block / 2u;
                            a = (q / half) * block + q % half;
                            b = (q / half) * block + block - 1u - q % half;
                        } else {
                            a = (q / stride) * stride * 2u + q % stride;
                            b = a + stride;
                        }
                        if (w_first(b, a)) {
                            w_swap(a, b);
                        }
                    }
                    workgroupBarrier();
                }
            }
            for (var q = t; q < len; q = q + WINDOW_THREADS) {
                order[entry_at(base, pos + q)] = (went[q] & INDEX) | select(0u, IN_RUN, (wseg[q] & SEG_RUN) != 0u);
            }
        }
        workgroupBarrier();
    }
}

fn grey(v: f32) -> vec4<f32> {
    return vec4<f32>(v, v, v, 1.0);
}

fn on_the_way(sorted: u32, here: u32) -> u32 {
    let progress = p.f[2].w;
    if (progress >= 1.0) {
        return sorted;
    }
    let d = f32(sorted) - f32(here);
    return u32(max(i32(here) + i32(floor(d * progress + 0.5)), 0));
}

fn entry_of(k: u32, i: u32) -> u32 {
    let end = u32(rec[k + 1u]);
    for (var n = u32(rec[k]); n < end; n = n + 1u) {
        let part = stretch(n);
        if (i >= part.y && i - part.y < part.z) {
            return order[entry_at(part.w, i - part.y)];
        }
    }
    return 0u;
}

@compute @workgroup_size(8, 8, 1)
fn tv_sorted(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    let show = p.i[3].z;
    let here = load(src, x, y);
    var moved = here;
    var moved_map = load(aux, x, y).x;
    var run = false;
    let uv = inverse(x, y);
    if (uv.x >= 0) {
        let cell = u32(p.i[1].y);
        let ci = u32(uv.x) / cell;
        let k = u32(uv.y) / cell;
        let e = entry_of(k, ci);
        if ((e & IN_RUN) != 0u) {
            run = true;
            let q = cell_pixel(on_the_way(e & INDEX, ci), k);
            if (q.x >= 0) {
                moved = load(src, q.x, q.y);
                moved_map = load(aux, q.x, q.y).x;
            }
        }
    }
    var out = moved;
    if (show == 1) {
        if (!run) {
            out = vec4<f32>(0.0);
        }
    } else if (show == 2) {
        out = grey(load(aux, x, y).x);
    } else if (show == 3) {
        out = grey(moved_map);
    } else if (show == 4) {
        out = grey(select(0.0, 1.0, run));
    }
    textureStore(dst, vec2<i32>(x, y), mixed(here, out));
}

fn hit(s: i32, px: i32, py: i32) -> bool {
    let kind = rec[s];
    let x = rec[s + 1];
    let y = rec[s + 2];
    let a = rec[s + 3];
    let b = rec[s + 4];
    let c = rec[s + 5];
    let d = rec[s + 6];
    if (kind == DASH) {
        return px >= x && px < a && py >= y && py < b && c > 0 && (px - x) % c < d;
    }
    let ax = abs(px - x);
    let ay = abs(py - y);
    if (ax > a || ay > a) {
        return false;
    }
    let outline = !(ax <= b - 1 && ay <= b - 1) || b == 0;
    switch kind {
        case 0: {
            let d2 = ax * ax + ay * ay;
            return d2 <= a * a && (b == 0 || d2 > b * b);
        }
        case 1: {
            return outline;
        }
        case 2: {
            return ax * 2 < b + 1 || ay * 2 < b + 1;
        }
        case 3: {
            return abs(ax - ay) * 2 < b + 1;
        }
        default: {
            return outline || abs(ax - ay) * 2 < c + 1;
        }
    }
}

@compute @workgroup_size(8, 8, 1)
fn tv_shapes(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    var c = load(src, x, y);
    for (var l = 0; l < p.i[0].z; l = l + 1) {
        let layer = p.i[2 + l];
        let span = span_at(layer.y, x, y);
        var paint = vec4<f32>(0.0);
        for (var n = span.x; n < span.y; n = n + 1) {
            if (hit((layer.x + rec[n]) * 8, x, y)) {
                paint = p.f[l];
                break;
            }
        }
        c = composite(c, paint, u32(layer.z));
    }
    textureStore(dst, vec2<i32>(x, y), c);
}

@compute @workgroup_size(8, 8, 1)
fn tv_blur(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    let here = load(src, x, y);
    var c = here;
    let span = span_at(0, x, y);
    for (var n = span.x; n < span.y; n = n + 1) {
        let b = rec[n] * 4;
        if (x >= rec[b] && x < rec[b + 2] && y >= rec[b + 1] && y < rec[b + 3]) {
            c = load(aux, x - p.i[0].z, y - p.i[0].w);
            break;
        }
    }
    textureStore(dst, vec2<i32>(x, y), mixed(here, c));
}

var<workgroup> sums: array<array<vec4<f32>, 4>, 64>;

@compute @workgroup_size(8, 8, 1)
fn tv_jpeg(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let wh = size();
    let s = p.i[0].z;
    let corner = vec2<i32>(wg.xy) * s - p.i[2].xy;
    let x0 = max(corner.x, 0);
    let y0 = max(corner.y, 0);
    let x1 = min(corner.x + s, wh.x);
    let y1 = min(corner.y + s, wh.y);
    let tx = i32(lid.x);
    let ty = i32(lid.y);
    let hit = nc_hash01(bitcast<u32>(p.i[1].x), 13u, i32(wg.x) - p.i[2].z, i32(wg.y) - p.i[2].w, p.i[1].y) < p.f[0].x;
    if (!hit) {
        for (var y = y0 + ty; y < y1; y = y + 8) {
            for (var x = x0 + tx; x < x1; x = x + 8) {
                textureStore(dst, vec2<i32>(x, y), load(src, x, y));
            }
        }
        return;
    }
    let cx = f32(x0 + x1 - 1) * 0.5;
    let cy = f32(y0 + y1 - 1) * 0.5;
    var a0 = vec4<f32>(0.0);
    var ax = vec4<f32>(0.0);
    var ay = vec4<f32>(0.0);
    var aq = vec4<f32>(0.0);
    for (var y = y0 + ty; y < y1; y = y + 8) {
        for (var x = x0 + tx; x < x1; x = x + 8) {
            let c = load(src, x, y);
            let dx = f32(x) - cx;
            let dy = f32(y) - cy;
            a0 = a0 + c;
            ax = ax + c * dx;
            ay = ay + c * dy;
            aq = aq + vec4<f32>(1.0, dx * dx, dy * dy, 0.0);
        }
    }
    sums[li][0] = a0;
    sums[li][1] = ax;
    sums[li][2] = ay;
    sums[li][3] = aq;
    workgroupBarrier();
    for (var stride = 32u; stride > 0u; stride = stride >> 1u) {
        if (li < stride) {
            for (var k = 0; k < 4; k = k + 1) {
                sums[li][k] = sums[li][k] + sums[li + stride][k];
            }
        }
        workgroupBarrier();
    }
    let sum = sums[0][0];
    let sx = sums[0][1];
    let sy = sums[0][2];
    let q = sums[0][3];
    let n = max(q.x, 1.0);
    var gx = 0.0;
    if (q.y > 0.0) {
        gx = 1.0 / q.y;
    }
    var gy = 0.0;
    if (q.z > 0.0) {
        gy = 1.0 / q.z;
    }
    let steps = f32(p.i[0].w - 1);
    let detail = p.f[0].y;
    for (var y = y0 + ty; y < y1; y = y + 8) {
        for (var x = x0 + tx; x < x1; x = x + 8) {
            let c = load(src, x, y);
            let dx = f32(x) - cx;
            let dy = f32(y) - cy;
            let plane = sum / n + sx * gx * dx + sy * gy * dy;
            let a = clamp(plane.a, 0.0, 1.0);
            var o = vec4<f32>(0.0, 0.0, 0.0, a);
            if (a > 0.0) {
                let v = clamp(plane.rgb / a, vec3<f32>(0.0), vec3<f32>(1.0));
                o = vec4<f32>(floor(v * steps + 0.5 + TIE) / steps * a, a);
            }
            o = o + (c - o) * detail;
            textureStore(dst, vec2<i32>(x, y), mixed(c, o));
        }
    }
}

fn grain_at(x: i32, y: i32) -> f32 {
    let seed = bitcast<u32>(p.i[0].w);
    var f = p.f[0].x;
    var a = 1.0;
    var sum = 0.0;
    var total = 0.0;
    for (var o = 0; o < p.i[0].z; o = o + 1) {
        let n = nc_perlin3(seed, u32(o), (f32(x - p.i[2].x) + 0.5) * f, (f32(y - p.i[2].y) + 0.5) * f, p.f[0].z, p.i[1].x);
        sum = sum + n * a;
        total = total + a;
        f = f * 2.0;
        a = a * p.f[0].y;
    }
    if (total > 0.0) {
        return sum / total;
    }
    return 0.0;
}

@compute @workgroup_size(8, 8, 1)
fn tv_grain(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    let c = load(src, x, y);
    if (c.a <= 0.0) {
        textureStore(dst, vec2<i32>(x, y), c);
        return;
    }
    let s = straight(c);
    let n = grain_at(x, y);
    textureStore(dst, vec2<i32>(x, y), vec4<f32>((s + n * p.f[1].xyz) * c.a, c.a));
}

@compute @workgroup_size(8, 8, 1)
fn tv_warp(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    let sx = x - rec[y];
    var c = vec4<f32>(0.0);
    if (sx >= 0 && sx < wh.x) {
        c = load(src, sx, y);
    }
    textureStore(dst, vec2<i32>(x, y), mixed(load(src, x, y), c));
}

@compute @workgroup_size(8, 8, 1)
fn tv_split(@builtin(global_invocation_id) id: vec3<u32>) {
    let wh = size();
    let x = i32(id.x);
    let y = i32(id.y);
    if (x >= wh.x || y >= wh.y) {
        return;
    }
    let here = load(src, x, y);
    let a = here.a;
    var o = vec4<f32>(0.0, 0.0, 0.0, a);
    for (var c = 0; c < 3; c = c + 1) {
        let ch = p.i[1 + c];
        var sx = x;
        var sy = y;
        if ((ch.z & 4) != 0) {
            sx = wh.x - 1 - sx;
        }
        if ((ch.z & 8) != 0) {
            sy = wh.y - 1 - sy;
        }
        sx = sx + ch.x;
        sy = sy + ch.y;
        var v = 0.0;
        if (sx >= 0 && sy >= 0 && sx < wh.x && sy < wh.y && (ch.z & 2) == 0) {
            v = straight(load(src, sx, sy))[c];
        }
        if ((ch.z & 1) != 0) {
            v = 1.0 - v;
        }
        o[c] = v * a;
    }
    textureStore(dst, vec2<i32>(x, y), mixed(here, o));
}
