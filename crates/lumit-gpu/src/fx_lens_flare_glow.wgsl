
struct CombineParams {
    w: f32,
    h: f32,
    fw: f32,
    fh: f32,
    intensity: f32,
    sb_intensity: f32,
    sb_half: f32,
    squeeze: f32,
    fscale: f32,
    mix_amt: f32,
    light_count: u32,
    blend: u32,
    glare: f32,
    rings: f32,
    ring_rad: f32,
    focal_px: f32,
    bloom: f32,
    edges: u32,
    tint_r: f32,
    tint_g: f32,
    tint_b: f32,
    barrel_r: f32,
    barrel_g: f32,
    barrel_b: f32,
    dust: array<vec4<f32>, 16>,
    dust_depth: array<vec4<f32>, 4>,
    frame: vec4<f32>,
};

@group(0) @binding(2) var sb_tex: texture_2d<f32>;
@group(0) @binding(4) var<uniform> cp: CombineParams;
@group(0) @binding(5) var<storage, read> lights: array<Light>;
@group(0) @binding(6) var glow_tex: texture_2d<f32>;
@group(0) @binding(7) var glow_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(8) var<uniform> gp: vec4<u32>;

const STARBURST_FIELDS: u32 = 8u;
const STARBURST_RES: i32 = 256;
const STAR_LEVELS: u32 = 6u;
const GLOW_LEVELS: u32 = 6u;

const GLARE_CORE_RAD: f32 = 0.02;
const RING_ZERO: f32 = 3.831706;
const RING_REACH: f32 = 10.0;
const BLOOM_BAND: f32 = 0.1;

fn glow_step() -> u32 {
    return max((u32(min(cp.w, cp.h)) + 135u) / 270u, 2u);
}

fn taps(t: vec2<f32>) -> array<vec2<f32>, 3> {
    let d = t - floor(t) - 0.5;
    return array<vec2<f32>, 3>(
        0.5 * (0.5 - d) * (0.5 - d),
        0.75 - d * d,
        0.5 * (0.5 + d) * (0.5 + d),
    );
}

fn tap_glow(at: vec2<f32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(glow_tex)) - 1;
    let t = at + 1.0;
    let base = vec2<i32>(floor(t)) - 1;
    var w = taps(t);
    var out = vec3<f32>(0.0);
    for (var y = 0; y < 3; y = y + 1) {
        for (var x = 0; x < 3; x = x + 1) {
            let p = clamp(base + vec2<i32>(x, y), vec2<i32>(0), last);
            out = out + textureLoad(glow_tex, p, 0).rgb * (w[x].x * w[y].y);
        }
    }
    return out;
}

fn starburst_field(pos: vec2<f32>, aspect: f32) -> vec3<f32> {
    let half_w = 18.0;
    let d = pos - 0.5;
    let mm = 2.0 * vec2<f32>(d.x, d.y * aspect) * half_w;
    let half_diag = 0.5 * sqrt(36.0 * 36.0 + 24.0 * 24.0);
    let frac = clamp(length(mm) / half_diag, 0.0, 1.0);
    let r = length(d);
    if (r <= 0.0) {
        return vec3<f32>(frac, 1.0, 0.0);
    }
    return vec3<f32>(frac, d / r);
}

fn star_sharp(uv: vec2<f32>, slice: i32) -> vec3<f32> {
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec3<f32>(0.0);
    }
    let f = uv * f32(STARBURST_RES - 1);
    let a = min(vec2<i32>(f), vec2<i32>(STARBURST_RES - 1));
    let b = min(a + 1, vec2<i32>(STARBURST_RES - 1));
    let t = f - vec2<f32>(a);
    let top = slice * STARBURST_RES;
    let upper = mix(
        textureLoad(sb_tex, vec2<i32>(a.x, top + a.y), 0).rgb,
        textureLoad(sb_tex, vec2<i32>(b.x, top + a.y), 0).rgb,
        t.x,
    );
    let lower = mix(
        textureLoad(sb_tex, vec2<i32>(a.x, top + b.y), 0).rgb,
        textureLoad(sb_tex, vec2<i32>(b.x, top + b.y), 0).rgb,
        t.x,
    );
    return mix(upper, lower, t.y);
}

fn star_smooth(uv: vec2<f32>, slice: i32, level: u32) -> vec3<f32> {
    let res = STARBURST_RES >> level;
    let t = (uv * f32(STARBURST_RES - 1) + 0.5) / f32(1u << level);
    let base = vec2<i32>(floor(t)) - 1;
    var w = taps(t);
    var out = vec3<f32>(0.0);
    for (var y = 0; y < 3; y = y + 1) {
        for (var x = 0; x < 3; x = x + 1) {
            let p = base + vec2<i32>(x, y);
            if (all(p >= vec2<i32>(0)) && all(p < vec2<i32>(res))) {
                let v = textureLoad(sb_tex, vec2<i32>(p.x, slice * res + p.y), i32(level)).rgb;
                out = out + v * (w[x].x * w[y].y);
            }
        }
    }
    return out;
}

