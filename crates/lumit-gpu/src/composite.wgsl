// Layer compositing (docs/06-RENDER-PIPELINE.md render order, evaluator v0).
//
// Each layer draws as a textured quad. The vertex transform is a full 4×4
// (4×4 from day one, so 3D bolts on without a rewrite).
// Blending is premultiplied-over in LINEAR light — the whole reason the
// working format exists: light adds correctly here. A comp that blends in
// display mixes display values instead (`cut.z`, composite/display.rs).

struct LayerUniform {
    // comp pixel space → NDC, including the layer's transform.
    matrix: mat4x4<f32>,
    // x: opacity 0..1 · y: use_matte · z: matte luma (else alpha) · w: invert
    params: vec4<f32>,
    // xy: comp target size in pixels (normalises frag position to matte uv)
    // z: snapshot-blend selector (composite.rs Blend::snapshot_mode): 0 screen ·
    //    1 overlay · 2 soft light · 3 hard light · 4 lighten · 5 darken ·
    //    6 subtract · 7 colour burn · 8 linear burn · 9 darker colour ·
    //    10 colour dodge · 11 lighter colour · 12 vivid light · 13 linear light ·
    //    14 pin light · 15 hard mix · 16 difference · 17 exclusion · 18 divide ·
    //    19 hue · 20 saturation · 21 colour · 22 luminosity
    // w: 1 when the picture is premultiplied already, 0 when its alpha is straight
    target_size: vec4<f32>,
    // x: the clip z a layer cut by depth draws at, y: how many corners of
    // `piece` a piece of a layer draws, 0 for every other draw, z: 1 when the
    // target holds display values (a comp that blends in display), and for
    // fs_seed -1 to turn display values back into linear, w: same_read::kind
    cut: vec4<f32>,
    // A piece's corners in the layer's own 0..1 space, two to a row.
    piece: array<vec4<f32>, 5>,
    origin: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> layer: LayerUniform;
// Comp-space matte (a rendered layer); 1×1 white when unused.
@group(0) @binding(3) var matte: texture_2d<f32>;
// Snapshot of the accumulated comp so far (shader-computed blends read the
// destination themselves and write with blending off); 1×1 black when unused.
@group(0) @binding(4) var dst_snapshot: texture_2d<f32>;
// Layer-space mask coverage in the alpha channel (GPU-sourced layers such as
// Precomps, whose pixels never exist CPU-side); 1×1 white when unused.
@group(0) @binding(5) var layer_mask: texture_2d<f32>;

struct VsOut {
    // Invariant so a cut layer's depth comes out the same in every draw of it,
    // which is what lets the front draw find itself by an equal test.
    @builtin(position) @invariant pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // Clip w, which through the camera is the distance along its forward
    // axis over its zoom (Scene depth).
    @location(1) w: f32,
};

@vertex
fn vs_layer(@builtin(vertex_index) i: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    var c = corners[i];
    let count = u32(layer.cut.y);
    if (count >= 3u) {
        let k = i % 3u;
        let at = select(i / 3u + k, 0u, k == 0u);
        let pair = layer.piece[at / 2u];
        c = select(pair.xy, pair.zw, at % 2u == 1u);
    }
    var out: VsOut;
    out.pos = layer.matrix * vec4<f32>(c, 0.0, 1.0);
    // A constant clip z puts depth at cut.x / w: nearer is larger, and a
    // plane's depth is straight across the screen, so where two planes meet
    // is where their depths do.
    if (layer.cut.x > 0.0) {
        out.pos.z = layer.cut.x;
    }
    out.uv = c;
    out.w = out.pos.w;
    return out;
}

fn srgb_encode_c(v: vec3<f32>) -> vec3<f32> {
    let lo = v * 12.92;
    let hi = 1.055 * pow(max(v, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, v <= vec3<f32>(0.0031308));
}

fn srgb_decode_c(v: vec3<f32>) -> vec3<f32> {
    let lo = v / 12.92;
    let hi = pow((v + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, v <= vec3<f32>(0.04045));
}

// A premultiplied colour's straight colour taken to display values and back.
// Alpha is left alone, so coverage and opacity mix as a browser mixes them.
fn display_premul(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) {
        return c;
    }
    return vec4<f32>(srgb_encode_c(c.rgb / c.a) * c.a, c.a);
}

fn linear_premul(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) {
        return c;
    }
    return vec4<f32>(srgb_decode_c(c.rgb / c.a) * c.a, c.a);
}

fn soft_light_d(d: vec3<f32>) -> vec3<f32> {
    let poly = ((16.0 * d - 12.0) * d + 4.0) * d;
    return select(sqrt(d), poly, d <= vec3<f32>(0.25));
}

fn f_screen(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    return one - (one - s) * (one - d);
}
fn f_hard_light(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    return select(one - 2.0 * (one - s) * (one - d), 2.0 * s * d, s <= vec3<f32>(0.5));
}
fn f_overlay(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return f_hard_light(d, s);
}
fn f_soft_light(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    let darkened = d - (one - 2.0 * s) * d * (one - d);
    let lightened = d + (2.0 * s - one) * (soft_light_d(d) - d);
    return select(lightened, darkened, s <= vec3<f32>(0.5));
}
fn f_colour_burn(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    let base = one - min(one, (one - d) / max(s, vec3<f32>(1e-6)));
    let r = select(base, vec3<f32>(0.0), s <= vec3<f32>(0.0));
    return select(r, one, d >= one);
}
fn f_colour_dodge(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let one = vec3<f32>(1.0);
    let base = min(one, d / max(one - s, vec3<f32>(1e-6)));
    let r = select(base, one, s >= one);
    return select(r, vec3<f32>(0.0), d <= vec3<f32>(0.0));
}
fn f_linear_burn(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return clamp(s + d - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn f_linear_light(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return clamp(d + 2.0 * s - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0));
}
fn f_vivid_light(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let burn = f_colour_burn(2.0 * s, d);
    let dodge = f_colour_dodge(2.0 * s - vec3<f32>(1.0), d);
    return select(dodge, burn, s <= vec3<f32>(0.5));
}
fn f_pin_light(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let lo = min(d, 2.0 * s);
    let hi = max(d, 2.0 * s - vec3<f32>(1.0));
    return select(hi, lo, s <= vec3<f32>(0.5));
}
fn f_hard_mix(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let v = f_vivid_light(s, d);
    return select(vec3<f32>(0.0), vec3<f32>(1.0), v >= vec3<f32>(0.5));
}
fn f_difference(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return abs(s - d);
}
fn f_exclusion(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return s + d - 2.0 * s * d;
}
fn f_divide(s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return clamp(d / max(s, vec3<f32>(1e-6)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn blend_lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.3, 0.59, 0.11));
}
fn clip_colour(c: vec3<f32>) -> vec3<f32> {
    let l = blend_lum(c);
    let n = min(c.r, min(c.g, c.b));
    let x = max(c.r, max(c.g, c.b));
    var r = c;
    if (n < 0.0) {
        r = l + (r - l) * (l / max(l - n, 1e-6));
    }
    if (x > 1.0) {
        r = l + (r - l) * ((1.0 - l) / max(x - l, 1e-6));
    }
    return r;
}
fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    return clip_colour(c + (l - blend_lum(c)));
}
fn blend_sat(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
}
fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let mn = min(c.r, min(c.g, c.b));
    let mx = max(c.r, max(c.g, c.b));
    return select(vec3<f32>(0.0), (c - mn) * s / max(mx - mn, 1e-6), mx > mn);
}

