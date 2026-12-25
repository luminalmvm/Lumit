// Echo / trails (docs/08 §3.13) and Time loop. Working colour is premultiplied
// linear, so scaling a neighbour by its weight (rgb AND alpha) is the correct
// way to fade an echo. One pass folds in up to four neighbours; more take more
// passes, the trail so far carried between them.

@group(0) @binding(0) var current: texture_2d<f32>;
@group(0) @binding(1) var frame_1: texture_2d<f32>;
@group(0) @binding(2) var frame_2: texture_2d<f32>;
@group(0) @binding(3) var frame_3: texture_2d<f32>;
@group(0) @binding(4) var frame_4: texture_2d<f32>;
@group(0) @binding(5) var so_far: texture_2d<f32>;
@group(0) @binding(6) var matte: texture_2d<f32>;
@group(0) @binding(7) var dst: texture_storage_2d<rgba16float, write>;

struct Params {
    weights: vec4<f32>,
    frames_back: vec4<i32>,
    count: u32,
    // Combine (FX-17, T21), mirroring cpu::echo_blend op-for-op: 0 = Behind,
    // 1 = In front, 2 = Add, 3 = Screen, 4 = Multiply, 5 = Overlay,
    // 6 = Soft light, 7 = Hard light, 8 = Lighten, 9 = Darken, 10 = Difference,
    // 11 = Exclusion, 12 = Subtract, 13 = Divide.
    mode: u32,
    start: f32,
    mix_amt: f32,
    // 1 = the matte scales Decay per pixel, or the whole split under mode 15.
    matte_on: u32,
    going_on: u32,
    more_to_come: u32,
    replace: u32,
    // How much of each frame's red, green and blue Split colours (mode 15) takes.
    shares: array<vec4<f32>, 4>,
}
@group(0) @binding(8) var<uniform> params: Params;

// This pixel's matte strength (== cpu::matte_strength): premultiplied Rec. 709
// luma, clamped. The Channel pick and Invert already happened, once, at the
// seam (fx_matte_prepare.wgsl).
fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

fn neighbour(i: u32, xy: vec2<i32>) -> vec4<f32> {
    switch i {
        case 0u: { return textureLoad(frame_1, xy, 0); }
        case 1u: { return textureLoad(frame_2, xy, 0); }
        case 2u: { return textureLoad(frame_3, xy, 0); }
        default: { return textureLoad(frame_4, xy, 0); }
    }
}

fn echo_soft_light_d(d: vec4<f32>) -> vec4<f32> {
    let poly = ((16.0 * d - 12.0) * d + 4.0) * d;
    return select(sqrt(d), poly, d <= vec4<f32>(0.25));
}

// Fold the weighted neighbour tap `n` into the accumulator `a` (both
// premultiplied linear RGBA), per channel — the exact arithmetic order
// cpu::echo_blend uses, so the two agree bit-for-bit (§1.6).
fn echo_blend(mode: u32, a: vec4<f32>, n: vec4<f32>) -> vec4<f32> {
    let one = vec4<f32>(1.0);
    if (mode == 0u) {
        return a + n * (1.0 - a.a);
    } else if (mode == 1u) {
        return n + a * (1.0 - n.a);
    } else if (mode == 2u) {
        return a + n;
    } else if (mode == 3u) {
        return a + n - a * n;
    } else if (mode == 4u) {
        return a * n;
    } else if (mode == 5u) {
        // Overlay = hard light with the accumulator as the switch.
        let lo = 2.0 * a * n;
        let hi = one - 2.0 * (one - a) * (one - n);
        return select(hi, lo, a <= vec4<f32>(0.5));
    } else if (mode == 6u) {
        // Soft light (W3C), s = n, d = a.
        let darkened = a - (one - 2.0 * n) * a * (one - a);
        let lightened = a + (2.0 * n - one) * (echo_soft_light_d(a) - a);
        return select(lightened, darkened, n <= vec4<f32>(0.5));
    } else if (mode == 7u) {
        // Hard light: the echo is the switch.
        let lo = 2.0 * a * n;
        let hi = one - 2.0 * (one - a) * (one - n);
        return select(hi, lo, n <= vec4<f32>(0.5));
    } else if (mode == 8u) {
        return max(a, n);
    } else if (mode == 9u) {
        return min(a, n);
    } else if (mode == 10u) {
        return abs(a - n);
    } else if (mode == 11u) {
        return a + n - 2.0 * a * n;
    } else if (mode == 12u) {
        return max(a - n, vec4<f32>(0.0));
    }
    return max(a / max(n, vec4<f32>(1e-6)), vec4<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn echo(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(current);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let p = vec2<i32>(gid.xy);
    let cur = textureLoad(current, p, 0);
    var trail = cur * params.start;
    if (params.going_on != 0u) {
        trail = textureLoad(so_far, p, 0);
    }
    var k = 1.0;
    if (params.matte_on != 0u) {
        k = matte_k(p);
    }
    let split = params.mode == 15u;
    for (var i = 0u; i < params.count; i++) {
        if (split) {
            let n = neighbour(i, p);
            let rgb = trail.rgb + (n.rgb - trail.rgb) * params.shares[i].rgb;
            trail = vec4<f32>(rgb, max(trail.a, n.a));
            continue;
        }
        var weight = params.weights[i];
        // Scaling decay by k scales the echo n frames back by k^n: the running
        // product cpu::echo_matted spells. An echo the matte has taken to zero
        // is SKIPPED, because it is not a no-op under every combine mode
        // (Multiply by nothing is black).
        if (k < 1.0) {
            for (var j = 0; j < params.frames_back[i]; j++) {
                weight = weight * k;
            }
            if (weight <= 0.0) {
                continue;
            }
        }
        trail = echo_blend(params.mode, trail, neighbour(i, p) * weight);
        trail.a = min(trail.a, 1.0);
    }
    if (params.more_to_come == 0u) {
        trail = mix(cur, trail, params.mix_amt * select(1.0, k, split));
    }
    textureStore(dst, p, trail);
}

// Time loop: frame_1, faded with frame_2 by weights.x while a crossfade runs,
// laid in front of the current frame or put in its place.
@compute @workgroup_size(8, 8)
fn time_loop(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(current);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let p = vec2<i32>(gid.xy);
    let cur = textureLoad(current, p, 0);
    var looped = textureLoad(frame_1, p, 0);
    if (params.weights.x > 0.0) {
        looped = mix(looped, textureLoad(frame_2, p, 0), params.weights.x);
    }
    if (params.replace == 0u) {
        looped = echo_blend(1u, cur, looped);
    }
    textureStore(dst, p, mix(cur, looped, params.mix_amt));
}