fn star_spread(level: u32) -> f32 {
    return f32((2u << (2u * level)) - 1u) * 0.25;
}

fn star_at(rel: vec2<f32>, pos: vec2<f32>, soft: f32) -> vec3<f32> {
    let field = starburst_field(
        0.5 + (pos - 0.5) * vec2<f32>(cp.w, cp.h) / cp.frame.zw,
        cp.frame.w / cp.frame.z,
    );
    let x = rel.x / cp.squeeze;
    let turned = vec2<f32>(x * field.y + rel.y * field.z, rel.y * field.y - x * field.z);
    let uv = turned / cp.sb_half * 0.5 + 0.5;
    let texel = 2.0 * cp.sb_half / f32(STARBURST_RES - 1);
    let blur = soft / texel / min(cp.squeeze, 1.0);
    let spread = blur * blur;
    var level = 0u;
    while (level + 1u < STAR_LEVELS && spread >= star_spread(level)) {
        level = level + 1u;
    }
    let past = select(0.0, f32(2u << level) / f32(STARBURST_RES - 1), spread > 0.0);
    if (any(uv < vec2<f32>(-past)) || any(uv > vec2<f32>(1.0 + past))) {
        return vec3<f32>(0.0);
    }
    var narrow = 0.0;
    if (level > 0u) {
        narrow = star_spread(level - 1u);
    }
    let share = clamp((spread - narrow) / (star_spread(level) - narrow), 0.0, 1.0);
    let at = field.x * f32(STARBURST_FIELDS - 1u);
    let s0 = min(i32(at), i32(STARBURST_FIELDS) - 1);
    let s1 = min(s0 + 1, i32(STARBURST_FIELDS) - 1);
    let ts = at - f32(s0);
    var out = vec3<f32>(0.0);
    for (var k = 0; k < 2; k = k + 1) {
        let slice = select(s0, s1, k == 1);
        let part = select(1.0 - ts, ts, k == 1);
        if (part <= 0.0) {
            continue;
        }
        var v: vec3<f32>;
        if (level == 0u) {
            v = star_sharp(uv, slice);
        } else {
            v = star_smooth(uv, slice, level - 1u);
        }
        if (share > 0.0) {
            v = mix(v, star_smooth(uv, slice, level), share);
        }
        out = out + part * v;
    }
    return out * cp.sb_intensity;
}

fn airy(x: f32) -> f32 {
    let a = abs(x);
    var j: f32;
    if (a <= 3.0) {
        let y = (a / 3.0) * (a / 3.0);
        j = 2.0 * (0.5 + y * (-0.56249985 + y * (0.21093573 + y * (-0.03954289
            + y * (0.00443319 + y * (-0.00031761 + y * 0.00001109))))));
    } else {
        let y = 3.0 / a;
        let f = 0.79788456 + y * (0.00000156 + y * (0.01659667 + y * (0.00017105
            + y * (-0.00249511 + y * (0.00113653 - y * 0.00020033)))));
        let t = a - 2.3561945 + y * (0.12499612 + y * (0.0000565 + y * (-0.00637879
            + y * (0.00074348 + y * (0.00079824 - y * 0.00029166)))));
        j = 2.0 * f * cos(t) / (a * sqrt(a));
    }
    return j * j;
}

fn airy_mean(x: f32, s2: f32) -> f32 {
    let tail = 2.13 * s2 + 1.75;
    let core = s2 + 1.71;
    let r2 = x * x + tail;
    return 1.273 / (r2 * sqrt(r2))
        + (2.0 - 1.273 / sqrt(tail)) / core * exp(-0.5 * x * x / core);
}

fn airy_soft(x: f32, soft: f32) -> f32 {
    let keep = exp(-2.0 * soft * soft);
    if (keep == 1.0) {
        return airy(x);
    }
    let v = airy_mean(x, soft * soft);
    if (keep < 1e-4) {
        return v;
    }
    return v + keep * (airy(x) - airy_mean(x, 0.0));
}

fn glare_soft(x: f32, soft: f32) -> f32 {
    let q = 1.225 * soft;
    let g = 1.0 / (1.0 + sqrt(x * x + q * q));
    if (q <= 0.0) {
        return g * g;
    }
    let out = soft * (1.3 * soft + 3.16);
    return g * g + max(log(1.0 + q) - q / (1.0 + q), 0.0) / out * exp(-0.5 * x * x / out);
}