// Dispatch every encoded-domain (perceptual) blend mode. `s` = source,
// `d` = destination, both in the encoded (display-referred) domain, [0,1].
fn blend_encoded(mode: f32, s: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    if (mode < 0.5) { return f_screen(s, d); }
    else if (mode < 1.5) { return f_overlay(s, d); }
    else if (mode < 2.5) { return f_soft_light(s, d); }
    else if (mode < 3.5) { return f_hard_light(s, d); }
    else if (mode < 7.5) { return f_colour_burn(s, d); }
    else if (mode < 8.5) { return f_linear_burn(s, d); }
    else if (mode < 9.5) {
        return select(d, s, blend_lum(s) < blend_lum(d));
    }
    else if (mode < 10.5) { return f_colour_dodge(s, d); }
    else if (mode < 11.5) {
        return select(d, s, blend_lum(s) > blend_lum(d));
    }
    else if (mode < 12.5) { return f_vivid_light(s, d); }
    else if (mode < 13.5) { return f_linear_light(s, d); }
    else if (mode < 14.5) { return f_pin_light(s, d); }
    else if (mode < 15.5) { return f_hard_mix(s, d); }
    else if (mode < 16.5) { return f_difference(s, d); }
    else if (mode < 17.5) { return f_exclusion(s, d); }
    else if (mode < 18.5) { return f_divide(s, d); }
    else if (mode < 19.5) {
        return set_lum(set_sat(s, blend_sat(d)), blend_lum(d));
    }
    else if (mode < 20.5) {
        return set_lum(set_sat(d, blend_sat(s)), blend_lum(d));
    }
    else if (mode < 21.5) {
        return set_lum(s, blend_lum(d));
    }
    else {
        return set_lum(d, blend_lum(s));
    }
}

