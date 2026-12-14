@group(0) @binding(12) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(17) var phys_base: texture_2d<f32>;
@group(0) @binding(19) var phys_depth_out: texture_storage_2d<r32float, write>;

fn phys_depth_read(i: u32) -> f32 {
    if (!phys_flag(1u)) {
        return 0.0;
    }
    let d = phys_depth_word(i);
    return phys_from_fixed(vec2<u32>(atomicLoad(&phys_light[d]), atomicLoad(&phys_light[d + 1u])), PHYS_TWO_POW_32);
}

fn phys_light_at(base: u32, lw: u32, x: u32, y: u32) -> vec4<f32> {
    let i = base + (y * lw + x) * PHYS_LIGHT_WORDS;
    return vec4<f32>(
        phys_from_fixed(vec2<u32>(atomicLoad(&phys_light[i]), atomicLoad(&phys_light[i + 1u])), PHYS_TWO_POW_32),
        phys_from_fixed(vec2<u32>(atomicLoad(&phys_light[i + 2u]), atomicLoad(&phys_light[i + 3u])), PHYS_TWO_POW_32),
        phys_from_fixed(vec2<u32>(atomicLoad(&phys_light[i + 4u]), atomicLoad(&phys_light[i + 5u])), PHYS_TWO_POW_32),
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

@compute @workgroup_size(8, 8)
fn phys_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = phys_view.size.x;
    let h = phys_view.size.y;
    if (gid.x >= w || gid.y >= h) {
        return;
    }
    var rgb = phys_light_at(0u, w, gid.x, gid.y);
    let used = phys_tail();
    var base = w * h * PHYS_LIGHT_WORDS;
    for (var level = 1u; level < PHYS_LEVELS; level = level + 1u) {
        let lw = phys_level_dim(w, level);
        let lh = phys_level_dim(h, level);
        let here = base;
        base = base + lw * lh * PHYS_LIGHT_WORDS;
        if (atomicLoad(&phys_light[used + level]) == 0u) {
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
    if (phys_flag(1u)) {
        let lum = phys_lum(rgb.xyz);
        var v = phys_view.depth.w;
        if (lum > 1e-9) {
            v = 1.0 / max(phys_view.depth.x * rgb.w / lum, 1e-9);
        }
        textureStore(phys_depth_out, vec2<i32>(gid.xy), vec4<f32>(v, 0.0, 0.0, 1.0));
    }
    if (phys_flag(4u)) {
        let lum = phys_lum(rgb.xyz);
        var m = phys_view.out.w;
        if (lum > 1e-9) {
            m = rgb.w / lum * phys_view.out.x;
        }
        textureStore(dst, vec2<i32>(gid.xy), vec4<f32>(m, m, m, 1.0));
        return;
    }
    if (phys_flag(8u)) {
        var v = vec2<f32>(0.0);
        if (rgb.z > 1e-9) {
            v = (rgb.xy / rgb.z - phys_view.out.y) * phys_view.out.z;
        }
        textureStore(dst, vec2<i32>(gid.xy), vec4<f32>(v, 0.0, 1.0));
        return;
    }
    let amount = phys_view.step.w;
    let lit = vec4<f32>(rgb.xyz, clamp(max(rgb.x, max(rgb.y, rgb.z)), 0.0, 1.0)) * amount;
    let under = textureLoad(phys_base, vec2<i32>(gid.xy), 0);
    let mode = u32(phys_view.swirl.y);
    if (mode != 0u) {
        textureStore(dst, vec2<i32>(gid.xy), phys_resolve_blend(mode, under, lit));
        return;
    }
    textureStore(dst, vec2<i32>(gid.xy), lit + under * (1.0 - lit.w));
}
