@group(0) @binding(12) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(17) var phys_base: texture_2d<f32>;
@group(0) @binding(19) var phys_depth_out: texture_storage_2d<r32float, write>;
@group(0) @binding(20) var<storage, read> phys_light_in: array<u32>;
@group(0) @binding(23) var phys_wide: texture_2d<f32>;
@group(0) @binding(24) var phys_wide_smp: sampler;
@group(0) @binding(25) var phys_lift_out: texture_storage_2d<rgba16float, write>;

fn phys_depth_read(i: u32) -> f32 {
    if (!phys_flag(1u)) {
        return 0.0;
    }
    let d = phys_depth_word(i);
    return phys_from_fixed(vec2<u32>(phys_light_in[d], phys_light_in[d + 1u]), PHYS_TWO_POW_32);
}

fn phys_light_at(base: u32, lw: u32, x: u32, y: u32) -> vec4<f32> {
    let i = base + (y * lw + x) * PHYS_LIGHT_WORDS;
    return vec4<f32>(
        phys_from_fixed(vec2<u32>(phys_light_in[i], phys_light_in[i + 1u]), PHYS_TWO_POW_32),
        phys_from_fixed(vec2<u32>(phys_light_in[i + 2u], phys_light_in[i + 3u]), PHYS_TWO_POW_32),
        phys_from_fixed(vec2<u32>(phys_light_in[i + 4u], phys_light_in[i + 5u]), PHYS_TWO_POW_32),
        phys_depth_read(i),
    );
}

fn phys_resolve_blend(mode: u32, b: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    let cb = select(vec3<f32>(0.0), b.rgb / b.a, b.a > 0.0);
    let cs = select(vec3<f32>(0.0), s.rgb / s.a, s.a > 0.0);
    let mixed = blend_pixel(mode, vec4<f32>(cb, 1.0), vec4<f32>(cs, 1.0)).rgb;
    return vec4<f32>(s.rgb * (1.0 - b.a) + b.rgb * (1.0 - s.a) + s.a * b.a * mixed, s.a + b.a - s.a * b.a);
}

fn phys_cubic(x: f32) -> f32 {
    let a = abs(x);
    let a2 = a * a;
    let a3 = a * a2;
    if (a < 1.0) {
        return ((a3 * 7.0 + a2 * -12.0) + 5.33333349) / 6.0;
    }
    if (a < 2.0) {
        return ((a * -20.0 + (a2 * 12.0 + a3 * -2.33333325)) + 10.666667) / 6.0;
    }
    return 0.0;
}

fn phys_cubic4(t: f32) -> vec4<f32> {
    return vec4<f32>(phys_cubic(t + 1.0), phys_cubic(t), phys_cubic(1.0 - t), phys_cubic(2.0 - t));
}

fn phys_cubic_row(base: u32, lw: u32, xs: vec4<u32>, wx: vec4<f32>, y: u32) -> vec4<f32> {
    return phys_light_at(base, lw, xs.x, y) * wx.x
        + phys_light_at(base, lw, xs.y, y) * wx.y
        + phys_light_at(base, lw, xs.z, y) * wx.z
        + phys_light_at(base, lw, xs.w, y) * wx.w;
}

fn phys_taps(i: i32, n: u32) -> vec4<u32> {
    let top = i32(n) - 1;
    return vec4<u32>(
        u32(clamp(i - 1, 0, top)),
        u32(clamp(i, 0, top)),
        u32(clamp(i + 1, 0, top)),
        u32(clamp(i + 2, 0, top)),
    );
}

const PHYS_LIFT_DEPTH: vec4<f32> = vec4<f32>(1.0, 1.0, 1.0, 0.015625);

fn phys_gathered(gid: vec2<u32>) -> vec4<f32> {
    let w = phys_view.size.x;
    let h = phys_view.size.y;
    var rgb = phys_light_at(0u, w, gid.x, gid.y);
    let used = phys_tail();
    var base = w * h * PHYS_LIGHT_WORDS;
    for (var level = 1u; level < PHYS_LEVELS; level = level + 1u) {
        let lw = phys_level_dim(w, level);
        let lh = phys_level_dim(h, level);
        let here = base;
        base = base + lw * lh * PHYS_LIGHT_WORDS;
        if (phys_light_in[used + level] == 0u) {
            continue;
        }
        let scale = exp2(-f32(level));
        let fx = (f32(gid.x) + 0.5) * scale - 0.5;
        let fy = (f32(gid.y) + 0.5) * scale - 0.5;
        let ix = i32(floor(fx));
        let iy = i32(floor(fy));
        let wx = phys_cubic4(fx - f32(ix));
        let wy = phys_cubic4(fy - f32(iy));
        let xs = phys_taps(ix, lw);
        let ys = phys_taps(iy, lh);
        let sum = phys_cubic_row(here, lw, xs, wx, ys.x) * wy.x
            + phys_cubic_row(here, lw, xs, wx, ys.y) * wy.y
            + phys_cubic_row(here, lw, xs, wx, ys.z) * wy.z
            + phys_cubic_row(here, lw, xs, wx, ys.w) * wy.w;
        rgb = rgb + max(sum, vec4<f32>(0.0));
    }
    return rgb;
}

