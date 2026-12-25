struct Params {
    pupil: array<vec4<f32>, 48>,
    spherical: f32,
    split: f32,
    coma: f32,
    astig_x: f32,
    astig_y: f32,
    field: f32,
    squeeze: f32,
    mix_amt: f32,
    count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn bilinear(sx: f32, sy: f32, inv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src, samp, vec2<f32>(sx, sy) * inv, 0.0);
}

fn offset(tap: vec4<f32>, h: f32, u: vec2<f32>, spherical: f32) -> vec2<f32> {
    let px = tap.x;
    let py = tap.y;
    let rr = tap.z;
    let a = py * u.x - px * u.y;
    let b = px * u.x + py * u.y;
    let hh = h * h;
    let dx = (p.field + p.astig_x) * hh * a - 2.0 * p.coma * h * a * b;
    let dy = (p.field + p.astig_y) * hh * b - p.coma * h * (3.0 * b * b + a * a);
    return vec2<f32>(
        (spherical * rr * px + u.x * dy - u.y * dx) * p.squeeze,
        spherical * rr * py + u.y * dy + u.x * dx,
    );
}

fn plain(tap: vec4<f32>, h: f32, u: vec2<f32>, pos: vec2<f32>, inv: vec2<f32>) -> vec4<f32> {
    let off = offset(tap, h, u, p.spherical);
    return bilinear(pos.x - off.x, pos.y - off.y, inv);
}

fn split(tap: vec4<f32>, h: f32, u: vec2<f32>, pos: vec2<f32>, inv: vec2<f32>) -> vec4<f32> {
    let offr = offset(tap, h, u, p.spherical * (1.0 - p.split));
    let offg = offset(tap, h, u, p.spherical);
    let offb = offset(tap, h, u, p.spherical * (1.0 + p.split));
    let r = bilinear(pos.x - offr.x, pos.y - offr.y, inv);
    let g = bilinear(pos.x - offg.x, pos.y - offg.y, inv);
    let b = bilinear(pos.x - offb.x, pos.y - offb.y, inv);
    return vec4<f32>(r.r, g.g, b.b, g.a);
}

@compute @workgroup_size(8, 8)
fn lens_aberrations(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let fsize = vec2<f32>(size);
    let half = 0.5 * sqrt(fsize.x * fsize.x + fsize.y * fsize.y);
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let d = pos - fsize * 0.5;
    let r = sqrt(d.x * d.x + d.y * d.y);
    var u = vec2<f32>(0.0, 1.0);
    if (r > 0.0) {
        u = vec2<f32>(d.x / r, d.y / r);
    }
    let h = r / half;
    let inv = 1.0 / fsize;
    let n = min(p.count, 48u);
    var acc = vec4<f32>(0.0);
    if (p.split == 0.0) {
        var i = 0u;
        for (; i + 7u < n; i += 8u) {
            let s0 = plain(p.pupil[i], h, u, pos, inv);
            let s1 = plain(p.pupil[i + 1u], h, u, pos, inv);
            let s2 = plain(p.pupil[i + 2u], h, u, pos, inv);
            let s3 = plain(p.pupil[i + 3u], h, u, pos, inv);
            let s4 = plain(p.pupil[i + 4u], h, u, pos, inv);
            let s5 = plain(p.pupil[i + 5u], h, u, pos, inv);
            let s6 = plain(p.pupil[i + 6u], h, u, pos, inv);
            let s7 = plain(p.pupil[i + 7u], h, u, pos, inv);
            acc = acc + s0 + s1 + s2 + s3 + s4 + s5 + s6 + s7;
        }
        for (; i + 3u < n; i += 4u) {
            let s0 = plain(p.pupil[i], h, u, pos, inv);
            let s1 = plain(p.pupil[i + 1u], h, u, pos, inv);
            let s2 = plain(p.pupil[i + 2u], h, u, pos, inv);
            let s3 = plain(p.pupil[i + 3u], h, u, pos, inv);
            acc = acc + s0 + s1 + s2 + s3;
        }
    } else {
        for (var i = 0u; i + 3u < n; i += 4u) {
            let s0 = split(p.pupil[i], h, u, pos, inv);
            let s1 = split(p.pupil[i + 1u], h, u, pos, inv);
            let s2 = split(p.pupil[i + 2u], h, u, pos, inv);
            let s3 = split(p.pupil[i + 3u], h, u, pos, inv);
            acc = acc + s0 + s1 + s2 + s3;
        }
    }
    let gathered = acc / f32(max(n, 1u));
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + gathered * p.mix_amt);
}
