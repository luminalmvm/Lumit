struct Params {
    /// @choice("Luminance", "Red", "Green", "Blue", "Alpha") @default("Luminance") Channel
    channel: u32,
    /// @slider(0, 0.5) @default(0.1) Interval
    interval: f32,
    /// @slider(-1, 1) @default(0) Offset
    offset: f32,
    /// @slider(0, 1) @default(0) Lowest level
    lowest_level: f32,
    /// @slider(0, 1) @default(0) Highest level
    highest_level: f32,
    /// @slider(0, 10) @default(1.5) @unit(px) Width
    width: f32,
    /// @counter(0, 20) @default(5) Index every
    index_every: i32,
    /// @slider(0, 20) @default(3) @unit(px) Index width
    index_width: f32,
    /// @slider(0, 40) @default(0) @unit(px) Fade from
    fade_from: f32,
    /// @slider(0, 40) @default(0) @unit(px) Fade to
    fade_to: f32,
    /// @slider(0, 10) @default(0) @unit(px) Softness
    softness: f32,
    /// @slider(0, 20) @default(1) @unit(px) Smoothing
    smoothing: f32,
    /// @slider(0, 1) @default(0) Break at
    break_at: f32,
    /// @default(0, 0, 0, 1) Colour
    colour: vec4<f32>,
    /// @toggle @default(true) Composite on original
    composite: u32,
};

fn ct_at(uv: vec2<f32>) -> vec2<i32> {
    return vec2<i32>(floor(uv * lumit_size() + vec2<f32>(lumit.roi_offset)));
}

fn ct_pixel(t: texture_2d<f32>, at: vec2<i32>) -> vec4<f32> {
    return textureLoad(t, clamp(at, vec2<i32>(0), vec2<i32>(textureDimensions(t)) - 1), 0);
}

fn ct_source(at: vec2<i32>) -> vec2<f32> {
    var c = vec4<f32>(0.0);
    if (lumit.input2_on <= 0.5) {
        c = ct_pixel(src, at);
    } else if (all(textureDimensions(input2) == textureDimensions(src))) {
        c = ct_pixel(input2, at);
    } else {
        c = lumit_sample2((vec2<f32>(at) + 0.5 - vec2<f32>(lumit.roi_offset)) / lumit_size());
    }
    return ct_channel(c);
}

fn ct_channel(c: vec4<f32>) -> vec2<f32> {
    switch p.channel {
        case 1u: { return vec2<f32>(c.r, c.a); }
        case 2u: { return vec2<f32>(c.g, c.a); }
        case 3u: { return vec2<f32>(c.b, c.a); }
        case 4u: { return vec2<f32>(c.a, 1.0); }
        default: { return vec2<f32>(dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), c.a); }
    }
}

fn ct_split(v: f32) -> vec2<f32> {
    let hi = unpack2x16float(pack2x16float(vec2<f32>(clamp(v, -65000.0, 65000.0), 0.0))).x;
    return vec2<f32>(hi, v - hi);
}

fn ct_tap(at: vec2<i32>, first: bool) -> vec2<f32> {
    if (first) {
        return ct_source(at);
    }
    let q = ct_pixel(pass_across, at);
    return vec2<f32>(q.r + q.g, q.b + q.a);
}

fn ct_along(at: vec2<i32>, dir: vec2<i32>, x: f32, first: bool) -> vec2<f32> {
    let i = floor(x);
    let a = ct_tap(at + dir * i32(i), first);
    if (x == i) {
        return a;
    }
    return mix(a, ct_tap(at + dir * (i32(i) + 1), first), x - i);
}

fn ct_v(t: vec2<f32>) -> f32 {
    return select(0.0, t.x / t.y, t.y > 1e-4);
}

fn ct_jump(rise: f32, prev: f32) -> bool {
    return p.break_at > 0.0 && abs(rise - prev) > p.break_at && abs(rise) > abs(prev);
}