fn ring(theta: f32, blur: f32, lambda: f32) -> f32 {
    let per = RING_ZERO / (cp.ring_rad * lambda);
    let k = theta * per;
    let s = blur * per;
    let a = airy_soft(k * 0.9, s) + airy_soft(k, s) + airy_soft(k * 1.1, s);
    return cp.rings * a / 3.0;
}

const BARREL_ARCS = array<vec4<f32>, 3>(
    vec4<f32>(1.0, 1.3, 1.0, 1.0),
    vec4<f32>(0.95, 1.45, 1.6, 0.35),
    vec4<f32>(0.87, 1.65, 2.4, 0.15),
);
const BARREL_WIDTH: f32 = 0.0045;
const BARREL_FRINGE = vec3<f32>(0.5, 0.0, -0.7);
const BARREL_ARC_COS: f32 = 0.94;

fn barrel_at(px: f32, py: f32, lx: f32, ly: f32, soft: f32) -> vec3<f32> {
    let c = vec2<f32>(cp.w, cp.h) * 0.5;
    let half = 0.5 * vec2<f32>(cp.frame.z / cp.squeeze, cp.frame.w);
    let l = vec2<f32>((lx - c.x) / cp.squeeze, ly - c.y);
    let r_l = length(l);
    var out = vec3<f32>(0.0);
    if (r_l < 1e-3) {
        return out;
    }
    let u = l / r_l;
    let edge = min(half.x / max(abs(u.x), 1e-6), half.y / max(abs(u.y), 1e-6));
    let q = r_l / edge;
    let fade = smoothstep(0.6, 1.05, q) * (1.0 - smoothstep(1.05, 1.7, q));
    if (fade <= 0.0) {
        return out;
    }
    let p = vec2<f32>((px - c.x) / cp.squeeze, py - c.y);
    let s = 2.0 * min(half.x, half.y) * BARREL_WIDTH;
    var arcs = BARREL_ARCS;
    for (var i = 0u; i < 3u; i = i + 1u) {
        let arc = arcs[i];
        let r = edge * arc.y;
        let back = edge * (arc.x - 0.6 * (q - 1.0)) - r;
        let o = p - u * back;
        let dist = max(length(o), 1e-3);
        let span = smoothstep(BARREL_ARC_COS, 1.0, dot(o, u) / dist);
        if (span <= 0.0) {
            continue;
        }
        let sigma = s * arc.z;
        let more = 0.72 * soft * soft;
        let outer = sqrt(sigma * sigma + more);
        let inner = sqrt(9.0 * sigma * sigma + more);
        let d = vec3<f32>(dist - r) - sigma * BARREL_FRINGE;
        let k = select(d / inner, d / outer, d > vec3<f32>(0.0));
        out = out + fade * arc.w * span * (4.0 * sigma / (outer + inner)) * exp(-k * k);
    }
    return out;
}

fn veil_at(px: f32, py: f32, pos: vec2<f32>, soft: f32) -> vec3<f32> {
    let lx = pos.x * cp.w;
    let ly = pos.y * cp.h;
    let rx = (px - lx) / cp.squeeze;
    let ry = py - ly;
    let per = 1.0 / cp.fscale / cp.focal_px;
    let theta = sqrt(rx * rx + ry * ry) * per;
    let blur = soft * per;
    var base = 0.0;
    if (cp.glare > 0.0) {
        base = cp.glare * glare_soft(theta / GLARE_CORE_RAD, blur / GLARE_CORE_RAD);
    }
    if (cp.bloom > 0.0) {
        let s = BLOOM_BAND * min(cp.frame.z, cp.frame.w);
        let near = cp.frame.xy;
        let far = near + cp.frame.zw;
        let more = 2.0 * soft * soft / (s * s);
        let wide = 1.0 + more;
        let along_wide = 1.0 + 0.25 * more;
        var b = 0.0;
        for (var e = 0u; e < 4u; e = e + 1u) {
            if ((cp.edges & (1u << e)) == 0u) {
                continue;
            }
            var beyond = ly - far.y;
            var inward = far.y - py;
            var along = px - lx;
            if (e == 0u) {
                beyond = near.x - lx;
                inward = px - near.x;
                along = py - ly;
            } else if (e == 1u) {
                beyond = lx - far.x;
                inward = far.x - px;
                along = py - ly;
            } else if (e == 2u) {
                beyond = near.y - ly;
                inward = py - near.y;
            }
            let o = beyond / s;
            let t = along / (2.0 * s);
            b = b + exp(-o * o / wide - t * t / along_wide - max(inward, 0.0) / (0.5 * s))
                / sqrt(wide * along_wide);
        }
        base = base + cp.bloom * b;
    }
    var v = vec3<f32>(base);
    let barrel = vec3<f32>(cp.barrel_r, cp.barrel_g, cp.barrel_b);
    if (any(barrel > vec3<f32>(0.0))) {
        v = v + barrel * barrel_at(px, py, lx, ly, soft);
    }
    if (cp.rings > 0.0 && theta < RING_REACH * cp.ring_rad + 3.0 * blur) {
        v = v + vec3<f32>(
            ring(theta, blur, 1.109),
            ring(theta, blur, 1.0),
            ring(theta, blur, 0.845),
        );
    }
    return v;
}

