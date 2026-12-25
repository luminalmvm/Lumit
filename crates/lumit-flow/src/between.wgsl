struct SP {
    w: u32,
    h: u32,
    fw: u32,
    fh: u32,
    phi: f32,
    occ_mode: u32,
    fallback: u32,
    hud_on: u32,
    words: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(0) var<uniform> P: SP;
@group(0) @binding(3) var both: texture_2d<f32>;
@group(0) @binding(4) var<storage, read_write> rough: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> masks: array<u32>;

const OCC_ABS: f32 = 1.5;
const OCC_REL: f32 = 0.05;
const HUD_STATIC_LO: f32 = 0.25;
const HUD_STATIC_HI: f32 = 1.0;
const HUD_TEX_LO: f32 = 0.02;
const HUD_TEX_HI: f32 = 0.08;

fn brightness(c: vec4f) -> f32 {
    let luma = dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
    return select(luma, sqrt(max(luma, 0.0)), P.words == 0u || P.words == 4u);
}

fn motion_size() -> vec2f {
    return vec2f(f32(P.fw), f32(P.fh));
}

fn picture_size() -> vec2f {
    return vec2f(f32(P.w), f32(P.h));
}

fn picture_at(which: u32, at: vec2i) -> vec4f {
    let q = vec2u(clamp(at, vec2i(0), vec2i(i32(P.w), i32(P.h)) - 1));
    return texel(which, q.x, q.y);
}

fn motion(which: u32, at: vec2i) -> vec2f {
    let m = textureLoad(both, clamp(at, vec2i(0), vec2i(i32(P.fw), i32(P.fh)) - 1), 0);
    return select(m.zw, m.xy, which == 0u);
}

fn motion_at(which: u32, at: vec2f) -> vec2f {
    let held = clamp(at, vec2f(0.0), motion_size() - 1.0);
    let q = vec2i(floor(held));
    let t = held - floor(held);
    let a = mix(motion(which, q), motion(which, q + vec2i(1, 0)), t.x);
    let b = mix(motion(which, q + vec2i(0, 1)), motion(which, q + vec2i(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn field_scale() -> f32 {
    return f32(P.w) / f32(max(P.fw, 1u));
}

fn agreed(which: u32, at: vec2i) -> f32 {
    let own = motion(which, at);
    let other = motion_at(1u - which, vec2f(at) + own);
    let slack = max(OCC_REL * (length(own) + length(other)), OCC_ABS);
    return clamp(1.0 - length(own + other) / slack, 0.0, 1.0);
}

fn encoded(c: vec3f) -> vec3f {
    if (P.words == 1u || P.words == 2u) {
        return c;
    }
    let v = clamp(c, vec3f(0.0), vec3f(65504.0));
    return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

@compute @workgroup_size(8, 8)
fn syn_prep(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.fw || gid.y >= P.fh) {
        return;
    }
    let at = clamp((vec2f(gid.xy) + 0.5) * field_scale() - 0.5, vec2f(0.0), picture_size() - 1.0);
    let q = vec2i(floor(at));
    let t = at - floor(at);
    let a = mix(picture_at(0u, q), picture_at(0u, q + vec2i(1, 0)), t.x);
    let b = mix(picture_at(0u, q + vec2i(0, 1)), picture_at(0u, q + vec2i(1, 1)), t.x);
    let luma = dot(encoded(mix(a, b, t.y).rgb), vec3f(0.2126, 0.7152, 0.0722));
    let own = vec2i(gid.xy);
    rough[gid.y * P.fw + gid.x] = vec4f(agreed(0u, own), agreed(1u, own), 0.0, luma);
}

fn luma_at(x: i32, y: i32) -> f32 {
    let qx = u32(clamp(x, 0, i32(P.fw) - 1));
    let qy = u32(clamp(y, 0, i32(P.fh) - 1));
    return rough[qy * P.fw + qx].w;
}

fn grad_mag(x: i32, y: i32) -> f32 {
    let tl = luma_at(x - 1, y - 1);
    let t = luma_at(x, y - 1);
    let tr = luma_at(x + 1, y - 1);
    let l = luma_at(x - 1, y);
    let r = luma_at(x + 1, y);
    let bl = luma_at(x - 1, y + 1);
    let b = luma_at(x, y + 1);
    let br = luma_at(x + 1, y + 1);
    let gx = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0;
    let gy = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0;
    return sqrt(gx * gx + gy * gy);
}

@compute @workgroup_size(8, 8)
fn syn_hud(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.fw || gid.y >= P.fh) {
        return;
    }
    let at = vec2i(gid.xy);
    let stillness = 1.0 - smoothstep(HUD_STATIC_LO, HUD_STATIC_HI, length(motion(0u, at)));
    var w = 0.0;
    if (stillness > 0.0 && P.hud_on != 0u) {
        var m = 0.0;
        for (var oy = -1; oy <= 1; oy++) {
            for (var ox = -1; ox <= 1; ox++) {
                m = max(m, grad_mag(at.x + ox, at.y + oy));
            }
        }
        w = stillness * smoothstep(HUD_TEX_LO, HUD_TEX_HI, m);
    }
    rough[gid.y * P.fw + gid.x].z = w;
}

@compute @workgroup_size(8, 8)
fn syn_post(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.fw || gid.y >= P.fh) {
        return;
    }
    var sum = 0.0;
    for (var oy = -1; oy <= 1; oy++) {
        for (var ox = -1; ox <= 1; ox++) {
            let qx = u32(clamp(i32(gid.x) + ox, 0, i32(P.fw) - 1));
            let qy = u32(clamp(i32(gid.y) + oy, 0, i32(P.fh) - 1));
            sum += rough[qy * P.fw + qx].z;
        }
    }
    let i = gid.y * P.fw + gid.x;
    masks[i] = pack4x8unorm(vec4f(rough[i].xy, sum / 9.0, 0.0));
}

fn mask(x: u32, y: u32) -> vec3f {
    return unpack4x8unorm(masks[y * P.fw + x]).xyz;
}

fn masks_at(at: vec2f) -> vec3f {
    let held = clamp(at, vec2f(0.0), motion_size() - 1.0);
    let q = vec2u(floor(held));
    let t = held - floor(held);
    let r = min(q + 1u, vec2u(P.fw, P.fh) - 1u);
    let a = mix(mask(q.x, q.y), mask(r.x, q.y), t.x);
    let b = mix(mask(q.x, r.y), mask(r.x, r.y), t.x);
    return mix(a, b, t.y);
}

fn trust_at(which: u32, at: vec2f) -> f32 {
    return masks_at(at)[which];
}

@compute @workgroup_size(8, 8)
fn syn_blend(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let phi = P.phi;
    let s = field_scale();
    let here = vec2f(gid.xy);
    let at = (here + 0.5) / s - 0.5;
    let made = in_between(at, here, s, picture_size(), phi, P.occ_mode == 1u);
    let la = texel(0u, gid.x, gid.y);
    let lb = texel(1u, gid.x, gid.y);
    let plain = la * (1.0 - phi) + lb * phi;
    var rest = plain;
    if (P.fallback == 1u) {
        rest = select(lb, la, phi < 0.5);
    }
    put(gid.x, gid.y, mix(mix(rest, made.picture, made.sure), plain, masks_at(at).z));
}
