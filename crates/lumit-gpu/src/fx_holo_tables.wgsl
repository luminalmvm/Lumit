@group(0) @binding(9) var sums: texture_2d<f32>;
@group(0) @binding(10) var sums_smp: sampler;
@group(0) @binding(11) var sums_out: texture_storage_2d<rgba16float, write>;

const SUMS_WIDE: f32 = 1024.0;
const SUMS_WIDTHS: u32 = 96u;
const SUMS_SPECTRA: u32 = 5u;
const SUMS_ORDERS: u32 = 3u;
const SUMS_LIGHTS: u32 = 4u;
const SUMS_MID: f32 = 595.0;
const SUMS_PHASE: f32 = 5.5;
const SUMS_NODES = vec4<f32>(430.0, 510.0, 590.0, 670.0);
const SUMS_MIRROR: f32 = 3685.0;
const SUMS_BOXES: u32 = 512u;
const SUMS_OCTAVES: u32 = 6u;
const SUMS_STEPS = vec4<f32>(1.0, 1.2599210, 1.5874011, 2.0);

fn sums_boxes_at(octave: u32) -> vec3<u32> {
    let top = SUMS_SPECTRA * SUMS_WIDTHS + SUMS_ORDERS + 1u;
    if (octave == 0u) {
        return vec3<u32>(0u, top, SUMS_BOXES);
    }
    return vec3<u32>(SUMS_BOXES, top + SUMS_BOXES - (SUMS_BOXES >> (octave - 1u)),
                     SUMS_BOXES >> octave);
}

fn sums_half(sig: f32) -> f32 {
    return 236.0 + 3.6 * sig;
}

fn sums_at(along: f32, row: f32) -> vec4<f32> {
    let at = vec2<f32>(0.5 + along * (SUMS_WIDE - 1.0), 0.5 + row);
    return textureSampleLevel(sums, sums_smp, at / vec2<f32>(textureDimensions(sums)), 0.0);
}

fn mirrored(ph: f32) -> vec4<f32> {
    return sums_at(ph / SUMS_MIRROR, f32(SUMS_SPECTRA * SUMS_WIDTHS + SUMS_ORDERS));
}

fn softboxes_far(d: vec3<f32>, sg: f32) -> f32 {
    let wide = clamp(log2(sg / EDGE), 0.0, f32(SUMS_OCTAVES) - 1e-3);
    let octave = u32(wide);
    let tile = sums_boxes_at(octave);
    var at = d.xy / (abs(d.x) + abs(d.y) + abs(d.z));
    if (d.z < 0.0) {
        at = (1.0 - abs(at.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), at >= vec2<f32>(0.0));
    }
    let texel = vec2<f32>(tile.xy) + 1.0 + (0.5 + 0.5 * at) * f32(tile.z - 2u);
    let s = textureSampleLevel(sums, sums_smp, texel / vec2<f32>(textureDimensions(sums)), 0.0);
    let step = 3.0 * (wide - f32(octave));
    return dot(s, max(1.0 - abs(step - vec4<f32>(0.0, 1.0, 2.0, 3.0)), vec4<f32>(0.0)));
}

fn sums_cdf(u: vec4<f32>) -> vec4<f32> {
    let x = abs(u) * 0.70710678;
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741
        + t * (-1.453152027 + t * 1.061405429))));
    let tail = 0.5 * poly * exp(-x * x);
    return select(1.0 - tail, tail, u < vec4<f32>(0.0));
}

fn sums_softboxes(texel: vec2<u32>, octave: u32) -> vec4<f32> {
    let tile = sums_boxes_at(octave);
    var at = (vec2<f32>(texel - tile.xy) - 0.5) * (2.0 / f32(tile.z - 2u)) - 1.0;
    if (abs(at.x) > 1.0) {
        at = vec2<f32>(sign(at.x) * 2.0 - at.x, -at.y);
    }
    if (abs(at.y) > 1.0) {
        at = vec2<f32>(-at.x, sign(at.y) * 2.0 - at.y);
    }
    let z = 1.0 - abs(at.x) - abs(at.y);
    if (z < 0.0) {
        at = (1.0 - abs(at.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), at >= vec2<f32>(0.0));
    }
    let d = normalize(vec3<f32>(at, z));
    let sg = (EDGE * f32(1u << octave)) * SUMS_STEPS;
    var e = vec4<f32>(0.0);
    for (var i = 0u; i < 4u; i = i + 1u) {
        let c = p.b[R_STUDIO + 3u * i];
        let dc = dot(d, c.xyz);
        if (c.w <= 0.0 || dc <= 0.05) {
            continue;
        }
        let er = p.b[R_STUDIO + 3u * i + 1u];
        let et = p.b[R_STUDIO + 3u * i + 2u];
        let ax = atan(dot(d, er.xyz) / dc);
        let ay = atan(dot(d, et.xyz) / dc);
        if (abs(ax) > er.w + 5.5 * sg.w || abs(ay) > et.w + 5.5 * sg.w) {
            continue;
        }
        e = e + c.w * (sums_cdf((er.w - ax) / sg) - sums_cdf((-er.w - ax) / sg))
            * (sums_cdf((et.w - ay) / sg) - sums_cdf((-et.w - ay) / sg));
    }
    return e;
}