fn ct_side(at: vec2<i32>, dir: vec2<i32>, here: vec2<f32>, sigma: f32, first: bool) -> vec3<f32> {
    let gap = select(sigma * 3.0 / 64.0, 1.0, sigma < 42.0);
    let reach = min(i32(ceil(sigma * 3.0 / gap)), 128);
    var last = here;
    var prev = 0.0;
    if (p.break_at > 0.0) {
        prev = ct_v(here) - ct_v(ct_along(at, dir, -gap, first));
    }
    var sum = vec3<f32>(0.0);
    for (var i = 1; i <= reach; i++) {
        let x = f32(i) * gap;
        let s = ct_along(at, dir, x, first);
        if (p.break_at > 0.0) {
            if (s.y > 1e-4 && last.y > 1e-4) {
                let rise = ct_v(s) - ct_v(last);
                if (ct_jump(rise, prev)) {
                    break;
                }
                prev = rise;
            }
            last = s;
        }
        sum += vec3<f32>(s, 1.0) * exp(-0.5 * x * x / max(sigma * sigma, 1e-6));
    }
    return sum;
}

struct CtPairs {
    sum: vec4<f32>,
    total: f32,
};

fn ct_pairs(t: texture_2d<f32>, at: vec2<i32>, dir: vec2<i32>, sigma: f32, reach: i32) -> CtPairs {
    let size = vec2<f32>(textureDimensions(t));
    let mid = vec2<f32>(at) + 0.5;
    let way = vec2<f32>(dir);
    let fall = -0.5 / max(sigma * sigma, 1e-6);
    var out = CtPairs(ct_pixel(t, at), 1.0);
    for (var i = 1; i <= reach; i += 2) {
        let x = f32(i);
        let near = exp(fall * x * x);
        let next = select(0.0, exp(fall * (x + 1.0) * (x + 1.0)), i < reach);
        let w = near + next;
        let o = way * (x + next / max(w, 1e-30));
        let a = textureSampleLevel(t, lumit_between, (mid - o) / size, 0.0);
        let b = textureSampleLevel(t, lumit_between, (mid + o) / size, 0.0);
        out.sum += (a + b) * w;
        out.total += 2.0 * w;
    }
    return out;
}

fn ct_unblended(at: vec2<i32>, dir: vec2<i32>, sigma: f32, reach: i32) -> CtPairs {
    let fall = -0.5 / max(sigma * sigma, 1e-6);
    var out = CtPairs(ct_pixel(pass_across, at), 1.0);
    for (var i = 1; i <= reach; i += 2) {
        let a = ct_pixel(pass_across, at - dir * i);
        let b = ct_pixel(pass_across, at + dir * i);
        let c = ct_pixel(pass_across, at - dir * (i + 1));
        let d = ct_pixel(pass_across, at + dir * (i + 1));
        let x = f32(i);
        let near = exp(fall * x * x);
        let next = select(0.0, exp(fall * (x + 1.0) * (x + 1.0)), i < reach);
        out.sum += (a + b) * near + (c + d) * next;
        out.total += 2.0 * (near + next);
    }
    return out;
}

fn ct_blur(uv: vec2<f32>, dir: vec2<i32>, first: bool) -> vec4<f32> {
    let at = ct_at(uv);
    let sigma = max(p.smoothing * lumit.comp_scale, 0.0);
    let mapped = lumit.input2_on > 0.5;
    if (p.break_at <= 0.0 && sigma < 42.0
        && (!first || !mapped || all(textureDimensions(input2) == textureDimensions(src)))) {
        let reach = i32(ceil(sigma * 3.0));
        var out: CtPairs;
        if (!first) {
            out = ct_unblended(at, dir, sigma, reach);
        } else if (mapped) {
            out = ct_pairs(input2, at, dir, sigma, reach);
        } else {
            out = ct_pairs(src, at, dir, sigma, reach);
        }
        let sum = out.sum / out.total;
        var level = vec2<f32>(sum.r + sum.g, sum.b + sum.a);
        if (first) {
            level = ct_channel(sum);
        }
        return vec4<f32>(ct_split(level.x), ct_split(level.y));
    }
    let here = ct_tap(at, first);
    let sum = vec3<f32>(here, 1.0) + ct_side(at, -dir, here, sigma, first)
        + ct_side(at, dir, here, sigma, first);
    let v = sum.xy / sum.z;
    return vec4<f32>(ct_split(v.x), ct_split(v.y));
}

fn across(uv: vec2<f32>) -> vec4<f32> {
    return ct_blur(uv, vec2<i32>(1, 0), true);
}

