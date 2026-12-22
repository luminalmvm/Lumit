const R_TABLE_MAP: u32 = 288u;
const R_TABLE: u32 = 290u;
const HG_TABLE_L: u32 = 96u;
const HG_TABLE_S: u32 = 10u;

fn band(lam: f32, sig: f32, spec: u32) -> vec3<f32> {
    let h = p.b[R_SPECTRA + 4u * spec];
    return holo_band(lam, sig, u32(h.x), u32(h.y), h.zw, p.b[R_TINT]);
}

fn mirrored(ph: f32) -> vec4<f32> {
    let j0 = holo_bessel0(min(ph / vec4<f32>(430.0, 510.0, 590.0, 670.0), vec4<f32>(5.5)));
    return j0 * j0;
}

fn softboxes_far(d: vec3<f32>, sg: f32) -> f32 {
    return softboxes(d, sg);
}

fn bessels(m: u32, x: f32, both: bool) -> vec2<f32> {
    var j = vec2<f32>(holo_bessel(m, x), 0.0);
    if (both) {
        j.y = holo_bessel(m + 1u, x);
    }
    return j;
}

fn holo_band_table(lam: f32, sig: f32, spec: u32) -> vec3<f32> {
    let maps = select(p.b[R_TABLE_MAP], p.b[R_TABLE_MAP + 1u], spec > 3u);
    let slot = maps[spec % 4u];
    if (slot < 0.0) {
        return band(lam, sig, spec);
    }
    let x = clamp((lam - 280.0) / 7.0, 0.0, f32(HG_TABLE_L - 1u));
    let y = clamp(0.9 * log2(max(sig, 0.5) / 0.5), 0.0, f32(HG_TABLE_S - 1u));
    let i = min(u32(x), HG_TABLE_L - 2u);
    let j = min(u32(y), HG_TABLE_S - 2u);
    let fx = x - f32(i);
    let fy = y - f32(j);
    let at = R_TABLE + u32(slot) * HG_TABLE_L * HG_TABLE_S + j * HG_TABLE_L + i;
    let lo = mix(p.b[at].xyz, p.b[at + 1u].xyz, fx);
    let hi = mix(p.b[at + HG_TABLE_L].xyz, p.b[at + HG_TABLE_L + 1u].xyz, fx);
    return mix(lo, hi, fy);
}