fn picture(uv: vec2<f32>) -> vec4<f32> {
    var texel = textureSample(src, samp, uv);
    let eight = layer.cut.w == 2.0;
    if (SAME_READ && layer.cut.w > 0.5 && texel.a > 0.0 && (texel.a >= 1.0 || !eight)) {
        texel = texel_as_nvidia(src, samp, uv, layer.cut.w, texel);
    }
    if (layer.target_size.w > 0.5 || texel.a <= 0.0 || texel.a >= 1.0) {
        return texel;
    }
    let last = vec2<i32>(textureDimensions(src)) - 1;
    let at = uv * vec2<f32>(textureDimensions(src)) - 0.5;
    let low = vec2<i32>(floor(at));
    let part = at - floor(at);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let corner = vec2<i32>(i & 1, i >> 1u);
        var c = textureLoad(src, clamp(low + corner, vec2<i32>(0), last), 0);
        if (SAME_READ && eight) {
            c = vec4<f32>(srgb_as_nvidia(c.rgbb).rgb, c.a);
        }
        let w = select(1.0 - part, part, corner == vec2<i32>(1));
        sum += vec4<f32>(c.rgb * c.a, c.a) * w.x * w.y;
    }
    return vec4<f32>(sum.rgb / max(sum.a, 1e-6), texel.a);
}

