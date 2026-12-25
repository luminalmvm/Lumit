const OFF_ABS: f32 = 3.0;
const OFF_REL: f32 = 0.05;
const OFF_MOST: f32 = 4.0;
const SHARE_FLOOR: f32 = 1e-4;
const PATCH_ROWS: f32 = 180.0;
const PATCH_FALL: f32 = 0.14;
const NO_BETTER_LO: f32 = 0.8;
const NO_BETTER_HI: f32 = 1.4;
const APART_LO: f32 = 0.02;
const APART_HI: f32 = 0.06;
const DIFFER_LO: f32 = 0.04;
const DIFFER_HI: f32 = 0.08;
const AT_ODDS_LO: f32 = 0.3;
const AT_ODDS_HI: f32 = 0.6;

struct Passing {
    m: vec2f,
    off: vec2f,
    there: vec2f,
    bad: f32,
}

fn in_frame(at: vec2f) -> bool {
    return all(at >= vec2f(-0.5)) && all(at <= motion_size() - 0.5);
}

fn passing(m: vec2f, at: vec2f, phase: f32) -> Passing {
    let pa = at - phase * m;
    let pb = at + (1.0 - phase) * m;
    let slack = OFF_REL * length(m) + OFF_ABS;
    let apart = vec2f(length(motion_at(0u, pa) - m), length(motion_at(1u, pb) + m));
    let off = min(apart / slack, vec2f(OFF_MOST));
    let there = select(vec2f(0.0), vec2f(1.0), vec2<bool>(in_frame(pa), in_frame(pb)));
    let bad = mix(vec2f(1.0), off, there);
    return Passing(m, off, there, bad.x + bad.y);
}

fn likelier(a: Passing, b: Passing) -> Passing {
    if (b.bad < a.bad) {
        return b;
    }
    return a;
}

fn motion_through(at: vec2f, phase: f32) -> Passing {
    let on = motion_at(0u, at);
    let back = -motion_at(1u, at);
    var best = passing(on, at, phase);
    best = likelier(best, passing(back, at, phase));
    best = likelier(best, passing(motion_at(0u, at - phase * on), at, phase));
    return likelier(best, passing(-motion_at(1u, at + (1.0 - phase) * back), at, phase));
}

fn cubic(t: f32) -> vec4f {
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * vec4f(
        2.0 * t2 - t3 - t,
        3.0 * t3 - 5.0 * t2 + 2.0,
        4.0 * t2 - 3.0 * t3 + t,
        t3 - t2,
    );
}

fn sharp(which: u32, at: vec2f, size: vec2f) -> vec4f {
    let held = clamp(at, vec2f(0.0), size - 1.0);
    let first = vec2i(floor(held));
    let t = held - floor(held);
    let across = cubic(t.x);
    let down = cubic(t.y);
    var sum = vec4f(0.0);
    var low = vec4f(1e30);
    var high = vec4f(-1e30);
    for (var j = 0; j < 4; j++) {
        var row = vec4f(0.0);
        for (var i = 0; i < 4; i++) {
            let c = picture_at(which, first + vec2i(i - 1, j - 1));
            row += across[i] * c;
            if ((i == 1 || i == 2) && (j == 1 || j == 2)) {
                low = min(low, c);
                high = max(high, c);
            }
        }
        sum += down[j] * row;
    }
    return clamp(sum, low, high);
}

fn lit(which: u32, at: vec2i) -> f32 {
    return brightness(picture_at(which, at));
}

fn lit_between(which: u32, at: vec2f) -> f32 {
    let q = vec2i(floor(at));
    let t = at - floor(at);
    let top = mix(lit(which, q), lit(which, q + vec2i(1, 0)), t.x);
    let low = mix(lit(which, q + vec2i(0, 1)), lit(which, q + vec2i(1, 1)), t.x);
    return mix(top, low, t.y);
}

fn within(at: vec2f, size: vec2f) -> bool {
    return all(at >= vec2f(0.0)) && all(at <= size - 1.0);
}

fn motion_fails(pixel: vec2f, back: vec2f, onto: vec2f, size: vec2f) -> f32 {
    let start = vec2i(round(pixel + back));
    let across = vec2f(start) - back + onto;
    let step = max(size.y / PATCH_ROWS, 1.0);
    var moved = 0.0;
    var still = 0.0;
    var total = 0.0;
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            if (((i + j) & 1) != 0) {
                continue;
            }
            let by = vec2i(round(step * vec2f(f32(i), f32(j))));
            let sent = vec2f(start + by);
            let met = across + vec2f(by);
            if (!within(sent, size) || !within(met, size)) {
                continue;
            }
            let weight = exp(-PATCH_FALL * f32(i * i + j * j));
            moved += weight * abs(lit(0u, start + by) - lit_between(1u, met));
            still += weight * abs(lit(0u, vec2i(pixel) + by) - lit(1u, vec2i(pixel) + by));
            total += weight;
        }
    }
    let ratio = moved / max(still, 1e-3);
    return smoothstep(NO_BETTER_LO, NO_BETTER_HI, ratio) * smoothstep(APART_LO, APART_HI, moved / max(total, 1.0));
}

fn at_odds(a: vec4f, b: vec4f, made: vec4f, pixel: vec2i, phase: f32) -> f32 {
    let differ = abs(brightness(a) - brightness(b));
    let plain = mix(picture_at(0u, pixel), picture_at(1u, pixel), phase);
    let ratio = differ / max(abs(brightness(made) - brightness(plain)), 1e-3);
    return smoothstep(DIFFER_LO, DIFFER_HI, differ) * smoothstep(AT_ODDS_LO, AT_ODDS_HI, ratio);
}

struct Made {
    picture: vec4f,
    sure: f32,
}

fn in_between(at: vec2f, pixel: vec2f, pixels_per_motion: f32, size: vec2f, phase: f32, both_ways: bool) -> Made {
    let best = motion_through(at, phase);
    let back = -phase * best.m;
    let onto = (1.0 - phase) * best.m;
    let a = sharp(0u, pixel + pixels_per_motion * back, size);
    let b = sharp(1u, pixel + pixels_per_motion * onto, size);
    let seen = 1.0 - smoothstep(vec2f(0.5 * OFF_MOST), vec2f(OFF_MOST), best.off);
    var kept = vec2f(1.0);
    if (!both_ways) {
        let trust = vec2f(trust_at(0u, at + back), trust_at(1u, at + onto));
        kept = (1.0 - (1.0 - seen) * trust) * best.there;
    }
    let share = vec2f(1.0 - phase, phase) * (kept + SHARE_FLOOR);
    let picture = (share.x * a + share.y * b) / (share.x + share.y);
    let shown = seen * best.there;
    var sure = min(2.0 * (shown.x + shown.y), 1.0);
    let both = min(shown.x, shown.y) * at_odds(a, b, picture, vec2i(pixel), phase);
    if (both > 0.0) {
        sure *= 1.0 - both * motion_fails(pixel, pixels_per_motion * back, pixels_per_motion * onto, size);
    }
    return Made(picture, sure);
}