fn down(uv: vec2<f32>) -> vec4<f32> {
    return ct_blur(uv, vec2<i32>(0, 1), false);
}

fn ct_level(at: vec2<i32>) -> vec2<f32> {
    let q = ct_pixel(pass_down, at);
    let a = q.b + q.a;
    if (a <= 1e-4) {
        return vec2<f32>(0.0, 0.0);
    }
    return vec2<f32>((q.r + q.g) / a, a);
}

fn ct_slope(c: f32, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let has_a = a.y > 1e-4;
    let has_b = b.y > 1e-4;
    let da = select(0.0, c - a.x, has_a);
    let db = select(0.0, b.x - c, has_b);
    if (!(has_a && has_b)) {
        return da + db;
    }
    if (p.break_at > 0.0 && abs(da - db) > p.break_at) {
        return select(db, da, abs(da) < abs(db));
    }
    return 0.5 * (b.x - a.x);
}

fn ct_cover(d: f32, half: f32, aa: f32) -> f32 {
    let lo = max(d - half, -0.5 * aa);
    let hi = min(d + half, 0.5 * aa);
    return max(hi - lo, 0.0) / aa;
}

fn ct_crowd(gap: f32, width: f32, aa: f32) -> f32 {
    let lo = max(p.fade_from * lumit.comp_scale, 0.0);
    let hi = max(p.fade_to * lumit.comp_scale, 0.0);
    if (lo <= 0.0 && hi <= 0.0) {
        return clamp((gap - width - aa) / (width + aa), 0.0, 1.0);
    }
    if (hi <= lo) {
        return step(lo, gap);
    }
    return smoothstep(lo, hi, gap);
}

fn ct_kept(level: f32, interval: f32) -> f32 {
    let lo = min(p.lowest_level, p.highest_level);
    let hi = max(p.lowest_level, p.highest_level);
    if (lo == 0.0 && hi == 0.0) {
        return 1.0;
    }
    return clamp((level - lo) / interval + 1.0, 0.0, 1.0) * clamp((hi - level) / interval + 1.0, 0.0, 1.0);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let at = ct_at(uv);
    let here = ct_pixel(src, at);
    let base = select(vec4<f32>(0.0), here, p.composite == 1u);
    let interval = p.interval;
    if (interval <= 0.0) {
        return base;
    }
    let c = ct_level(at);
    if (c.y <= 1e-4) {
        return base;
    }
    let l = ct_level(at - vec2<i32>(1, 0));
    let r = ct_level(at + vec2<i32>(1, 0));
    let u = ct_level(at - vec2<i32>(0, 1));
    let d = ct_level(at + vec2<i32>(0, 1));
    let grad = vec2<f32>(ct_slope(c.x, l, r), ct_slope(c.x, u, d)) / interval;
    let slope = length(grad);
    if (slope <= 1e-6) {
        return base;
    }
    let f = (c.x - p.offset) / interval;
    let k = round(f);
    let gap = 1.0 / slope;
    let aa = 1.0 + max(p.softness * lumit.comp_scale, 0.0);
    let n = max(p.index_every, 0);
    let fine = max(p.width * lumit.comp_scale, 0.0);
    let heavy = max(p.index_width * lumit.comp_scale, 0.0);
    var cover = 0.0;
    var on_index = false;
    let kept = ct_kept(p.offset + k * interval, interval);
    if (n > 0) {
        let fi = f / f32(n);
        on_index = k - f32(n) * floor(k / f32(n)) < 0.5;
        let di = abs(fi - round(fi)) * f32(n) / slope;
        let crowd = ct_crowd(gap * f32(n), heavy, aa);
        cover = ct_cover(di, heavy * 0.5, aa) * crowd;
    }
    if (!on_index) {
        let crowd = ct_crowd(gap, fine, aa);
        cover = max(cover, ct_cover(abs(f - k) / slope, fine * 0.5, aa) * crowd);
    }
    cover *= kept * clamp(c.y, 0.0, 1.0) * clamp(p.colour.a, 0.0, 1.0);
    let ink = vec4<f32>(p.colour.rgb, 1.0) * cover;
    return ink + base * (1.0 - cover);
}
