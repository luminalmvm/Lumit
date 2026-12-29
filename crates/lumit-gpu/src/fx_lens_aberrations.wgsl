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
    half: f32,
    levels: u32,
    _pad0: u32,
    copies_per_px: vec2<f32>,
    _pad1: vec2<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var copies: texture_2d<f32>;

fn halvings_to_match_tap_gaps(tap: vec4<f32>, h: f32, across: vec2<f32>, spherical: f32) -> vec4<f32> {
    let x = vec4<f32>(-across.y, across.x, across.y, -across.x);
    let y = vec4<f32>(across, -across);
    let k = 2.0 * p.coma * h;
    let xx = spherical * (tap.z + 2.0 * x * x) + (p.field + p.astig_x) * h * h - k * y;
    let yy = spherical * (tap.z + 2.0 * y * y) + (p.field + p.astig_y) * h * h - 3.0 * k * y;
    let xy = 2.0 * spherical * x * y - k * x;
    let spread = abs(xx * yy - xy * xy) * (p.squeeze * 3.1415927 / f32(p.count));
    let blur = 0.5 * log2(max(spread, vec4<f32>(1.0)));
    let one_copy_near_whole = clamp(2.0 * fract(blur) - 0.5, vec4<f32>(0.0), vec4<f32>(1.0));
    return floor(blur) + one_copy_near_whole;
}

fn quad(tap: vec4<f32>, h: f32, u: vec2<f32>, spherical: f32, pos: vec2<f32>, level: vec4<f32>) -> vec4<f32> {
    let one = p.copies_per_px;
    let squash = vec2<f32>(p.squeeze, 1.0) * one;
    let a = tap.xy;
    let b = vec2<f32>(-tap.y, tap.x);
    let f = (p.field + vec2<f32>(p.astig_x, p.astig_y)) * (h * h);
    let near = spherical * tap.z + f.x;
    let tilt = f.y - f.x;
    let across = vec2<f32>(dot(a, u), dot(b, u));
    let sa = (a * near + u * (tilt * across.x)) * squash;
    let sb = (b * near + u * (tilt * across.y)) * squash;
    let bent = p.coma * h * squash;
    let mid = pos * one + tap.z * u * bent;
    let even_a = mid + 2.0 * across.x * a * bent;
    let even_b = mid + 2.0 * across.y * b * bent;
    return textureSampleLevel(copies, samp, even_a - sa, level.x) + textureSampleLevel(copies, samp, even_b - sb, level.y)
        + textureSampleLevel(copies, samp, even_a + sa, level.z) + textureSampleLevel(copies, samp, even_b + sb, level.w);
}

struct Place {
    h: f32,
    outward: vec2<f32>,
};

fn place(pos: vec2<f32>, size: vec2<i32>) -> Place {
    let d = pos - vec2<f32>(size) * 0.5;
    let r = sqrt(d.x * d.x + d.y * d.y);
    if (r > 0.0) {
        return Place(r / p.half, d / r);
    }
    return Place(0.0, vec2<f32>(0.0, 1.0));
}

const TILE: u32 = 8u;
const HUES: u32 = 3u;

var<workgroup> tile_levels: array<vec4<f32>, 36>;

fn spherical_of(hue: u32) -> f32 {
    return p.spherical * (1.0 + p.split * (f32(hue) - 1.0));
}

@compute @workgroup_size(TILE, TILE)
fn lens_aberrations(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let size = vec2<i32>(textureDimensions(src));
    let quads = min(p.count, 48u) / 4u;
    if (li < quads * HUES) {
        let mid = place((vec2<f32>(wid.xy) + 0.5) * f32(TILE), size);
        let tap = p.pupil[li / HUES * 4u];
        let across = vec2<f32>(dot(tap.xy, mid.outward), dot(vec2<f32>(-tap.y, tap.x), mid.outward));
        tile_levels[li] = halvings_to_match_tap_gaps(tap, mid.h, across, spherical_of(li % HUES));
    }
    workgroupBarrier();
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let at = place(pos, size);
    var acc = vec4<f32>(0.0);
    for (var i = 0u; i < quads; i++) {
        let tap = p.pupil[i * 4u];
        let g = quad(tap, at.h, at.outward, p.spherical, pos, tile_levels[i * HUES + 1u]);
        if (p.split == 0.0) {
            acc += g;
        } else {
            let r = quad(tap, at.h, at.outward, spherical_of(0u), pos, tile_levels[i * HUES]);
            let b = quad(tap, at.h, at.outward, spherical_of(2u), pos, tile_levels[i * HUES + 2u]);
            acc += vec4<f32>(r.r, g.g, b.b, g.a);
        }
    }
    let gathered = acc / f32(max(quads, 1u) * 4u);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + gathered * p.mix_amt);
}
