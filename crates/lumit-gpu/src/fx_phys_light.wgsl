struct PhysLook {
    mode: u32,
    gradient: u32,
    fade: u32,
    seed: u32,
    emissivity: f32,
    tint_mix: f32,
    twinkle: f32,
    twinkle_rate: f32,
    twinkle_share: f32,
    lum: f32,
    core: f32,
    slow_speed: f32,
    fast_speed: f32,
    speed_brightness: f32,
    speed_tint_amount: f32,
    size_start: f32,
    size_end: f32,
    fade_in: f32,
    fade_out: f32,
    glint: f32,
    glint_rate: f32,
    start_flash: f32,
    settle_secs: f32,
    ragged_fade: f32,
    ragged_fade_size: f32,
    ragged_fade_from: f32,
    layer_mix: f32,
    start: f32,
    albedo_luma: f32,
    life: f32,
    life_jitter: f32,
    grow: f32,
    tint: vec4<f32>,
    birth: vec4<f32>,
    death: vec4<f32>,
    slow: vec4<f32>,
    fast: vec4<f32>,
    ramp: array<vec4<f32>, 4>,
    ramp_at: vec4<f32>,
    lit_albedo: vec4<f32>,
    sun: vec4<f32>,
    flake: vec4<u32>,
    plate: vec4<f32>,
    sheen: vec4<f32>,
    up: vec4<f32>,
    ribbon: vec4<f32>,
    blend: vec4<u32>,
    sprite: vec4<f32>,
    cells: vec4<u32>,
    fit: vec4<f32>,
    over_life: vec4<u32>,
    speeds: vec4<f32>,
    kid_life: vec4<f32>,
}

struct PhysShine {
    mid: vec3<f32>,
    age: f32,
    speed: vec3<f32>,
    life: f32,
    heat: vec2<f32>,
    clock: f32,
    diameter: f32,
    id: u32,
    flags: u32,
    burning: bool,
    view: vec3<f32>,
    plate: vec3<f32>,
}

const PHYS_LIT: u32 = 1u;
const PHYS_FREE: u32 = 2u;
const PHYS_EMBER: u32 = 0x4000u;
const PHYS_LAYER_COLOUR: u32 = 0x40000u;

fn phys_luma(c: vec3<f32>) -> f32 {
    return c.z * 0.0722 + (c.x * 0.2126 + c.y * 0.7152);
}

fn phys_life_of(look: PhysLook, id: u32, cold: bool, born: f32, flags: u32) -> f32 {
    var life = look.life;
    var own = select(look.kid_life.x, look.kid_life.y, (flags & 0x10000u) != 0u);
    if ((flags & 512u) != 0u) {
        own = look.kid_life.z;
    }
    if ((flags & 0x18200u) != 0u && own > 0.0) {
        life = own;
    }
    if (cold) {
        var h = phys_mix32(phys_mix32(id ^ 1757159915u) ^ 1327217884u);
        let u1 = phys_unit_float(h);
        h = phys_mix32(h);
        let u2 = phys_unit_float(h);
        let g = sqrt((log2(max(u1, 1e-7)) * PHYS_LN_2) * -2.0) * cos(u2 * PHYS_TAU);
        let sigma = look.life_jitter;
        life = life * min(exp2((g * sigma + sigma * (sigma * -0.5)) * 1.44269502), 3.0);
    }
    if (look.grow > 0.0) {
        let gg = min(max((born - look.start) / look.grow, 0.0), 1.0);
        life = life * (gg * (gg * 0.92) + 0.08);
    }
    return life;
}

fn phys_heat_rgb(table: texture_2d<f32>, t: f32) -> vec3<f32> {
    if (!(t > 400.0)) {
        return vec3<f32>(0.0);
    }
    let x = min((t + -400.0) * 0.538815796, 4094.99902);
    let i = i32(x);
    let f = x - f32(i);
    let lo = textureLoad(table, vec2<i32>(i, 0), 0).xyz;
    let hi = textureLoad(table, vec2<i32>(i + 1, 0), 0).xyz;
    return f * (hi - lo) + lo;
}

