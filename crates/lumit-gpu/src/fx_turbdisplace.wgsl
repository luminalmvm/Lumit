// Turbulent displace (docs/08-EFFECTS.md §3.38): the fractal-driven warp.
// Mirrors lumit_core::fx::cpu::turbulent_displace op-for-op (§1.6: the CPU is
// the oracle). The noise itself comes from fx_noise_core.wgsl, prepended to this
// file at compile time — the same twin fx_fractal_noise.wgsl reads, which is why
// a Fractal noise and a Turbulent displace at the same settings line up.
//
// One of the effects that claim the generic Matte inside their own maths: the
// matte's luma multiplies the DISPLACEMENT, so a grey matte warps the picture
// less rather than showing a warped copy over an unwarped one. With
// `matte_on == 0` the vector is used exactly as the field gave it, and the
// result is byte-for-byte the no-matte pass.

struct Params {
    offset_axes: vec4<f32>,   // xy = field origin (raster px), zw = axis multipliers
    pin_amount: vec4<f32>,    // xy = per-axis pin flags, z = Amount (raster px), w = 1 ÷ |Amount|
    inv_size: f32,            // 1 ÷ Size, raster pixels
    z: f32,                   // depth coordinate
    gain: f32,
    lacunarity: f32,
    seed_x: u32,
    seed_y: u32,
    octaves: u32,             // 1..10
    cycle: i32,               // depth loop length in cells; 0 = no loop
    mix_amt: f32,             // 0..1, blended against the unprocessed input
    matte_on: f32,            // 1 = scale the displacement by the matte's luma
    _pad1: f32,
    bulge: f32,               // 1 = the vector is the x field's slope (Bulge)
    frame: vec4<f32>,
};

const NT_ROWS: u32 = 20u;
var<workgroup> td_push: array<vec2<f32>, 64>;

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
// Bound to `src` when there is no matte and gated by `matte_on` — a texture
// binding cannot be left empty.
@group(0) @binding(4) var matte: texture_2d<f32>;

// == cpu::matte_strength / fx_blur.wgsl's matte_k: premultiplied Rec. 709 luma,
// clamped. One reading of "how much matte is here"; the Channel pick and
// Invert happened once already, in fx_matte_prepare.wgsl.
fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

// == cpu::bilinear_edge with the Repeat policy (edge == 1): an unpinned edge
// holds its border pixel rather than fading.
fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, vec2<i32>(clamp(x, 0, size.x - 1), clamp(y, 0, size.y - 1)), 0);
}

