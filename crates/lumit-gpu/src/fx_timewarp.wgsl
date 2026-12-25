// Timewarp: the picture between two moments of the input. Mirrors
// lumit_core::fx::effects::timewarp's CPU oracle step for step (the CPU is the
// oracle): a crossfade, or the frame made from the motion between them, after
// lumit-flow's own synthesis.
//
// The motion stays at the size it was measured at (fw by fh) and is read with
// its vectors scaled to the picture, so nothing is brought up to full size
// first. in_between.wgsl is pasted ahead of this text.
//
// Every pass binds the same six slots; a pass that does not read one is
// handed another texture there, since a binding cannot be left empty.

struct Params {
    phase: f32,   // 0..1, from the first moment towards the second
    mix_amt: f32, // tw_mix only: 0..1 towards b
    w: u32,       // the picture
    h: u32,
    fw: u32,      // the motion
    fh: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var a: texture_2d<f32>;
@group(0) @binding(1) var b: texture_2d<f32>;
// x, y the motion in measured pixels, z how far it is trusted (0..1).
@group(0) @binding(2) var fwd: texture_2d<f32>;
@group(0) @binding(3) var bwd: texture_2d<f32>;
@group(0) @binding(4) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(5) var<uniform> P: Params;

fn picture_at(which: u32, at: vec2i) -> vec4f {
    let q = clamp(at, vec2i(0), vec2i(i32(P.w), i32(P.h)) - 1);
    if (which == 0u) {
        return textureLoad(a, q, 0);
    }
    return textureLoad(b, q, 0);
}

fn brightness(c: vec4f) -> f32 {
    return sqrt(max(dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722)), 0.0));
}

fn motion_size() -> vec2f {
    return vec2f(f32(P.fw), f32(P.fh));
}

fn measured(which: u32, at: vec2i) -> vec3f {
    let q = clamp(at, vec2i(0), vec2i(i32(P.fw), i32(P.fh)) - 1);
    if (which == 0u) {
        return textureLoad(fwd, q, 0).xyz;
    }
    return textureLoad(bwd, q, 0).xyz;
}

fn measured_at(which: u32, at: vec2f) -> vec3f {
    let held = clamp(at, vec2f(0.0), motion_size() - 1.0);
    let q = vec2i(floor(held));
    let t = held - floor(held);
    let top = mix(measured(which, q), measured(which, q + vec2i(1, 0)), t.x);
    let low = mix(measured(which, q + vec2i(0, 1)), measured(which, q + vec2i(1, 1)), t.x);
    return mix(top, low, t.y);
}

fn motion_at(which: u32, at: vec2f) -> vec2f {
    return measured_at(which, at).xy;
}

fn trust_at(which: u32, at: vec2f) -> f32 {
    return measured_at(which, at).z;
}

// How many picture pixels a measured pixel is.
fn scale() -> f32 {
    return f32(P.w) / f32(max(P.fw, 1u));
}

@compute @workgroup_size(8, 8)
fn tw_mix(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let q = vec2<i32>(gid.xy);
    let o = textureLoad(a, q, 0);
    textureStore(dst, q, o + (textureLoad(b, q, 0) - o) * P.mix_amt);
}

// Both moments carried along the motion that passes through each pixel, each
// left out where it does not show it; where neither does, the crossfade.
@compute @workgroup_size(8, 8)
fn tw_synth(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let q = vec2<i32>(gid.xy);
    let here = vec2<f32>(gid.xy);
    let s = scale();
    let made = in_between((here + 0.5) / s - 0.5, here, s, vec2f(f32(P.w), f32(P.h)), P.phase, false);
    let plain = mix(textureLoad(a, q, 0), textureLoad(b, q, 0), P.phase);
    textureStore(dst, q, mix(plain, made.picture, made.sure));
}

// The forward motion at the picture's size, in picture pixels, for the
// motion blur.
@compute @workgroup_size(8, 8)
fn tw_field(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let s = scale();
    let f = measured_at(0u, (vec2<f32>(gid.xy) + 0.5) / s - 0.5);
    textureStore(dst, vec2<i32>(gid.xy), vec4<f32>(f.xy * s, f.z, 0.0));
}
