// Fractal noise (docs/08-EFFECTS.md §3.37): the seeded multi-octave generator.
// Mirrors lumit_core::fx::cpu::fractal_noise op-for-op (§1.6: the CPU is the
// oracle); the field itself comes from fx_noise_core.wgsl, which is prepended to
// this file at compile time and is the one WGSL twin of
// lumit_core::fx::noise — shared with fx_turbdisplace.wgsl so the generator and
// the displacer cannot drift apart.
//
// A generator: it replaces the frame edge to edge and writes opaque alpha, so
// nothing of the input's colour is read. The rotation arrives as a host-computed
// cosine/sine pair and every size as a reciprocal, so this kernel runs no
// trigonometry (WGSL's is not correctly rounded) and no division. Mix 0 is the
// bit-exact identity.

struct Params {
    cos_sin_offset: vec4<f32>,       // xy = (cos, sin) of Rotation, zw = offset (raster px)
    inv_scale_z_contrast: vec4<f32>, // xy = 1 ÷ cell size, z = depth, w = Contrast ÷ 100
    brightness: f32,                 // Brightness ÷ 100
    mix_amt: f32,                    // 0..1, blended against the unprocessed input
    gain: f32,                       // Sub influence ÷ 100
    lacunarity: f32,                 // 100 ÷ Sub scaling
    seed: u32,
    octaves: u32,                    // 1..10
    cycle: i32,                      // depth loop length in cells; 0 = no loop
    flags: u32,                      // bit 0 Perlin, bit 1 Turbulent, bit 2 Invert
    base: u32,                       // Noise type, lumit_core::fx::noise::NOISE_*
    kind: u32,                       // Fractal type, lumit_core::fx::noise::FRACTAL_*
    distortion: f32,                 // in cells of the base octave; 0 = none
    _pad1: u32,
};

const NT_ROWS: u32 = 10u;

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn field_at(at: vec2<f32>) -> vec2<f32> {
    let px = at.x - p.cos_sin_offset.z;
    let py = at.y - p.cos_sin_offset.w;
    // R(−rotation) applied to the pixel offset: the field turns, not the frame.
    let qx = px * p.cos_sin_offset.x + py * p.cos_sin_offset.y;
    let qy = py * p.cos_sin_offset.x - px * p.cos_sin_offset.y;
    return vec2<f32>(qx * p.inv_scale_z_contrast.x, qy * p.inv_scale_z_contrast.y);
}

fn lay(xy: vec2<i32>, n: f32) {
    let o = textureLoad(src, xy, 0);
    let n01 = n * 0.5 + 0.5;
    var v = clamp((n01 - 0.5) * p.inv_scale_z_contrast.w + 0.5 + p.brightness, 0.0, 1.0);
    if ((p.flags & 4u) != 0u) {
        v = 1.0 - v;
    }
    let shade = vec3<f32>(v, v, v);
    let outv = o.rgb * (1.0 - p.mix_amt) + shade * p.mix_amt;
    let outa = o.a * (1.0 - p.mix_amt) + p.mix_amt;
    textureStore(dst, xy, vec4<f32>(outv, outa));
}

@compute @workgroup_size(8, 8)
fn fractal_noise(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    // Bit 2 is this effect's own Invert and is not the field's business.
    let field = FractalField(p.seed, p.octaves, p.gain, p.lacunarity, p.flags & 3u, p.cycle);
    var at = field_at(vec2<f32>(xy) + 0.5);
    let fz = p.inv_scale_z_contrast.z;
    if (p.distortion != 0.0) {
        let dx = nc_perlin3(p.seed, 0x00d15700u, at.x, at.y, fz, p.cycle);
        let dy = nc_perlin3(p.seed, 0x00d15701u, at.x, at.y, fz, p.cycle);
        at = at + p.distortion * vec2<f32>(dx, dy);
    }
    lay(xy, nc_fractal_typed(field, p.base, p.kind, at.x, at.y, fz));
}

@compute @workgroup_size(8, 8)
fn fractal_tiles(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let tiles = NcTiles(p.seed, p.base, p.octaves, p.cycle, p.inv_scale_z_contrast.z, p.lacunarity,
                        vec2<f32>(0.7548777, 0.5698403));
    let low = vec2<f32>(tile.xy * 8u) + 0.5;
    let a = field_at(low);
    let b = field_at(low + vec2<f32>(7.0, 0.0));
    let c = field_at(low + vec2<f32>(0.0, 7.0));
    let d = field_at(low + 7.0);
    nt_fill(tiles, 0u, lane, min(min(a, b), min(c, d)), max(max(a, b), max(c, d)));
    workgroupBarrier();
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let at = field_at(vec2<f32>(xy) + 0.5);
    var sum = NcSum(0.0, 0.0, 0.0, 1.0);
    var amp = 1.0;
    var freq = 1.0;
    let octaves = clamp(p.octaves, 1u, 10u);
    for (var o = 0u; o < octaves; o = o + 1u) {
        let spot = nt_spot(0u, o, nt_place(tiles, at, o, freq));
        nc_add(&sum, p.kind, nt_blend(p.base, nt_four(tiles, 0u, o, spot), spot.f), amp);
        amp = amp * p.gain;
        freq = freq * p.lacunarity;
    }
    lay(xy, nc_total(sum, p.kind));
}
