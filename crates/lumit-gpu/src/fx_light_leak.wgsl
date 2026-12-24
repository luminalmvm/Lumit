// Light leak: a soft band of light, broken up by two layers of drifting value
// noise, screened onto the premultiplied picture. Mirrors
// lumit_core::fx::effects::light_leak op-for-op (the CPU is the oracle). The
// noise core is prepended.

struct Params {
    normal: vec2<f32>,    // the band's normal over its width
    centre: vec2<f32>,    // the picture's centre, pixels
    z: vec2<f32>,         // the depth of the coarse and the fine noise
    inv_h: f32,           // one over the picture's height
    seed: u32,
    colour: vec4<f32>,    // the heart's light times Amount; .w is the mix
    colour_2: vec4<f32>,  // the fringe's light times Amount
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

var<workgroup> ll_first: array<vec3<i32>, 2>;
var<workgroup> ll_corners: array<f32, 32>;

fn uv_at(xy: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(xy) + 0.5 - p.centre) * p.inv_h;
}

fn corner(channel: u32, cell: vec2<i32>) -> f32 {
    let h = nc_fold(nc_fold(nc_splitmix32(p.seed ^ channel), cell.x), cell.y);
    let z = floor(p.z[channel]);
    let near = nc_unit(nc_fold(h, i32(z)));
    return near + (nc_unit(nc_fold(h, i32(z) + 1)) - near) * nc_smooth3(p.z[channel] - z);
}

fn fill(lane: u32, tile: vec2<u32>) {
    if (lane >= 32u) {
        return;
    }
    let c = lane / 16u;
    let k = lane % 16u;
    let times = select(2.0, 5.0, c == 1u);
    let start = floor(uv_at(tile * 8u) * times);
    let last = floor(uv_at(tile * 8u + 7u) * times);
    let first = vec2<i32>(start);
    if (k == 0u) {
        ll_first[c] = vec3<i32>(first, i32(all(last - start < vec2<f32>(3.0))));
    }
    ll_corners[lane] = corner(c, first + vec2<i32>(i32(k % 4u), i32(k / 4u)));
}

fn noise(c: u32, at: vec2<f32>) -> f32 {
    let first = ll_first[c];
    if (first.z == 0) {
        return nc_value3(p.seed, c, at.x, at.y, p.z[c], 0);
    }
    let whole = floor(at);
    let cell = vec2<i32>(whole) - first.xy;
    let k = c * 16u + u32(cell.y * 4 + cell.x);
    let f = at - whole;
    let s = f * f * (3.0 - 2.0 * f);
    let a = ll_corners[k];
    let b = ll_corners[k + 4u];
    let top = a + (ll_corners[k + 1u] - a) * s.x;
    let v = top + (b + (ll_corners[k + 5u] - b) * s.x - top) * s.y;
    return v * 2.0 - 1.0;
}

fn light(xy: vec2<u32>) -> f32 {
    let at = uv_at(xy);
    let g = at.x * p.normal.x + at.y * p.normal.y;
    let band = exp(-(g * g));
    let n1 = noise(0u, at * 2.0);
    let n2 = noise(1u, at * 5.0);
    return clamp(band * (0.55 + 0.9 * n1) + 0.35 * n2 * band, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn light_leak(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    fill(lane, tile.xy);
    workgroupBarrier();
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let px = textureLoad(src, xy, 0);
    let l = light(gid.xy);
    let leak = (p.colour_2.rgb + (p.colour.rgb - p.colour_2.rgb) * l) * l;
    let rgb = px.rgb + p.colour.w * leak * max(vec3<f32>(px.a) - px.rgb, vec3<f32>(0.0));
    textureStore(dst, xy, vec4<f32>(rgb, px.a));
}
