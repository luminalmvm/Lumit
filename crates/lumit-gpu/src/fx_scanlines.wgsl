// Scanlines — standalone periodic darken (docs/08-EFFECTS.md §3.12, split
// out of the old combined Glitch effect: one of three now-separate
// one-thing effects, alongside Block glitch and Datamosh). Mirrors
// lumit_core::fx::cpu::scanlines op-for-op (§1.6: the CPU is the oracle).
// Pointwise — the output pixel needs only the same input pixel, no hash and
// no neighbour sample (`Roi::Exact`, tighter than Block glitch's
// full-frame).

struct Params {
    intensity: f32,  // 0..1: how dark the dark lines get (1 = black)
    period: f32,     // raster px: the scanline pitch
    roll_px: f32,    // the scanline pattern's pixel offset this frame
    interlace: u32,  // 1 = alternate which half darkens on odd periods
    mix_amt: f32,    // 0..1, blended against the unprocessed input
    matte_on: f32,   // 1 = the matte widens Line period
    span: f32,       // full-size rows one row of this raster covers
    top: f32,        // where the layer starts, raster px
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

// The Matte (docs/08 §2.6), bound for every kernel on this layout and
// read only under `matte_on` — bound to `src` when there is none, since a
// texture binding cannot be left empty.
@group(0) @binding(4) var matte: texture_2d<f32>;

// This pixel's matte strength (== cpu::matte_strength): premultiplied Rec. 709
// luma, clamped. The Channel pick and Invert already happened, once, at the
// seam (fx_matte_prepare.wgsl).
fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn scanlines(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    // Neutral short-circuit (== the CPU reference's early return).
    if (p.intensity == 0.0) {
        textureStore(dst, xy, o);
        return;
    }

    var period = max(p.period, 1.0 / p.span);
    // The matte widens Line period to period / k, floored at
    // cpu::SCANLINES_MIN_K so black is lines too far apart to see
    // (== cpu::scanlines_matted). Intensity is untouched.
    var clear = false;
    if (p.matte_on != 0.0) {
        let k = matte_k(xy);
        clear = k <= 1e-4;
        period = period / max(k, 1e-4);
    }
    // == effects::scanlines::lit.
    var band = 1.0;
    if (!clear) {
        let n = clamp(ceil(p.span - 0.01), 1.0, 16.0);
        var lit = 0.0;
        for (var j = 0u; j < u32(n); j = j + 1u) {
            var at = f32(xy.y) + 0.5;
            var nudge = 0.0;
            if (p.span > 1.0) {
                let row = floor((f32(xy.y) - p.top + (f32(j) + 0.5) / n) * p.span) + 0.5;
                at = row / p.span + p.top;
                nudge = 1e-4;
            }
            let turns = (at + p.roll_px) / period;
            let cell = turns + max(nudge, abs(turns) * 5e-7);
            // WGSL's % is truncated (can be negative), so the parity is its size.
            let odd = abs(i32(floor(cell)) % 2) != 0;
            if ((cell - floor(cell) < 0.5) != (p.interlace == 1u && odd)) {
                lit = lit + 1.0;
            }
        }
        band = lit / n;
    }
    let eff_mult = 1.0 - p.intensity * (1.0 - band);
    let darkened = vec4<f32>(o.r * eff_mult, o.g * eff_mult, o.b * eff_mult, o.a);

    textureStore(dst, xy, mix(o, darkened, p.mix_amt));
}
