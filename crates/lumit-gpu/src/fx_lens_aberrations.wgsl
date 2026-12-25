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

fn bilinear(at: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src, samp, at, 0.0);
}

fn quad(tap: vec4<f32>, h: f32, u: vec2<f32>, spherical: f32, pos: vec2<f32>, inv: vec2<f32>) -> vec4<f32> {
    let squash = vec2<f32>(p.squeeze, 1.0) * inv;
    let a = tap.xy;
    let b = vec2<f32>(-tap.y, tap.x);
    let hh = h * h;
    let near = spherical * tap.z + (p.field + p.astig_x) * hh;
    let tilt = (p.astig_y - p.astig_x) * hh;
    let across = vec2<f32>(dot(a, u), dot(b, u));
    let odd_a = a * near + u * (tilt * across.x);
    let odd_b = b * near + u * (tilt * across.y);
    let even_a = pos * inv + (2.0 * across.x * a + tap.z * u) * (p.coma * h) * squash;
    let even_b = pos * inv + (2.0 * across.y * b + tap.z * u) * (p.coma * h) * squash;
    let sa = odd_a * squash;
    let sb = odd_b * squash;
    return bilinear(even_a - sa) + bilinear(even_b - sb) + bilinear(even_a + sa) + bilinear(even_b + sb);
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
    for (var i = 0u; i + 3u < n; i += 4u) {
        let tap = p.pupil[i];
        let g = quad(tap, h, u, p.spherical, pos, inv);
        if (p.split == 0.0) {
            acc += g;
        } else {
            let r = quad(tap, h, u, p.spherical * (1.0 - p.split), pos, inv);
            let b = quad(tap, h, u, p.spherical * (1.0 + p.split), pos, inv);
            acc += vec4<f32>(r.r, g.g, b.b, g.a);
        }
    }
    let gathered = acc / f32(max(n, 1u));
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + gathered * p.mix_amt);
}