fn bilinear_repeat(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    var c00: vec4<f32>;
    var c10: vec4<f32>;
    var c01: vec4<f32>;
    var c11: vec4<f32>;
    if (x0i >= 0 && y0i >= 0 && x0i < size.x - 1 && y0i < size.y - 1) {
        c00 = textureLoad(src, vec2<i32>(x0i, y0i), 0);
        c10 = textureLoad(src, vec2<i32>(x0i + 1, y0i), 0);
        c01 = textureLoad(src, vec2<i32>(x0i, y0i + 1), 0);
        c11 = textureLoad(src, vec2<i32>(x0i + 1, y0i + 1), 0);
    } else {
        c00 = tap(x0i, y0i, size);
        c10 = tap(x0i + 1, y0i, size);
        c01 = tap(x0i, y0i + 1, size);
        c11 = tap(x0i + 1, y0i + 1, size);
    }
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

// == cpu::spread_tap.
fn spread_tap(at: vec2<f32>, jx: vec2<f32>, jy: vec2<f32>, size: vec2<i32>) -> vec4<f32> {
    let a = jx.x * jx.x + jy.x * jy.x;
    let b = jx.x * jx.y + jy.x * jy.y;
    let c = jx.y * jx.y + jy.y * jy.y;
    let mid = (a + c) * 0.5;
    let lean = (a - c) * 0.5;
    let root = sqrt(lean * lean + b * b);
    if (!(mid + root > 1.44 && mid <= 1e9)) {
        return bilinear_repeat(at.x, at.y, size);
    }
    var e = vec2<f32>(b, root - lean);
    if (root < 0.02 * mid) {
        e = jx;
    } else if (lean >= 0.0) {
        e = vec2<f32>(root + lean, b);
    }
    e = e / sqrt(e.x * e.x + e.y * e.y);
    let long = sqrt(mid + root - 1.44);
    let short = sqrt(max(mid - root - 1.44, 0.0));
    let n = select(1.0, 2.0, short > 0.0);
    let m = clamp(ceil(long / 1.2), 2.0, 8.0 / n);
    var sum = vec4<f32>(0.0);
    for (var j = 0.0; j < n; j = j + 1.0) {
        let v = ((j + 0.5) / n - 0.5) * short;
        for (var i = 0.0; i < m; i = i + 1.0) {
            let u = ((i + 0.5) / m - 0.5) * long;
            sum = sum + bilinear_repeat(at.x + e.x * u - e.y * v, at.y + e.y * u + e.x * v, size);
        }
    }
    return sum / (n * m);
}

fn field_at(t: NcTiles, o: u32, q: vec2<f32>) -> f32 {
    let spot = nt_spot(0u, o, q);
    return nt_blend(NC_NOISE_PERLIN, nt_four(t, 0u, o, spot), spot.f);
}

@compute @workgroup_size(8, 8)
fn turbulent_displace(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let across = NcTiles(p.seed_x, NC_NOISE_PERLIN, p.octaves, p.cycle, p.z, p.lacunarity, vec2<f32>(0.0));
    let down = NcTiles(p.seed_y, NC_NOISE_PERLIN, p.octaves, p.cycle, p.z, p.lacunarity, vec2<f32>(0.0));
    let bulging = p.bulge > 0.5;
    let e = 0.05;
    let wide = select(0.0, e, bulging);
    let low = (vec2<f32>(tile.xy * 8u) + 0.5 - p.offset_axes.xy) * p.inv_size;
    let high = (vec2<f32>(tile.xy * 8u) + 7.5 - p.offset_axes.xy) * p.inv_size;
    nt_fill_slots(across, p.seed_y, 0u, select(2u, 1u, bulging), lane, min(low, high) - wide, max(low, high) + wide);
    workgroupBarrier();
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    let qx = (px - p.offset_axes.x) * p.inv_size;
    let qy = (py - p.offset_axes.y) * p.inv_size;
    let q = vec2<f32>(qx, qy);
    var n = vec2<f32>(0.0);
    var norm = 0.0;
    var amp = 1.0;
    var freq = 1.0;
    let octaves = clamp(p.octaves, 1u, 10u);
    for (var i = 0u; i < octaves; i = i + 1u) {
        if (bulging) {
            // == cpu::turbulent_bulge: the slope by central differences.
            // The plain Perlin sum: a fold's crease would tear.
            n = n + vec2<f32>(
                field_at(across, i, (q + vec2<f32>(e, 0.0)) * freq) - field_at(across, i, (q - vec2<f32>(e, 0.0)) * freq),
                field_at(across, i, (q + vec2<f32>(0.0, e)) * freq) - field_at(across, i, (q - vec2<f32>(0.0, e)) * freq)) * amp;
        } else {
            let spot = nt_spot(0u, i, q * freq);
            let two = vec2<f32>(nt_blend(NC_NOISE_PERLIN, nt_four(across, 0u, i, spot), spot.f),
                                nt_blend(NC_NOISE_PERLIN, nt_four(down, 1u, i, spot), spot.f));
            n = n + (abs(two) * 2.0 - 1.0) * amp;
        }
        norm = norm + amp;
        amp = amp * p.gain;
        freq = freq * p.lacunarity;
    }
    n = n / max(norm, 1e-6);
    if (bulging) {
        n = n * (0.25 / (2.0 * e));
    }

    // Pinning ramps the WHOLE vector to zero across the last |Amount| pixels
    // before a pinned edge, measured to the OUTERMOST PIXEL CENTRE so the border
    // row is exactly still. A lerp toward 1 rather than a branch, matching the
    // CPU reference's arithmetic.
    let ix = px - p.frame.x;
    let iy = py - p.frame.y;
    let ramp_x = clamp(min(ix - 0.5, p.frame.z - 0.5 - ix) * p.pin_amount.w, 0.0, 1.0);
    let ramp_y = clamp(min(iy - 0.5, p.frame.w - 0.5 - iy) * p.pin_amount.w, 0.0, 1.0);
    let pin_x = 1.0 + p.pin_amount.x * (ramp_x - 1.0);
    let pin_y = 1.0 + p.pin_amount.y * (ramp_y - 1.0);

    let push = n * p.offset_axes.zw * (p.pin_amount.z * pin_x * pin_y);
    td_push[lane] = push;
    workgroupBarrier();
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var k = 1.0;
    if (p.matte_on != 0.0) {
        k = matte_k(xy);
    }
    let slide = select(0.0, k, any(push != vec2<f32>(0.0)));
    let side = f32(1 - 2 * (xy.x & 1)) * slide;
    let deep = f32(1 - 2 * (xy.y & 1)) * slide;
    let v = spread_tap(vec2<f32>(px, py) + push * k,
                       vec2<f32>(1.0, 0.0) + (td_push[lane ^ 1u] - push) * side,
                       vec2<f32>(0.0, 1.0) + (td_push[lane ^ 8u] - push) * deep, size);
    let o = textureLoad(src, xy, 0);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}
