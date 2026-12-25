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
const SYNTH_EPS: f32 = 1e-4;
const HUD_STATIC_LO: f32 = 0.25;
const HUD_STATIC_HI: f32 = 1.0;
const HUD_TEX_LO: f32 = 0.02;
const HUD_TEX_HI: f32 = 0.08;

fn sample_frame(which: u32, xf: f32, yf: f32) -> vec4f {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = texel(which, x0, y0) * (1.0 - fx) + texel(which, x1, y0) * fx;
    let b = texel(which, x0, y1) * (1.0 - fx) + texel(which, x1, y1) * fx;
    return a * (1.0 - fy) + b * fy;
}

fn motion(which: u32, x: u32, y: u32) -> vec2f {
    let m = textureLoad(both, vec2u(x, y), 0);
    return select(m.zw, m.xy, which == 0u);
}

fn sample_field(which: u32, xf: f32, yf: f32) -> vec2f {
    let x = clamp(xf, 0.0, f32(P.fw - 1u));
    let y = clamp(yf, 0.0, f32(P.fh - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.fw - 1u);
    let y1 = min(y0 + 1u, P.fh - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = motion(which, x0, y0) * (1.0 - fx) + motion(which, x1, y0) * fx;
    let b = motion(which, x0, y1) * (1.0 - fx) + motion(which, x1, y1) * fx;
    return a * (1.0 - fy) + b * fy;
}

fn field_scale() -> f32 {
    return f32(P.w) / f32(max(P.fw, 1u));
}

@compute @workgroup_size(8, 8)
fn syn_prep(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.fw || y >= P.fh) {
        return;
    }
    let i = y * P.fw + x;
    let f = motion(0u, x, y);
    let g = motion(1u, x, y);
    let gv = sample_field(1u, f32(x) + f.x, f32(y) + f.y);
    let thr_a = max(OCC_REL * (length(f) + length(gv)), OCC_ABS);
    let occ_a = select(0.0, 1.0, length(f + gv) > thr_a);
    let fv = sample_field(0u, f32(x) + g.x, f32(y) + g.y);
    let thr_b = max(OCC_REL * (length(g) + length(fv)), OCC_ABS);
    let occ_b = select(0.0, 1.0, length(g + fv) > thr_b);
    let s = field_scale();
    let c = sample_frame(0u, f32(x) * s, f32(y) * s);
    let luma = 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
    rough[i] = vec4f(occ_a, occ_b, 0.0, luma);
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

fn smoothstep_lh(lo: f32, hi: f32, v: f32) -> f32 {
    let t = clamp((v - lo) / (hi - lo), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

@compute @workgroup_size(8, 8)
fn syn_hud(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.fw || y >= P.fh) {
        return;
    }
    let i = y * P.fw + x;
    let speed = length(motion(0u, x, y));
    let stillness = 1.0 - smoothstep_lh(HUD_STATIC_LO, HUD_STATIC_HI, speed);
    var w = 0.0;
    if (stillness > 0.0 && P.hud_on != 0u) {
        var m = 0.0;
        for (var oy = -1; oy <= 1; oy++) {
            for (var ox = -1; ox <= 1; ox++) {
                m = max(m, grad_mag(i32(x) + ox, i32(y) + oy));
            }
        }
        w = stillness * smoothstep_lh(HUD_TEX_LO, HUD_TEX_HI, m);
    }
    rough[i].z = w;
}

@compute @workgroup_size(8, 8)
fn syn_post(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.fw || y >= P.fh) {
        return;
    }
    var ma = 0.0;
    var mb = 0.0;
    var hsum = 0.0;
    for (var oy = -1; oy <= 1; oy++) {
        for (var ox = -1; ox <= 1; ox++) {
            let qx = u32(clamp(i32(x) + ox, 0, i32(P.fw) - 1));
            let qy = u32(clamp(i32(y) + oy, 0, i32(P.fh) - 1));
            let v = rough[qy * P.fw + qx];
            ma = max(ma, v.x);
            mb = max(mb, v.y);
            hsum += v.z;
        }
    }
    masks[y * P.fw + x] = pack4x8unorm(vec4f(ma, mb, hsum / 9.0, 0.0));
}

fn mask(x: u32, y: u32) -> vec3f {
    return unpack4x8unorm(masks[y * P.fw + x]).xyz;
}

fn sample_masks(xf: f32, yf: f32) -> vec3f {
    let x = clamp(xf, 0.0, f32(P.fw - 1u));
    let y = clamp(yf, 0.0, f32(P.fh - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.fw - 1u);
    let y1 = min(y0 + 1u, P.fh - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = mask(x0, y0) * (1.0 - fx) + mask(x1, y0) * fx;
    let b = mask(x0, y1) * (1.0 - fx) + mask(x1, y1) * fx;
    return a * (1.0 - fy) + b * fy;
}

@compute @workgroup_size(8, 8)
fn syn_blend(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let phi = P.phi;
    let s = field_scale();
    let fx = f32(x) / s;
    let fy = f32(y) / s;

    let f0 = sample_field(0u, fx, fy) * s;
    let f1 = sample_field(0u, fx - phi * f0.x / s, fy - phi * f0.y / s) * s;
    let b0 = sample_field(1u, fx, fy) * s;
    let b1 = sample_field(1u, fx - (1.0 - phi) * b0.x / s, fy - (1.0 - phi) * b0.y / s) * s;

    let sa = sample_frame(0u, f32(x) - phi * f1.x, f32(y) - phi * f1.y);
    let sb = sample_frame(1u, f32(x) - (1.0 - phi) * b1.x, f32(y) - (1.0 - phi) * b1.y);

    let m = sample_masks(fx, fy);
    let oa = step(0.5, m.x);
    let ob = step(0.5, m.y);
    let la = texel(0u, x, y);
    let lb = texel(1u, x, y);
    let plain = la * (1.0 - phi) + lb * phi;

    var synth: vec4f;
    if (oa > 0.5 && ob > 0.5) {
        if (P.fallback == 1u) {
            synth = select(lb, la, phi < 0.5);
        } else {
            synth = plain;
        }
    } else {
        var ga = 1.0 - ob;
        var gb = 1.0 - oa;
        if (P.occ_mode == 1u) {
            ga = 1.0;
            gb = 1.0;
        }
        let wa = (1.0 - phi) * ga + SYNTH_EPS;
        let wb = phi * gb + SYNTH_EPS;
        synth = (wa * sa + wb * sb) / (wa + wb);
    }
    let guard = clamp(m.z, 0.0, 1.0);
    put(x, y, synth * (1.0 - guard) + plain * guard);
}
