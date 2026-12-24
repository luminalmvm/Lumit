// Lens flare (docs/08-EFFECTS.md §3.27, docs/impl/lens-flare.md).
// See fx_lens_flare_trace.wgsl for the pass map; this file is split from it
// because each stage binds a different resource set.

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var flare_tex: texture_2d<f32>;
@group(0) @binding(3) var dst_tex: texture_storage_2d<rgba16float, write>;

// Bilinear tap of an rgba texture's rgb — ZERO outside the texture: a
// squeeze or scale below 1 asks for coordinates past the flare buffer, and
// clamp-addressing repeated the edge row outward. Half a texel of grace
// keeps the true border texels filtered.
fn tap_rgb(tex: texture_2d<f32>, fx_in: f32, fy_in: f32, dims: vec2<i32>) -> vec3<f32> {
    let fx = fx_in;
    let fy = fy_in;
    if (fx < -0.5 || fy < -0.5 || fx > f32(dims.x) - 0.5 || fy > f32(dims.y) - 0.5) {
        return vec3<f32>(0.0);
    }
    let x0 = clamp(i32(floor(fx)), 0, dims.x - 1);
    let y0 = clamp(i32(floor(fy)), 0, dims.y - 1);
    let x1 = min(x0 + 1, dims.x - 1);
    let y1 = min(y0 + 1, dims.y - 1);
    let tx = clamp(fx - floor(fx), 0.0, 1.0);
    let ty = clamp(fy - floor(fy), 0.0, 1.0);
    let a = textureLoad(tex, vec2<i32>(x0, y0), 0).rgb * (1.0 - tx)
        + textureLoad(tex, vec2<i32>(x1, y0), 0).rgb * tx;
    let b = textureLoad(tex, vec2<i32>(x0, y1), 0).rgb * (1.0 - tx)
        + textureLoad(tex, vec2<i32>(x1, y1), 0).rgb * tx;
    return a * (1.0 - ty) + b * ty;
}

// W3C soft-light D(d) helper (== the compositor's and Echo's).
fn flare_soft_light_d(d: vec4<f32>) -> vec4<f32> {
    let poly = ((16.0 * d - 12.0) * d + 4.0) * d;
    return select(sqrt(d), poly, d <= vec4<f32>(0.25));
}

// Combine the flare element `e` with the layer under it `d`, both
// premultiplied linear RGBA, per channel on all four -- the exact
// arithmetic order lumit_core::fx::lens_flare::flare_blend uses, so the two
// agree bit-for-bit (docs/08 1.6). Normal ignores `d` and returns the
// element on its opaque black background.
fn flare_blend(mode: u32, d: vec4<f32>, e: vec4<f32>) -> vec4<f32> {
    let one = vec4<f32>(1.0);
    if (mode == 0u) {
        return vec4<f32>(e.rgb, 1.0);
    } else if (mode == 1u) {
        return d + e;
    } else if (mode == 2u) {
        return d + e - d * e;
    } else if (mode == 3u) {
        return d * e;
    } else if (mode == 4u) {
        // Overlay = hard light with the LAYER as the switch.
        let lo = 2.0 * d * e;
        let hi = one - 2.0 * (one - d) * (one - e);
        return select(hi, lo, d <= vec4<f32>(0.5));
    } else if (mode == 5u) {
        // Soft light (W3C), source = the element, backdrop = the layer.
        let darkened = d - (one - 2.0 * e) * d * (one - d);
        let lightened = d + (2.0 * e - one) * (flare_soft_light_d(d) - d);
        return select(lightened, darkened, e <= vec4<f32>(0.5));
    } else if (mode == 6u) {
        // Hard light: the element is the switch.
        let lo = 2.0 * d * e;
        let hi = one - 2.0 * (one - d) * (one - e);
        return select(hi, lo, e <= vec4<f32>(0.5));
    } else if (mode == 7u) {
        return max(d, e);
    } else if (mode == 8u) {
        return min(d, e);
    } else if (mode == 9u) {
        return abs(d - e);
    } else if (mode == 10u) {
        return d + e - 2.0 * d * e;
    } else if (mode == 11u) {
        return max(d - e, vec4<f32>(0.0));
    }
    return max(d / max(e, vec4<f32>(1e-6)), vec4<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn combine(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src_tex));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src_tex, xy, 0);
    if (cp.intensity <= 0.0 || cp.mix_amt <= 0.0) {
        textureStore(dst_tex, xy, o);
        return;
    }
    // Whole-flare Scale plus the anamorphic squeeze (x only), both about
    // the frame centre (== lens_flare::cpu_combine).
    let cx = cp.w / 2.0;
    let cyc = cp.h / 2.0;
    let sx = cx + (f32(xy.x) + 0.5 - cx) / (cp.squeeze * cp.fscale);
    let sy = cyc + (f32(xy.y) + 0.5 - cyc) / cp.fscale;
    // Flare buffer tap (resolution-relative: Draft renders it half-size).
    // The buffer may be PADDED past the base cp.fw × cp.fh for Squeeze or
    // Scale under 1, geometry centred — the padding only adds the
    // constant border offset, zero when unpadded.
    let fdims = vec2<i32>(textureDimensions(flare_tex));
    let f = tap_rgb(
        flare_tex,
        sx / cp.w * cp.fw - 0.5 + (f32(fdims.x) - cp.fw) / 2.0,
        sy / cp.h * cp.fh - 0.5 + (f32(fdims.y) - cp.fh) / 2.0,
        fdims,
    );
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let glowing = tap_glow(pos / f32(glow_step())) + glow_points(pos);
    var d = 1.0;
    for (var i = 0u; i < 16u; i = i + 4u) {
        let depths = cp.dust_depth[i >> 2u];
        if (all(depths <= vec4<f32>(0.0))) {
            continue;
        }
        for (var j = 0u; j < 4u; j = j + 1u) {
            let depth = depths[j];
            if (depth > 0.0) {
                let s = cp.dust[i + j];
                let t = clamp((s.z - distance(pos, s.xy)) * s.w, 0.0, 1.0);
                d = d * (1.0 - depth * t * t * (3.0 - 2.0 * t));
            }
        }
    }
    let add = (f * (vec3<f32>(cp.tint_r, cp.tint_g, cp.tint_b) * d) + glowing) * cp.intensity;
    let luma = 0.2126 * add.r + 0.7152 * add.g + 0.0722 * add.b;
    // The flare element: the light this frame drew, with the
    // coverage that light implies as its alpha. Blend it with the layer,
    // then saturate alpha at 1 -- Add reduces to o + add with alpha
    // min(o.a + luma, 1), the pre-menu behaviour exactly.
    var flared = flare_blend(cp.blend, o, vec4<f32>(add, luma));
    flared.a = min(flared.a, 1.0);
    let outv = o * (1.0 - cp.mix_amt) + flared * cp.mix_amt;
    textureStore(dst_tex, xy, outv);
}