fn phys_sparkle(look: PhysLook, id: u32, t: f32) -> f32 {
    if (look.twinkle_share > 0.0) {
        let rate = phys_unit_float(phys_mix32(id ^ 0x5BD1E995u)) * 0.5 + 0.75;
        let ph = rate * (t * look.twinkle_rate) + phys_unit_float(phys_mix32(id ^ 0x1B873593u));
        let f = ph - floor(ph);
        var s = 0.0;
        if (f < look.twinkle_share) {
            s = sin((f * 3.14159274) / look.twinkle_share);
        }
        return s * (s * look.twinkle) + (1.0 - look.twinkle);
    }
    let n = phys_lattice_noise(t * look.twinkle_rate, id);
    return n * (n * ((look.twinkle * 4.0) * n)) + (1.0 - look.twinkle);
}

fn phys_oklab(c: vec3<f32>) -> vec3<f32> {
    let lms = vec3<f32>(
        dot(c, vec3<f32>(0.41222146, 0.53633254, 0.051445995)),
        dot(c, vec3<f32>(0.2119035, 0.6806995, 0.10739696)),
        dot(c, vec3<f32>(0.08830246, 0.28171885, 0.6299787)),
    );
    let q = sign(lms) * pow(abs(lms), vec3<f32>(1.0 / 3.0));
    return vec3<f32>(
        dot(q, vec3<f32>(0.21045426, 0.7936178, -0.004072047)),
        dot(q, vec3<f32>(1.9779985, -2.4285922, 0.4505937)),
        dot(q, vec3<f32>(0.025904037, 0.78277177, -0.80867577)),
    );
}

fn phys_unoklab(o: vec3<f32>) -> vec3<f32> {
    let l = vec3<f32>(
        dot(o, vec3<f32>(1.0, 0.39633778, 0.21580376)),
        dot(o, vec3<f32>(1.0, -0.105561346, -0.06385417)),
        dot(o, vec3<f32>(1.0, -0.08948418, -1.2914855)),
    );
    let q = l * l * l;
    return vec3<f32>(
        dot(q, vec3<f32>(4.0767417, -3.3077116, 0.23096994)),
        dot(q, vec3<f32>(-1.268438, 2.6097574, -0.34131938)),
        dot(q, vec3<f32>(-0.0041960863, -0.7034186, 1.7076147)),
    );
}

fn phys_blend(look: PhysLook, a: vec3<f32>, b: vec3<f32>, u: f32) -> vec3<f32> {
    let mode = look.blend.x;
    if (mode >= 2u) {
        return u * (b - a) + a;
    }
    if (u <= 0.0) {
        return a;
    }
    if (u >= 1.0) {
        return b;
    }
    let p = phys_oklab(a);
    let q = phys_oklab(b);
    if (mode == 0u) {
        return phys_unoklab(u * (q - p) + p);
    }
    var ha = atan2(p.z, p.y);
    var hb = atan2(q.z, q.y);
    let ca = length(p.yz);
    let cb = length(q.yz);
    if (ca < 1e-4) {
        ha = hb;
    }
    if (cb < 1e-4) {
        hb = ha;
    }
    let d = hb - ha + 3.14159274;
    let h = ha + (d - 6.28318548 * floor(d / 6.28318548) - 3.14159274) * u;
    let c = ca + (cb - ca) * u;
    return phys_unoklab(vec3<f32>(p.x + (q.x - p.x) * u, c * cos(h), c * sin(h)));
}

fn phys_free_colour(look: PhysLook, frac: f32) -> vec3<f32> {
    let f = min(max(frac, 0.0), 1.0);
    let p2 = look.ramp_at.y;
    let p3 = look.ramp_at.z;
    var a = look.ramp[2].xyz;
    var b = look.ramp[3].xyz;
    var u = (f - p3) / max(1.0 - p3, 0.0001);
    if (look.gradient == 0u) {
        a = look.birth.xyz;
        b = look.death.xyz;
        u = frac;
    } else if (f <= p2) {
        a = look.ramp[0].xyz;
        b = look.ramp[1].xyz;
        u = f / max(p2, 0.0001);
    } else if (f <= p3) {
        a = look.ramp[1].xyz;
        b = look.ramp[2].xyz;
        u = (f - p2) / max(p3 - p2, 0.0001);
    }
    return phys_blend(look, a, b, u);
}

