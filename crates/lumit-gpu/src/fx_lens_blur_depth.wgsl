struct D {
    w: u32,
    h: u32,
    kind: u32,
    channel: u32,
    invert: u32,
    metres_in: u32,
    from_point: u32,
    despeckle: u32,
    edge_px: u32,
    edge_mode: u32,
    pad0: u32,
    pad1: u32,
    near_m: f32,
    far_m: f32,
    focal_px: f32,
    pad2: f32,
}

@group(0) @binding(0) var depth: texture_2d<f32>;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var m_out: texture_storage_2d<r32float, write>;
@group(0) @binding(3) var<uniform> d: D;
@group(0) @binding(4) var m_in: texture_2d<f32>;
@group(0) @binding(5) var range_out: texture_storage_2d<rg32float, write>;
@group(0) @binding(6) var range_in: texture_2d<f32>;

const STEP: f32 = 1.1;
const TOL: f32 = 1.02;
const FAR: f32 = 1e9;

fn channel_of(c: vec4<f32>) -> f32 {
    switch (d.channel) {
        case 1u: { return c.a; }
        case 2u: { return c.r; }
        case 3u: { return c.g; }
        case 4u: { return c.b; }
        default: { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; }
    }
}

fn mirror(v: vec2<i32>) -> vec2<i32> {
    let last = vec2<i32>(i32(d.w) - 1, i32(d.h) - 1);
    let m = select(select(v, 2 * last - v, v > last), -v, v < vec2<i32>(0));
    return clamp(m, vec2<i32>(0), last);
}

fn conformed(xy: vec2<i32>) -> f32 {
    let q = min(xy, vec2<i32>(textureDimensions(depth)) - 1);
    let c = textureLoad(depth, q, 0);
    var m = 0.0;
    if (d.kind == 0u) {
        if (d.metres_in == 1u) {
            m = max(c.r, 0.01);
        } else {
            var g = clamp(channel_of(c), 0.0, 1.0);
            if (d.invert == 1u) {
                g = 1.0 - g;
            }
            m = mix(d.near_m, d.far_m, g);
        }
    } else {
        let v = select(channel_of(c), c.r, d.metres_in == 1u);
        let span = d.far_m - d.near_m;
        switch (d.kind) {
            case 1u: { m = abs(v); }
            case 2u: { m = select(d.near_m + v * span, 0.0, v <= 0.0); }
            case 3u: { m = max(d.far_m - v * span, 1e-6); }
            default: { m = select(1.0 / abs(v), FAR, abs(v) < 1e-18); }
        }
        if (!(m > 0.0) || m >= 1e18) {
            m = FAR;
        }
    }
    if (d.from_point == 1u) {
        let o = vec2<f32>(xy) + 0.5 - vec2<f32>(f32(d.w), f32(d.h)) * 0.5;
        m *= inverseSqrt(1.0 + dot(o, o) / (d.focal_px * d.focal_px));
    }
    return m;
}

const RING: array<vec2<i32>, 8> = array<vec2<i32>, 8>(
    vec2<i32>(-1, -1), vec2<i32>(0, -1), vec2<i32>(1, -1), vec2<i32>(-1, 0),
    vec2<i32>(1, 0), vec2<i32>(-1, 1), vec2<i32>(0, 1), vec2<i32>(1, 1),
);

@compute @workgroup_size(8, 8)
fn ld_conform(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= d.w || gid.y >= d.h) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    var v = conformed(xy);
    if (d.despeckle == 1u) {
        var lo = 3.4e38;
        var hi = 0.0;
        for (var i = 0u; i < 8u; i++) {
            let n = conformed(mirror(xy + RING[i]));
            lo = min(lo, n);
            hi = max(hi, n);
        }
        v = clamp(v, lo, hi);
    }
    textureStore(m_out, xy, vec4<f32>(v, 0.0, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn ld_range_h(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= d.w || gid.y >= d.h) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    let n = i32(d.edge_px);
    var lo = 3.4e38;
    var hi = 0.0;
    for (var k = -n; k <= n; k++) {
        let v = textureLoad(m_in, mirror(xy + vec2<i32>(k, 0)), 0).r;
        lo = min(lo, v);
        hi = max(hi, v);
    }
    textureStore(range_out, xy, vec4<f32>(lo, hi, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn ld_range_v(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= d.w || gid.y >= d.h) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    let n = i32(d.edge_px);
    var lo = 3.4e38;
    var hi = 0.0;
    for (var k = -n; k <= n; k++) {
        let r = textureLoad(range_in, mirror(xy + vec2<i32>(0, k)), 0).rg;
        lo = min(lo, r.x);
        hi = max(hi, r.y);
    }
    textureStore(range_out, xy, vec4<f32>(lo, hi, 0.0, 0.0));
}

fn tone(c: vec4<f32>) -> vec3<f32> {
    let k = max(c.rgb, vec3<f32>(0.0));
    return k / (1.0 + k);
}

@compute @workgroup_size(8, 8)
fn ld_edge(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= d.w || gid.y >= d.h) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    let v = textureLoad(m_in, xy, 0).r;
    let r = textureLoad(range_in, xy, 0).rg;
    var out = v;
    if (d.edge_mode == 2u) {
        out = r.x;
    } else if (r.y > r.x * STEP && v > r.x * TOL) {
        var lo3 = v;
        var hi3 = v;
        for (var i = 0u; i < 8u; i++) {
            let n = textureLoad(m_in, mirror(xy + RING[i]), 0).r;
            lo3 = min(lo3, n);
            hi3 = max(hi3, n);
        }
        let edge = hi3 > lo3 * STEP;
        let between = v < r.y / TOL;
        if (d.edge_mode == 1u) {
            if (edge && between) {
                out = r.x;
            }
        } else if (edge) {
            let c = tone(textureLoad(src, xy, 0));
            var dn = 3.4e38;
            var df = 3.4e38;
            let radii = min(d.edge_px, 6u);
            for (var s = 0u; s <= radii; s++) {
                let reach = select(i32(round(f32(d.edge_px) * f32(s) / f32(radii))), 1, s == 0u);
                for (var i = 0u; i < 8u; i++) {
                    let j = mirror(xy + RING[i] * reach);
                    let m = textureLoad(m_in, j, 0).r;
                    let e = distance(c, tone(textureLoad(src, j, 0)));
                    if (m <= r.x * TOL) {
                        dn = min(dn, e);
                    } else if (m >= r.y / TOL) {
                        df = min(df, e);
                    }
                }
            }
            if (dn > 1e38 || df > 1e38) {
                if (between) {
                    out = r.x;
                }
            } else if (between) {
                out = select(r.y, r.x, dn <= df);
            } else if (dn * 2.0 < df) {
                out = r.x;
            }
        }
    }
    textureStore(m_out, xy, vec4<f32>(out, 0.0, 0.0, 0.0));
}
