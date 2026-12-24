struct Params {
    /// @slider(2, 40) @default(8) @unit(px) Spacing
    spacing: f32,
    /// @choice("Angle", "Map slope", "Map channels", "Map position") @default("Map slope") Direction
    direction: u32,
    /// @dial @default(0) Angle
    angle: f32,
    /// @choice("Luminance", "Red", "Green", "Blue", "Alpha") @default("Luminance") @enabled_if(direction=1) Slope channel
    slope_channel: u32,
    /// @slider(0, 50) @default(4) @unit(px) @enabled_if(direction!=0) Map softness
    map_softness: f32,
    /// @counter(1, 4) @default(1) Passes
    passes: i32,
    /// @slider(0, 10) @default(0) @unit(px) Softness
    softness: f32,
    /// @slider(-100, 100) @default(0) Tone
    tone: f32,
    /// @toggle @default(0) Reverse
    reverse: u32,
    /// @default(0, 0, 0, 1) Ink
    ink: vec4<f32>,
    /// @default(1, 1, 1, 1) Paper
    paper: vec4<f32>,
};

const HT_SETS: f32 = 16.0;
const HT_PI: f32 = 3.14159265;

fn ht_split(v: f32) -> vec2<f32> {
    let hi = unpack2x16float(pack2x16float(vec2<f32>(clamp(v, -65000.0, 65000.0), 0.0))).x;
    return vec2<f32>(hi, v - hi);
}

fn ht_at(uv: vec2<f32>) -> vec2<i32> {
    return vec2<i32>(floor(uv * lumit_size() + vec2<f32>(lumit.roi_offset)));
}

fn ht_pixel(t: texture_2d<f32>, at: vec2<i32>) -> vec4<f32> {
    return textureLoad(t, clamp(at, vec2<i32>(0), vec2<i32>(textureDimensions(t)) - 1), 0);
}

fn ht_raw(at: vec2<i32>) -> vec4<f32> {
    if (lumit.input2_on > 0.5) {
        if (any(textureDimensions(input2) != textureDimensions(src))) {
            return lumit_sample2((vec2<f32>(at) + 0.5 - vec2<f32>(lumit.roi_offset)) / lumit_size());
        }
        return ht_pixel(input2, at);
    }
    return ht_pixel(src, at);
}

fn ht_place(at: vec2<i32>) -> vec4<f32> {
    let c = ht_raw(at);
    if (c.a <= 1e-4) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(c.rgb / c.a, c.a);
}

fn ht_frame(at: vec2<i32>) -> mat3x3<f32> {
    let c = ht_place(at);
    let l = ht_place(at - vec2<i32>(1, 0));
    let r = ht_place(at + vec2<i32>(1, 0));
    let u = ht_place(at - vec2<i32>(0, 1));
    let d = ht_place(at + vec2<i32>(0, 1));
    let pl = select(c.xyz, l.xyz, l.w > 1e-4);
    let pr = select(c.xyz, r.xyz, r.w > 1e-4);
    let pu = select(c.xyz, u.xyz, u.w > 1e-4);
    let pd = select(c.xyz, d.xyz, d.w > 1e-4);
    let sx = select(0.5, 1.0, (l.w > 1e-4) != (r.w > 1e-4));
    let sy = select(0.5, 1.0, (u.w > 1e-4) != (d.w > 1e-4));
    return mat3x3<f32>((pr - pl) * sx, (pd - pu) * sy, c.xyz);
}

fn ht_fall(f: mat3x3<f32>) -> vec2<f32> {
    let a = f[0];
    let b = f[1];
    let det = a.x * b.y - a.y * b.x;
    if (abs(det) <= 1e-12) {
        return vec2<f32>(0.0);
    }
    return vec2<f32>(b.y * a.z - a.y * b.z, a.x * b.z - b.x * a.z) / det;
}

fn fall(uv: vec2<f32>) -> vec4<f32> {
    if (p.direction != 3u) {
        return vec4<f32>(0.0);
    }
    let at = ht_at(uv);
    let a = ht_raw(at).a;
    let g = ht_fall(ht_frame(at));
    return vec4<f32>(g / sqrt(1.0 + dot(g, g)) * a, a, 0.0);
}

fn ht_channel(c: vec4<f32>) -> vec2<f32> {
    switch p.slope_channel {
        case 1u: { return vec2<f32>(c.r, c.a); }
        case 2u: { return vec2<f32>(c.g, c.a); }
        case 3u: { return vec2<f32>(c.b, c.a); }
        case 4u: { return vec2<f32>(c.a, 1.0); }
        default: { return vec2<f32>(dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), c.a); }
    }
}

fn ht_map(at: vec2<i32>) -> vec4<f32> {
    if (p.direction == 3u) {
        return ht_pixel(pass_fall, at);
    }
    let c = ht_raw(at);
    if (p.direction == 2u) {
        let s = lumit_unpremult(c);
        return vec4<f32>((s.r - 0.5) * c.a, (s.g - 0.5) * c.a, c.a, 0.0);
    }
    return vec4<f32>(ht_channel(c), 0.0, 0.0);
}