fn phys_life_gain(look: PhysLook, age: f32, frac: f32) -> f32 {
    let size = frac * (look.size_end - look.size_start) + look.size_start;
    var k = 1.0 / (size * size);
    if (look.fade_in > 0.0) {
        k = k * min(age / look.fade_in, 1.0);
    }
    if (look.fade_out > 0.0) {
        k = k * min((1.0 - frac) / look.fade_out, 1.0);
    }
    return k;
}

fn phys_layer_hue(look: PhysLook, c: vec3<f32>, flags: u32) -> vec3<f32> {
    var l = phys_luma(c);
    if (look.mode == PHYS_LIT) {
        l = l / max(look.albedo_luma, 0.001);
    }
    let lc = exp2(log2(max(vec3<f32>(
        f32((flags >> 18u) & 31u) * 0.0322580636,
        f32((flags >> 23u) & 31u) * 0.0322580636,
        f32(flags >> 28u) * 0.0666666701,
    ), vec3<f32>(1e-30))) * 2.2);
    return c * (1.0 - look.layer_mix) + lc * (l * look.layer_mix);
}

fn phys_speed_colour(look: PhysLook, c: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    let along = (sqrt(v.x * v.x + (v.y * v.y + v.z * v.z)) - look.slow_speed) / max(look.fast_speed - look.slow_speed, 0.0001);
    let e = min(max(along, 0.0), 1.0);
    let s = (e * e) * (3.0 - (e + e));
    var out = c * (1.0 - abs(look.speed_brightness) * select(s, 1.0 - s, look.speed_brightness > 0.0));
    if (look.speed_tint_amount > 0.0) {
        let col = select(phys_blend(look, look.slow.xyz, look.fast.xyz, s), (1.0 - s) * look.slow.xyz + s * look.fast.xyz, look.blend.x >= 2u);
        let k = (phys_luma(out) / max(phys_luma(col), 1e-6)) * look.speed_tint_amount;
        out = out * (1.0 - look.speed_tint_amount) + col * k;
    }
    return out;
}

fn phys_dissolve_gain(look: PhysLook, mid: vec3<f32>, t: f32, share: f32) -> f32 {
    let s = phys_mix32((look.seed * 0x9E3779B1u) ^ 15738u);
    let x = phys_rotate(mid * (1.0 / look.ragged_fade_size)) + t * vec3<f32>(0.11, -0.07, 0.13);
    var o = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k = k + 1u) {
        let f = phys_noise_slope(x * select(select(1.0, 2.3, k == 1u), 5.1, k == 0u), s ^ select(select(0u, 81u, k == 1u), 163u, k == 0u)).x;
        if (k == 0u) {
            o.x = f;
        } else if (k == 1u) {
            o.y = f;
        } else {
            o.z = f;
        }
    }
    let n = o.x * 0.25 + (o.y * 0.5 + o.z);
    let e = min(max(((min(max(n * 1.7 + 0.5, 0.0), 1.0) - (share - look.ragged_fade_from) / max(1.0 - look.ragged_fade_from, 0.001)) + 0.08) / 0.16, 0.0), 1.0);
    return look.ragged_fade * ((e * e) * (3.0 - (e + e))) + (1.0 - look.ragged_fade);
}

fn phys_drive(look: PhysLook, by: u32, frac: f32, p: PhysShine, salt: u32) -> f32 {
    if (by == 1u) {
        let v = length(p.speed);
        let span = look.speeds.y - look.speeds.x;
        if (span > 0.0) {
            return clamp((v - look.speeds.x) / span, 0.0, 1.0);
        }
        return select(0.0, 1.0, v >= look.speeds.x);
    }
    if (by == 2u) {
        return phys_unit_float(phys_mix32(p.id ^ salt));
    }
    return frac;
}

fn phys_life_row(table: texture_2d<f32>, row: i32, x: f32) -> vec4<f32> {
    let s = clamp(x, 0.0, 1.0) * 31.0;
    let i = min(i32(s), 30);
    let a = textureLoad(table, vec2<i32>(i, row), 0);
    let b = textureLoad(table, vec2<i32>(i + 1, row), 0);
    return (s - f32(i)) * (b - a) + a;
}