fn band(lam: f32, sig: f32, spec: u32) -> vec3<f32> {
    let along = 0.5 + 0.5 * (lam - SUMS_MID) / sums_half(sig);
    let wide = clamp(0.1 * log2(2.0 * sig), 0.0, 1.0) * f32(SUMS_WIDTHS - 1u);
    return sums_at(along, f32(spec * SUMS_WIDTHS) + wide).xyz;
}

fn holo_band_table(lam: f32, sig: f32, spec: u32) -> vec3<f32> {
    return band(lam, sig, spec);
}

fn bessels(m: u32, x: f32, both: bool) -> vec2<f32> {
    let h = 0.5 * x;
    let s = sums_at(x / SUMS_PHASE, f32(SUMS_SPECTRA * SUMS_WIDTHS + m - 1u)).xy;
    let hm = select(select(h * h * h, h * h, m == 2u), h, m == 1u);
    return s * hm * vec2<f32>(1.0, h);
}

fn sums_series(m: u32, h2: f32) -> f32 {
    var term = 1.0;
    for (var k = 1u; k <= m; k = k + 1u) {
        term = term / f32(k);
    }
    var sum = term;
    for (var k = 1u; k < 8u; k = k + 1u) {
        term = term * (-h2 / (f32(k) * f32(k + m)));
        sum = sum + term;
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn holo_sums(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(sums_out);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let along = f32(gid.x) / (SUMS_WIDE - 1.0);
    let spec = gid.y / SUMS_WIDTHS;
    if (spec >= SUMS_SPECTRA) {
        let m = gid.y - SUMS_SPECTRA * SUMS_WIDTHS + 1u;
        if (m > SUMS_ORDERS + 1u) {
            for (var octave = 0u; octave < SUMS_OCTAVES; octave = octave + 1u) {
                let tile = sums_boxes_at(octave);
                if (all(gid.xy >= tile.xy) && all(gid.xy < tile.xy + tile.z)) {
                    textureStore(sums_out, gid.xy, sums_softboxes(gid.xy, octave));
                    return;
                }
            }
            return;
        }
        if (m > SUMS_ORDERS) {
            let j0 = holo_bessel0(min(SUMS_MIRROR * along / SUMS_NODES, vec4<f32>(SUMS_PHASE)));
            textureStore(sums_out, gid.xy, j0 * j0);
            return;
        }
        let h = 0.5 * SUMS_PHASE * along;
        let pair = vec2<f32>(sums_series(m, h * h), sums_series(m + 1u, h * h));
        textureStore(sums_out, gid.xy, vec4<f32>(pair, 0.0, 0.0));
        return;
    }
    var lit = false;
    for (var i = 0u; i < SUMS_LIGHTS; i = i + 1u) {
        let at = R_LIGHTS + 4u * i;
        lit = lit || (p.b[at].w > 0.0 && u32(p.b[at + 1u].w) == spec);
    }
    if (!lit) {
        return;
    }
    let sig = 0.5 * exp2(10.0 * f32(gid.y % SUMS_WIDTHS) / f32(SUMS_WIDTHS - 1u));
    let lam = SUMS_MID + (2.0 * along - 1.0) * sums_half(sig);
    let h = p.b[R_SPECTRA + 4u * spec];
    let c = holo_band(lam, sig, u32(h.x), u32(h.y), h.zw, p.b[R_TINT]);
    textureStore(sums_out, gid.xy, vec4<f32>(c, 0.0));
}