fn phys_white_hot(c: vec3<f32>) -> vec3<f32> {
    let top = max(c.x, max(c.y, c.z));
    let over = (top - 1.0) * phys_view.swirl.w;
    if (!(over > 0.0)) {
        return c;
    }
    return top * pow(max(c / top, vec3<f32>(0.02 * min(over, 1.0))), vec3<f32>(1.0 / (1.0 + over)));
}

const PHYS_BEFORE: f32 = 0.998;

fn phys_before(gid: vec2<u32>, w: f32) -> f32 {
    if (!phys_flag(2u)) {
        return w;
    }
    let dims = vec2<i32>(textureDimensions(phys_occluder));
    let behind = textureLoad(phys_occluder, clamp(vec2<i32>(gid), vec2<i32>(0), dims - 1), 0).r + phys_view.depth.y;
    return select(w, min(w, behind * PHYS_BEFORE), behind > 0.0);
}

fn phys_finish(gid: vec2<u32>, rgb: vec4<f32>, own: vec4<f32>) {
    if (phys_flag(9u)) {
        let drawn = phys_lum(own.xyz);
        let solid = drawn > 1e-9
            && (2.0 * drawn >= phys_lum(rgb.xyz) || max(own.x, max(own.y, own.z)) * phys_view.step.w >= 0.5);
        let laid = select(rgb, own, solid);
        let lum = phys_lum(laid.xyz);
        var v = phys_view.depth.w;
        if (lum > 1e-9 && !phys_flag(8u)) {
            v = select(-1.0, 1.0, solid) / max(phys_before(gid, phys_view.depth.x * laid.w / lum), 1e-9);
        }
        textureStore(phys_depth_out, vec2<i32>(gid), vec4<f32>(v, 0.0, 0.0, 1.0));
    }
    if (phys_flag(4u)) {
        let lum = phys_lum(rgb.xyz);
        var m = phys_view.out.w;
        if (lum > 1e-9) {
            m = rgb.w / lum * phys_view.out.x;
        }
        textureStore(dst, vec2<i32>(gid), vec4<f32>(m, m, m, 1.0));
        return;
    }
    if (phys_flag(8u)) {
        var v = vec2<f32>(0.0);
        if (rgb.z > 1e-9) {
            v = (rgb.xy / rgb.z - phys_view.out.y) * phys_view.out.z;
        }
        textureStore(dst, vec2<i32>(gid), vec4<f32>(v, 0.0, 1.0));
        return;
    }
    let amount = phys_view.step.w;
    let c = phys_white_hot(rgb.xyz);
    let lit = vec4<f32>(c, clamp(max(c.x, max(c.y, c.z)), 0.0, 1.0)) * amount;
    let under = textureLoad(phys_base, vec2<i32>(gid), 0);
    let mode = u32(phys_view.swirl.y);
    if (mode != 0u) {
        textureStore(dst, vec2<i32>(gid), phys_resolve_blend(mode, under, lit));
        return;
    }
    textureStore(dst, vec2<i32>(gid), lit + under * (1.0 - lit.w));
}

fn phys_outside(gid: vec3<u32>) -> bool {
    return gid.x >= phys_view.size.x || gid.y >= phys_view.size.y;
}

@compute @workgroup_size(8, 8)
fn phys_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (phys_outside(gid)) {
        return;
    }
    let own = phys_gathered(gid.xy);
    phys_finish(gid.xy, own, own);
}

@compute @workgroup_size(8, 8)
fn phys_lift(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (phys_outside(gid)) {
        return;
    }
    textureStore(phys_lift_out, vec2<i32>(gid.xy), min(phys_gathered(gid.xy) * PHYS_LIFT_DEPTH, vec4<f32>(60000.0)));
}

@compute @workgroup_size(8, 8)
fn phys_resolve_glow(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (phys_outside(gid)) {
        return;
    }
    let at = (vec2<f32>(gid.xy) + 0.5) / vec2<f32>(phys_view.size.xy);
    let own = phys_gathered(gid.xy);
    let wide = textureSampleLevel(phys_wide, phys_wide_smp, at, 0.0);
    phys_finish(gid.xy, own + wide / PHYS_LIFT_DEPTH * phys_view.swirl.z, own);
}