fn phys_over_life(look: PhysLook, table: texture_2d<f32>, p: PhysShine, frac: f32) -> vec4<f32> {
    let flags = look.over_life.x;
    var gain = vec3<f32>(1.0);
    var k = 1.0;
    if ((flags & 1u) != 0u) {
        k = phys_life_row(table, 1, phys_drive(look, look.over_life.y, frac, p, 0x3C6EF372u)).x;
        if (k <= 1e-4) {
            return vec4<f32>(0.0);
        }
        gain = gain / (k * k);
    }
    if ((flags & 2u) != 0u) {
        gain = gain * max(phys_life_row(table, 1, phys_drive(look, look.over_life.z, frac, p, 0xA54FF53Au)).y, 0.0);
    }
    if ((flags & 4u) != 0u) {
        let t = phys_life_row(table, 2, phys_drive(look, look.over_life.w, frac, p, 0x510E527Fu));
        gain = gain * max(t.xyz * t.w, vec3<f32>(0.0));
    }
    return vec4<f32>(gain, k);
}

fn phys_glow(look: PhysLook, table: texture_2d<f32>, p: PhysShine) -> vec4<f32> {
    let ember = (p.flags & PHYS_EMBER) != 0u;
    let life = max(p.life, 0.001);
    let frac = min(p.age / life, 1.0);
    var c = vec3<f32>(0.0);
    if (look.mode == PHYS_FREE) {
        var fade = 1.0;
        if (look.fade != 0u) {
            fade = min(p.age / 0.08, 1.0) * min((1.0 - frac) / 0.4, 1.0);
        }
        c = phys_free_colour(look, frac) * (fade * look.lum);
        if (look.twinkle > 0.0) {
            c = c * phys_sparkle(look, p.id, p.clock);
        }
        c = c * phys_life_gain(look, p.age, frac);
        if (look.core > 0.0) {
            c = phys_luma(c) * look.core + c * (1.0 - look.core);
        }
    } else if (look.mode != PHYS_LIT || ember) {
        c = phys_heat_rgb(table, (p.heat.x + p.heat.y) * 0.5) * look.emissivity;
        if (p.burning && look.tint_mix > 0.0) {
            c = c * (1.0 - look.tint_mix) + look.tint.xyz * (phys_luma(c) * look.tint_mix);
        }
        if (p.burning && look.twinkle > 0.0) {
            c = c * phys_sparkle(look, p.id, p.clock);
        }
    } else {
        c = phys_lit_dust(look, p);
    }
    if (!ember && look.layer_mix > 0.0 && p.flags >= PHYS_LAYER_COLOUR) {
        c = phys_layer_hue(look, c, p.flags);
    }
    if (look.speed_brightness != 0.0 || look.speed_tint_amount > 0.0) {
        c = phys_speed_colour(look, c, p.speed);
    }
    if (look.flake.x != 0u) {
        c = c * (1.0 - look.plate.w * phys_unit_float(phys_mix32(p.id * 0x2545F491u + 0x9E37u)));
    } else if (look.glint > 0.0) {
        let h = phys_mix32(p.id ^ 0x68BC21EBu);
        let w = ((f32(h >> 8u) * PHYS_TWO_POW_M24 + 0.5) * look.glint_rate) * 6.28318548;
        c = c * (look.glint * abs(cos(w * p.age + f32(h & 255u) * 0.0245436933)) + (1.0 - look.glint));
    }
    if (look.start_flash > 0.0) {
        var extra = 0.0;
        if (min(look.settle_secs, look.start_flash) > 0.0) {
            extra = look.start_flash * exp2(((-max(p.clock - look.start, 0.0)) / look.settle_secs) * 1.44269502);
        }
        c = c * (extra + 1.0);
    }
    if (look.ragged_fade > 0.0) {
        let share = p.age / life;
        if (share > look.ragged_fade_from) {
            c = c * phys_dissolve_gain(look, p.mid, p.clock, share);
        }
    }
    if (look.mode != PHYS_FREE) {
        c = c * phys_life_gain(look, p.age, frac);
    }
    var size = frac * (look.size_end - look.size_start) + look.size_start;
    if (look.over_life.x != 0u) {
        let o = phys_over_life(look, table, p, frac);
        c = c * o.xyz;
        size = size * o.w;
    }
    return vec4<f32>(c, p.diameter * size);
}