struct HtPairs {
    sum: vec4<f32>,
    total: f32,
};

fn ht_pairs(t: texture_2d<f32>, at: vec2<i32>, dir: vec2<i32>, sigma: f32, reach: i32) -> HtPairs {
    let size = vec2<f32>(textureDimensions(t));
    let mid = vec2<f32>(at) + 0.5;
    let way = vec2<f32>(dir);
    let fall = -0.5 / max(sigma * sigma, 1e-6);
    var out = HtPairs(ht_pixel(t, at), 1.0);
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

fn ht_unblended(at: vec2<i32>, dir: vec2<i32>, sigma: f32, reach: i32) -> HtPairs {
    let fall = -0.5 / max(sigma * sigma, 1e-6);
    var out = HtPairs(ht_pixel(pass_across, at), 1.0);
    for (var i = 1; i <= reach; i += 2) {
        let a = ht_pixel(pass_across, at - dir * i);
        let b = ht_pixel(pass_across, at + dir * i);
        let c = ht_pixel(pass_across, at - dir * (i + 1));
        let d = ht_pixel(pass_across, at + dir * (i + 1));
        let x = f32(i);
        let near = exp(fall * x * x);
        let next = select(0.0, exp(fall * (x + 1.0) * (x + 1.0)), i < reach);
        out.sum += (a + b) * near + (c + d) * next;
        out.total += 2.0 * (near + next);
    }
    return out;
}

fn ht_tap(at: vec2<i32>, first: bool) -> vec4<f32> {
    if (first) {
        return ht_map(at);
    }
    return ht_pixel(pass_across, at);
}

fn ht_along(at: vec2<i32>, dir: vec2<i32>, x: f32, first: bool) -> vec4<f32> {
    let i = floor(x);
    let a = ht_tap(at + dir * i32(i), first);
    if (x == i) {
        return a;
    }
    return mix(a, ht_tap(at + dir * (i32(i) + 1), first), x - i);
}

fn ht_wide(at: vec2<i32>, dir: vec2<i32>, sigma: f32, gap: f32, reach: i32, first: bool) -> HtPairs {
    var out = HtPairs(ht_tap(at, first), 1.0);
    for (var i = 1; i <= reach; i++) {
        let x = f32(i) * gap;
        let w = exp(-0.5 * x * x / max(sigma * sigma, 1e-6));
        out.sum += (ht_along(at, dir, x, first) + ht_along(at, dir, -x, first)) * w;
        out.total += 2.0 * w;
    }
    return out;
}

fn ht_blur(uv: vec2<f32>, dir: vec2<i32>, first: bool) -> vec4<f32> {
    if (p.direction == 0u) {
        return vec4<f32>(0.0);
    }
    let sigma = max(p.map_softness * lumit.comp_scale, 0.0);
    let gap = select(sigma * 3.0 / 64.0, 1.0, sigma < 42.0);
    let reach = min(i32(ceil(sigma * 3.0 / gap)), 128);
    let at = ht_at(uv);
    let mapped = lumit.input2_on > 0.5;
    let same = !mapped || all(textureDimensions(input2) == textureDimensions(src));
    var raw = false;
    var out: HtPairs;
    if (first && gap == 1.0 && p.direction == 1u && same) {
        raw = true;
        if (mapped) {
            out = ht_pairs(input2, at, dir, sigma, reach);
        } else {
            out = ht_pairs(src, at, dir, sigma, reach);
        }
    } else if (!first && gap == 1.0) {
        out = ht_unblended(at, dir, sigma, reach);
    } else {
        out = ht_wide(at, dir, sigma, gap, reach, first);
    }
    let sum = out.sum / max(out.total, 1e-6);
    if (p.direction >= 2u) {
        return sum;
    }
    var level = sum.xy;
    if (raw) {
        level = ht_channel(sum);
    } else if (!first) {
        level = vec2<f32>(sum.r + sum.g, sum.b + sum.a);
    }
    return vec4<f32>(ht_split(level.x), ht_split(level.y));
}

fn across(uv: vec2<f32>) -> vec4<f32> {
    return ht_blur(uv, vec2<i32>(1, 0), true);
}

fn down(uv: vec2<f32>) -> vec4<f32> {
    return ht_blur(uv, vec2<i32>(0, 1), false);
}

fn ht_level(at: vec2<i32>) -> vec2<f32> {
    let q = ht_pixel(pass_down, at);
    let a = q.b + q.a;
    if (a <= 1e-4) {
        return vec2<f32>(0.0, 0.0);
    }
    return vec2<f32>((q.r + q.g) / a, a);
}

fn ht_flow(at: vec2<i32>) -> vec2<f32> {
    if (p.direction == 3u) {
        let g = ht_pixel(pass_down, at).xy;
        return vec2<f32>(-g.y, g.x);
    }
    if (p.direction == 2u) {
        return ht_pixel(pass_down, at).xy;
    }
    let c = ht_level(at);
    if (c.y <= 1e-4) {
        return vec2<f32>(0.0);
    }
    let l = ht_level(at - vec2<i32>(1, 0));
    let r = ht_level(at + vec2<i32>(1, 0));
    let u = ht_level(at - vec2<i32>(0, 1));
    let d = ht_level(at + vec2<i32>(0, 1));
    let vl = select(c.x, l.x, l.y > 1e-4);
    let vr = select(c.x, r.x, r.y > 1e-4);
    let vu = select(c.x, u.x, u.y > 1e-4);
    let vd = select(c.x, d.x, d.y > 1e-4);
    let sx = select(0.5, 1.0, (l.y > 1e-4) != (r.y > 1e-4));
    let sy = select(0.5, 1.0, (u.y > 1e-4) != (d.y > 1e-4));
    let v = vec2<f32>((vu - vd) * sy, (vr - vl) * sx) * 2.0;
    return select(v, vec2<f32>(0.0), c.y < 0.99999 && dot(v, v) < 1.6e-9);
}

fn ht_area(x: f32, weight: f32) -> f32 {
    return floor(x) * weight + min(fract(x), weight);
}

fn ht_rule(phase: f32, span: f32, weight: f32) -> f32 {
    let x = fract(phase) + weight * 0.5;
    let s = max(span, 1e-6);
    return clamp((ht_area(x + s * 0.5, weight) - ht_area(x - s * 0.5, weight)) / s, 0.0, 1.0);
}

fn ht_lines(xy: vec2<f32>, a: f32, weight: f32, aa: f32) -> f32 {
    let spacing = max(p.spacing * lumit.comp_scale, 1.0);
    let phase = dot(xy, vec2<f32>(-sin(a), cos(a))) / spacing;
    return ht_rule(phase, aa / spacing, weight);
}

fn ht_comb(f: mat3x3<f32>, a: f32, weight: f32, aa: f32) -> f32 {
    let n = vec2<f32>(-sin(a), cos(a));
    let u = dot(f[2].xy, n);
    let fw = length(vec2<f32>(dot(f[0].xy, n), dot(f[1].xy, n)));
    if (fw <= 1e-9) {
        return 0.0;
    }
    let l = log2(max(p.spacing * lumit.comp_scale, 1.0) * 1.41421356 * fw);
    let k = floor(l);
    let gap = exp2(k);
    let near = ht_rule(u / gap, aa * fw / gap, weight);
    let far = ht_rule(u / (2.0 * gap), aa * fw / (2.0 * gap), weight);
    return mix(near, far, smoothstep(0.2, 0.8, l - k));
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let at = ht_at(uv);
    let here = ht_pixel(src, at);
    if (here.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    let straight = lumit_unpremult(here);
    var dark = 1.0 - clamp(dot(straight.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    if (p.reverse == 1u) {
        dark = 1.0 - dark;
    }
    if (p.tone != 0.0 && dark > 0.0) {
        dark = pow(dark, exp2(-p.tone / 50.0));
    }
    var theta = 0.0;
    if (p.direction != 0u && dark > 0.0) {
        let v = ht_flow(at);
        if (length(v) > 1e-6) {
            theta = atan2(v.y, v.x);
        }
    }
    var placed = false;
    var f = mat3x3<f32>(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    if (p.direction == 3u) {
        f = ht_frame(at);
        let a = f[0];
        let b = f[1];
        placed = ht_raw(at).a > 1e-4 && abs(a.x * b.y - a.y * b.x) > 1e-12;
    }
    let xy = uv * lumit_size();
    let aa = 1.0 + max(p.softness * lumit.comp_scale, 0.0);
    let count = clamp(p.passes, 1, 4);
    let step_angle = HT_PI / HT_SETS;
    let sector = theta / step_angle;
    let blend = smoothstep(0.4, 0.6, fract(sector));
    let angle = radians(p.angle) + floor(sector) * step_angle;
    let depth = dark * f32(count);
    let active_count = ceil(depth);
    let total = active_count * (depth - (active_count - 1.0) * 0.5);
    var clear = 1.0;
    for (var j = 0; j < count; j++) {
        let strength = depth - f32(j);
        if (strength <= 0.0) {
            break;
        }
        var weight = dark;
        if (count > 1) {
            weight = 1.0 - pow(1.0 - dark, strength / total);
        }
        let a = angle + f32(j) * HT_PI / f32(count);
        var cover = 0.0;
        if (placed) {
            cover = mix(ht_comb(f, a, weight, aa), ht_comb(f, a + step_angle, weight, aa), blend);
        } else {
            cover = mix(ht_lines(xy, a, weight, aa), ht_lines(xy, a + step_angle, weight, aa), blend);
        }
        clear *= 1.0 - cover;
    }
    let c = mix(lumit_premult(p.paper), lumit_premult(p.ink), 1.0 - clear);
    return c * here.a;
}