fn star_drawn() -> bool {
    return cp.sb_intensity > 0.0 && cp.sb_half > 0.0;
}

fn veil_drawn() -> bool {
    return cp.glare > 0.0 || cp.rings > 0.0 || cp.bloom > 0.0
        || cp.barrel_r > 0.0 || cp.barrel_g > 0.0 || cp.barrel_b > 0.0;
}

fn lit_by(at: vec2<f32>, pos: vec2<f32>, soft: f32, fade: f32) -> vec3<f32> {
    var out = vec3<f32>(0.0);
    if (star_drawn() && fade < 1.0) {
        out = star_at(at - pos * vec2<f32>(cp.w, cp.h), pos, soft) * (1.0 - fade);
    }
    if (veil_drawn()) {
        out = out + veil_at(at.x, at.y, pos, soft);
    }
    return out;
}

fn soft_of(half_px: vec2<f32>, blur: vec3<f32>) -> f32 {
    return max(length(blur.xy) * half_px.x, length(blur.yz) * half_px.y);
}

fn glow_whole(half_px: vec2<f32>, step: f32) -> bool {
    return 2.0 * max(half_px.x, half_px.y) <= 3.0 * step;
}

fn glow_count(across: f32, cell: f32) -> u32 {
    var n = 1u;
    while (n < SHAPE_SIDE && across > 1.5 * f32(n) * cell) {
        n = n * 2u;
    }
    return n;
}

fn glow_points(at: vec2<f32>) -> vec3<f32> {
    var out = vec3<f32>(0.0);
    if (!star_drawn() && !veil_drawn()) {
        return out;
    }
    let step = f32(glow_step());
    let raster = vec2<f32>(cp.w, cp.h);
    for (var k = 0u; k < cp.light_count; k = k + 1u) {
        let light = lights[k];
        if (light_dead(light)) {
            continue;
        }
        let shape = shape_of(k);
        let half_px = shape.half * raster;
        var pos = vec2<f32>(light.pos_x, light.pos_y);
        var soft = 0.0;
        if (shape.soft) {
            if (!glow_whole(half_px, step)) {
                continue;
            }
            let cell = cell_of(shape, vec2<u32>(1u), vec2<u32>(0u));
            pos = shape.mid + cell.at * shape.half;
            soft = soft_of(half_px, cell.blur);
        }
        out = out + lit_by(at, pos, soft, light.fade) * vec3<f32>(light.r, light.g, light.b);
    }
    return out;
}

@compute @workgroup_size(8, 8)
fn glow(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (any(gid.xy >= textureDimensions(glow_out))) {
        return;
    }
    let level = gp.x;
    let step = glow_step();
    let apart = f32(step << level);
    let raster = vec2<f32>(cp.w, cp.h);
    let sample = vec2<f32>(gid.xy) - 0.5;
    let at = sample * apart;
    var out = tap_glow(sample * 0.5);
    for (var k = 0u; k < cp.light_count; k = k + 1u) {
        let light = lights[k];
        let shape = shape_of(k);
        let half_px = shape.half * raster;
        if (light_dead(light) || !shape.soft || glow_whole(half_px, f32(step))) {
            continue;
        }
        let across = 2.0 * half_px;
        let long = max(across.x, across.y);
        let thin = min(across.x, across.y) < 0.25 * long;
        let least = max(long / select(8.0, 16.0, thin), f32(2u * step));
        let n = vec2<u32>(glow_count(across.x, least), glow_count(across.y, least));
        let size = across / vec2<f32>(n);
        let cell_px = max(size.x, size.y);
        var own = 0u;
        while (own + 1u < GLOW_LEVELS && cell_px >= f32((4u * step) << own)) {
            own = own + 1u;
        }
        if (own != level) {
            continue;
        }
        let rgb = vec3<f32>(light.r, light.g, light.b);
        for (var i = 0u; i < n.x * n.y; i = i + 1u) {
            let cell = cell_of(shape, n, vec2<u32>(i % n.x, i / n.x));
            if (all(cell.rgb <= vec3<f32>(0.0))) {
                continue;
            }
            let pos = shape.mid + cell.at * shape.half;
            let soft = max(soft_of(half_px, cell.blur), 0.75 * apart);
            out = out + lit_by(at, pos, soft, light.fade) * rgb * cell.rgb;
        }
    }
    textureStore(glow_out, xy, vec4<f32>(out, 0.0));
}
