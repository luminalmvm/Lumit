struct Params {
    to_ap1: array<vec4<f32>, 3>,
    from_ap1: array<vec4<f32>, 3>,
    gains: vec4<f32>,
    clip: f32,
    hue_path: f32,
    purity: f32,
    shot: f32,
    read: f32,
    chroma: f32,
    inv_size: f32,
    inv_chroma_size: f32,
    seed: u32,
    tick: i32,
    mix_amt: f32,
    _pad0: u32,
    dust: array<vec4<f32>, 16>,
    dust_depth: array<vec4<f32>, 4>,
    kernel: array<vec4<f32>, 75>,
    low_pass: f32,
    debayer: f32,
    origin_x: i32,
    origin_y: i32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> p: Params;
@group(0) @binding(3) var sensed: texture_2d<f32>;

fn mul3(m: array<vec4<f32>, 3>, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(m[0].xyz, v), dot(m[1].xyz, v), dot(m[2].xyz, v));
}

fn half_sum(v: u32) -> f32 {
    return f32(v & 65535u) / 65536.0 + f32(v >> 16u) / 65536.0;
}

fn gauss(h: u32, lane: u32) -> f32 {
    let a = nc_splitmix32(h ^ (lane * 2u));
    let b = nc_splitmix32(h ^ (lane * 2u + 1u));
    return ((half_sum(a) + half_sum(b)) * 2.0 - 4.0) * 0.8660254;
}

fn clip_to(cin: vec3<f32>) -> vec3<f32> {
    let l = p.clip;
    let m0 = max(cin.r, max(cin.g, cin.b));
    var k = 1.0;
    if (m0 > l) {
        k = l / m0;
    }
    let per = min(cin, vec3<f32>(l));
    let c = per + (cin * k - per) * p.hue_path;
    let m = max(c.r, max(c.g, c.b));
    let t0 = clamp((m / l - 0.5) * 2.0, 0.0, 1.0);
    let t = t0 * t0 * (3.0 - 2.0 * t0) * p.purity;
    return c + (vec3<f32>(m) - c) * t;
}

@compute @workgroup_size(8, 8)
fn camera_sensor(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    var px = o;
    let f = p.low_pass;
    if (f > 0.0) {
        let wt = vec3<f32>(f * 0.5, 1.0 - f, f * 0.5);
        px = vec4<f32>(0.0);
        for (var j = 0; j < 3; j = j + 1) {
            for (var i = 0; i < 3; i = i + 1) {
                let q = clamp(xy + vec2<i32>(i - 1, j - 1), vec2<i32>(0), size - vec2<i32>(1));
                px = px + textureLoad(src, q, 0) * (wt[i] * wt[j]);
            }
        }
    }
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    var d = 1.0;
    for (var i = 0u; i < 16u; i = i + 1u) {
        let depth = p.dust_depth[i >> 2u][i & 3u];
        if (depth > 0.0) {
            let s = p.dust[i];
            let t = clamp((s.z - distance(pos, s.xy)) * s.w, 0.0, 1.0);
            d = d * (1.0 - depth * t * t * (3.0 - 2.0 * t));
        }
    }
    let a = px.a;
    var u = vec3<f32>(0.0);
    if (a > 0.0) {
        u = px.rgb * d / a;
    }
    var c = clip_to(mul3(p.to_ap1, u * p.gains.rgb));
    if (p.shot > 0.0 || p.read > 0.0) {
        let grain = vec2<f32>(xy - vec2<i32>(p.origin_x, p.origin_y)) + vec2<f32>(0.5);
        let lq = vec2<i32>(floor(grain * p.inv_size));
        let cq = vec2<i32>(floor(grain * p.inv_chroma_size));
        let hl = nc_lattice_hash(p.seed, 0u, lq.x, lq.y, p.tick);
        let hc = nc_lattice_hash(p.seed, 1u, cq.x, cq.y, p.tick);
        let luma = gauss(hl, 0u) * sqrt(1.0 - p.chroma);
        let sc = sqrt(p.chroma);
        let n = vec3<f32>(
            luma + gauss(hc, 0u) * sc,
            luma + gauss(hc, 1u) * sc,
            luma + gauss(hc, 2u) * sc,
        );
        c = c + sqrt(p.shot * max(c, vec3<f32>(0.0)) + vec3<f32>(p.read)) * n;
    }
    let outv = mul3(p.from_ap1, c);
    let mixing = select(p.mix_amt, 1.0, p.debayer > 0.0);
    textureStore(dst, xy, vec4<f32>(o.rgb + (outv * o.a - o.rgb) * mixing, o.a));
}

fn mirror_at(i: i32, n: i32) -> i32 {
    var r = i;
    if (r < 0) {
        r = -r;
    } else if (r >= n) {
        r = 2 * (n - 1) - r;
    }
    return clamp(r, 0, n - 1);
}

var<workgroup> tile: array<f32, 400>;

fn site_at(xy: vec2<i32>) -> u32 {
    let at = xy - vec2<i32>(p.origin_x, p.origin_y);
    return u32((at.y & 1) * 2 + (at.x & 1));
}

fn weight(t: u32) -> f32 {
    return p.kernel[t >> 2u][t & 3u];
}

fn tap(w0: u32, base: u32, dx: i32, dy: i32) -> vec3<f32> {
    let t = w0 + u32((dy + 2) * 5 + dx + 2);
    let m = tile[base + u32((dy + 2) * 20 + dx + 2)];
    return vec3<f32>(weight(t), weight(t + 25u), weight(t + 50u)) * m;
}

@compute @workgroup_size(8, 8)
fn debayer(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let size = vec2<i32>(textureDimensions(src));
    let origin = vec2<i32>(wid.xy) * 16 - vec2<i32>(2);
    for (var i = i32(lid.y * 8u + lid.x); i < 400; i = i + 64) {
        let r = vec2<i32>(mirror_at(origin.x + i % 20, size.x), mirror_at(origin.y + i / 20, size.y));
        let v = textureLoad(sensed, r, 0);
        let site = site_at(r);
        var ch = v.g;
        if (site == 0u) {
            ch = v.r;
        } else if (site == 3u) {
            ch = v.b;
        }
        tile[i] = ch;
    }
    workgroupBarrier();
    for (var s = 0u; s < 4u; s = s + 1u) {
        let xy = vec2<i32>(gid.xy) * 2 + vec2<i32>(i32(s & 1u), i32(s >> 1u));
        if (xy.x < size.x && xy.y < size.y) {
            let w0 = site_at(xy) * 75u;
            let base = (lid.y * 2u + (s >> 1u)) * 20u + lid.x * 2u + (s & 1u);
            let sum = tap(w0, base, 0, -2)
                + tap(w0, base, -1, -1)
                + tap(w0, base, 0, -1)
                + tap(w0, base, 1, -1)
                + tap(w0, base, -2, 0)
                + tap(w0, base, -1, 0)
                + tap(w0, base, 0, 0)
                + tap(w0, base, 1, 0)
                + tap(w0, base, 2, 0)
                + tap(w0, base, -1, 1)
                + tap(w0, base, 0, 1)
                + tap(w0, base, 1, 1)
                + tap(w0, base, 0, 2);
            let o = textureLoad(src, xy, 0);
            let c = textureLoad(sensed, xy, 0);
            let outv = (c.rgb + (sum - c.rgb) * p.debayer) * step(1e-6, o.a);
            textureStore(dst, xy, vec4<f32>(o.rgb + (outv - o.rgb) * p.mix_amt, o.a));
        }
    }
}