// Snapshot blends (docs/06-RENDER-PIPELINE.md §blend domains): the fragment
// reads the accumulated comp itself and writes the finished value (fixed-
// function blending off). The perceptual set (T24) runs encoded —
// encode both sides, apply the formula, decode. Lighten/Darken/Subtract are
// domain-invariant and run directly in linear.
@fragment
fn fs_layer_snapshot(in: VsOut) -> @location(0) vec4<f32> {
    let sampled = picture(in.uv);
    // The formulas want the colour itself, however the picture stores it.
    let texel = vec4<f32>(
        select(sampled.rgb, sampled.rgb / max(sampled.a, 1e-6), layer.target_size.w > 0.5),
        sampled.a,
    );
    var a = texel.a * layer.params.x * textureSample(layer_mask, samp, in.uv).a;
    let comp_uv = in.pos.xy / layer.target_size.xy;
    if (layer.params.y > 0.5) {
        let m = textureSample(matte, samp, comp_uv);
        var strength = m.a;
        if (layer.params.z > 0.5) {
            // Luma matte: Rec.709 Y of the sRGB-ENCODED signal (perceptual luma,
            // matching After Effects), not of linear light (docs/06 §3.5a).
            strength = dot(
                srgb_encode_c(clamp(m.rgb, vec3<f32>(0.0), vec3<f32>(1.0))),
                vec3<f32>(0.2126, 0.7152, 0.0722),
            );
        }
        if (layer.params.w > 0.5) {
            strength = 1.0 - strength;
        }
        a = a * clamp(strength, 0.0, 1.0);
    }
    let dst = textureSample(dst_snapshot, samp, comp_uv);
    let mode = layer.target_size.z;
    let light = mode < 0.5 || (mode >= 3.5 && mode < 4.5) || (mode >= 10.5 && mode < 11.5);
    let whole = light || dst.a >= 1.0;
    let under = select(dst.rgb / max(dst.a, 1e-6), dst.rgb, whole || dst.a <= 0.0);
    // A target of display values already holds what the formulas want, so
    // every mode, the linear three too, works on display values there.
    let display = layer.cut.z > 0.5;
    let own = select(texel.rgb, srgb_encode_c(texel.rgb), display);
    var blended: vec3<f32>;
    if (mode >= 3.5 && mode < 4.5) {
        blended = max(own, under);
    } else if (mode >= 4.5 && mode < 5.5) {
        blended = min(own, under);
    } else if (mode >= 5.5 && mode < 6.5) {
        blended = max(under - own, vec3<f32>(0.0));
    } else if (display) { // the perceptual set, on display values as they are
        let one = vec3<f32>(1.0);
        let zero = vec3<f32>(0.0);
        blended = blend_encoded(mode, clamp(own, zero, one), clamp(under, zero, one));
    } else {
        let s_enc = srgb_encode_c(clamp(texel.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
        let d_enc = srgb_encode_c(clamp(under, vec3<f32>(0.0), vec3<f32>(1.0)));
        blended = srgb_decode_c(blend_encoded(mode, s_enc, d_enc));
    }
    let shown = select(mix(own, blended, max(dst.a, 0.0)), blended, whole);
    let rgb = mix(dst.rgb, shown, a);
    let out_a = a + dst.a * (1.0 - a);
    return vec4<f32>(rgb, out_a);
}

@fragment
fn fs_layer(in: VsOut) -> @location(0) vec4<f32> {
    return layer_colour(in);
}

// A cut layer's own depth, laid down wherever any of it shows, so the nearest
// layer at each pixel is known before any colour is drawn.
@fragment
fn fs_layer_cut(in: VsOut) -> @location(0) vec4<f32> {
    if (layer_colour(in).a <= 0.0) {
        discard;
    }
    return vec4<f32>(0.0);
}

fn layer_colour(in: VsOut) -> vec4<f32> {
    let texel = picture(in.uv);
    // Premultiplied output, opacity folded in. `k` is everything but the
    // picture's own alpha, which a premultiplied picture's colour already has.
    var k = layer.params.x * textureSample(layer_mask, samp, in.uv).a;
    var a = texel.a * k;
    if (layer.params.y > 0.5) {
        let comp_uv = in.pos.xy / layer.target_size.xy;
        let m = textureSample(matte, samp, comp_uv);
        var strength = m.a;
        if (layer.params.z > 0.5) {
            // Luma matte: Rec.709 Y of the sRGB-ENCODED signal (perceptual luma,
            // matching After Effects), not of linear light (docs/06 §3.5a).
            strength = dot(
                srgb_encode_c(clamp(m.rgb, vec3<f32>(0.0), vec3<f32>(1.0))),
                vec3<f32>(0.2126, 0.7152, 0.0722),
            );
        }
        if (layer.params.w > 0.5) {
            strength = 1.0 - strength;
        }
        a = a * clamp(strength, 0.0, 1.0);
        k = k * clamp(strength, 0.0, 1.0);
    }
    let out = vec4<f32>(texel.rgb * select(a, k, layer.target_size.w > 0.5), a);
    if (layer.cut.z > 0.5) {
        return display_premul(out);
    }
    return out;
}

// Scene depth: how far this layer's pixel is from the camera, metres, where
// the layer covers at least half of it. `target_size.w` is metres per unit of
// clip w, counted from a clip w of `target_size.z`. Hard edged, the way a
// depth pass is, so a soft edge never reads as half way between two distances.
// With `params.y` set it writes as far as a half float goes instead, which
// clears what a later run covers.
@fragment
fn fs_layer_depth(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(src, samp, in.uv);
    let a = texel.a * layer.params.x * textureSample(layer_mask, samp, in.uv).a;
    if (a < 0.5) {
        discard;
    }
    let m = select(
        (in.w - layer.target_size.z) * layer.target_size.w,
        65504.0,
        layer.params.y > 0.5,
    );
    return vec4<f32>(m, m, m, 1.0);
}

// The adjustment-layer seed, drawn rather than copied (docs/impl/anti-aliasing.md,
// trap 1). `copy_texture_to_texture` cannot cross sample counts, so when the
// composite target is multisampled the previous stage's pixels arrive as a
// full-frame draw instead. `textureLoad` at the fragment's own pixel — never a
// filtered sample — is what keeps it an exact copy of the seed: with no
// resampling the seeded path stays bit-identical to the copy it replaces.
// A full-frame quad covers every sample of every pixel, so all the samples of a
// pixel take the one value and the resolve gives it back unchanged.
//
// A comp that blends in display seeds its target with display values, and
// draws them back to linear the same way once its layers are in.
@fragment
fn fs_seed(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureLoad(src, vec2<i32>(in.pos.xy), 0);
    if (layer.cut.z > 0.5) {
        return display_premul(c);
    }
    if (layer.cut.z < -0.5) {
        return linear_premul(c);
    }
    return c;
}

// fp32 accumulation (docs/06 §4). The combine sums its weighted premultiplied
// sub-frames in an Rgba32Float target, so a still scene averages back to itself
// bit-for-bit (an fp16 target rounds the 0.75·v partial sum and drifts a LSB on
// fractional coverage). Each pass reads the running sum (accum_prev, an
// unfilterable float read by textureLoad — never sampled) and adds up to four
// sub-frames, weighed by params; the host ping-pongs two fp32 targets.
@group(0) @binding(6) var accum_prev: texture_2d<f32>;
@group(0) @binding(7) var second: texture_2d<f32>;
@group(0) @binding(8) var third: texture_2d<f32>;
@group(0) @binding(9) var fourth: texture_2d<f32>;

@fragment
fn fs_accumulate_f32(in: VsOut) -> @location(0) vec4<f32> {
    var sum = textureLoad(accum_prev, vec2<i32>(in.pos.xy), 0);
    sum += textureSample(src, samp, in.uv) * layer.params.x;
    sum += textureSample(second, samp, in.uv) * layer.params.y;
    sum += textureSample(third, samp, in.uv) * layer.params.z;
    return sum + textureSample(fourth, samp, in.uv) * layer.params.w;
}

@fragment
fn fs_copy_f32(in: VsOut) -> @location(0) vec4<f32> {
    return layer.params.x * textureLoad(accum_prev, vec2<i32>(in.pos.xy), 0);
}

// Per-layer motion blur (docs/06 §4) sums its sub-frame placements the same way,
// but each placement is a TRANSFORMED quad, not a full-frame one — so it can't
// carry the running sum through pixels it doesn't cover. Instead each placement
// is rendered at FULL alpha into a cleared fp16 temp (this pass's `src`, 0
// outside the quad) and this full-frame pass adds `weight · temp` to the fp32
// running sum. The 1/N weight is applied HERE, in f32 — baking it into the fp16
// temp first would round each contribution and lose the bit-exact still-scene
// identity. `weight` rides in params.x.
@fragment
fn fs_add_f32(in: VsOut) -> @location(0) vec4<f32> {
    let coord = vec2<i32>(in.pos.xy);
    return textureLoad(accum_prev, coord, 0) + layer.params.x * textureLoad(src, coord, 0);
}
