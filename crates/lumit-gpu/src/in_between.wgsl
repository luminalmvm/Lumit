const OFF_ABS: f32 = 3.0;
const OFF_REL: f32 = 0.05;
const OFF_MOST: f32 = 4.0;
const SHARE_FLOOR: f32 = 1e-4;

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
    return Made(picture, min(2.0 * dot(seen, best.there), 1.0));
}
