const K_WALLS: u32 = 0u;
const K_RECT: u32 = 1u;
const K_SHAPES: u32 = 2u;
const K_FLOOR: u32 = 3u;
const K_MODEL: u32 = 4u;

const SIM_EDGE: f32 = 0.01;

struct Collider {
    from0: vec4<f32>,
    from1: vec4<f32>,
    from2: vec4<f32>,
    to0: vec4<f32>,
    to1: vec4<f32>,
    to2: vec4<f32>,
    was_from0: vec4<f32>,
    was_from1: vec4<f32>,
    was_from2: vec4<f32>,
    was_to0: vec4<f32>,
    was_to1: vec4<f32>,
    was_to2: vec4<f32>,
    lo: vec2<f32>,
    hi: vec2<f32>,
    kind: u32,
    first: u32,
    n: u32,
    cell: f32,
    grid: vec4<u32>,
};

struct SimHit {
    s: f32,
    n: vec3<f32>,
    which: u32,
    at: vec3<f32>,
    moving: vec3<f32>,
    out: f32,
};

fn sim_distance(c: u32, g: vec3<f32>) -> f32 {
    let size = colliders[c].grid.yzw;
    let top = vec3<f32>(size) - vec3<f32>(1.0, 1.0, 1.0);
    if (any(g < vec3<f32>(-SIM_EDGE)) || any(g > top + vec3<f32>(SIM_EDGE))) {
        return 1e9;
    }
    let f = clamp(floor(g), vec3<f32>(0.0), top - vec3<f32>(1.0));
    let x = clamp(g - f, vec3<f32>(0.0), vec3<f32>(1.0));
    let i = vec3<u32>(f);
    let base = colliders[c].grid.x + i.x + i.y * size.x + i.z * size.x * size.y;
    let dy = size.x;
    let dz = size.x * size.y;
    let y0 = mix(mix(sim_sdf(base), sim_sdf(base + 1u), x.x), mix(sim_sdf(base + dy), sim_sdf(base + dy + 1u), x.x), x.y);
    let y1 = mix(mix(sim_sdf(base + dz), sim_sdf(base + dz + 1u), x.x), mix(sim_sdf(base + dz + dy), sim_sdf(base + dz + dy + 1u), x.x), x.y);
    return mix(y0, y1, x.z);
}

fn sim_edge(e: u32) -> vec4<f32> {
    return vec4<f32>(
        bitcast<f32>(sim_word(e * 4u)),
        bitcast<f32>(sim_word(e * 4u + 1u)),
        bitcast<f32>(sim_word(e * 4u + 2u)),
        bitcast<f32>(sim_word(e * 4u + 3u)),
    );
}

fn sim_own(c: u32, pose: f32, q: vec4<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(mix(colliders[c].was_from0, colliders[c].from0, pose), q),
        dot(mix(colliders[c].was_from1, colliders[c].from1, pose), q),
        dot(mix(colliders[c].was_from2, colliders[c].from2, pose), q),
    );
}

fn sim_back(c: u32, pose: f32, own: vec3<f32>) -> vec3<f32> {
    let q = vec4<f32>(own, 1.0);
    return vec3<f32>(
        dot(mix(colliders[c].was_to0, colliders[c].to0, pose), q),
        dot(mix(colliders[c].was_to1, colliders[c].to1, pose), q),
        dot(mix(colliders[c].was_to2, colliders[c].to2, pose), q),
    );
}

fn sim_moving(c: u32, own: vec3<f32>, span: vec3<f32>) -> vec3<f32> {
    if (span.z <= 0.0) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    return (sim_back(c, span.y, own) - sim_back(c, span.x, own)) / span.z;
}

fn sim_model(c: u32, pose_a: f32, a1: vec4<f32>, b1: vec4<f32>, span: vec3<f32>, best: ptr<function, SimHit>) {
    let ga = sim_own(c, pose_a, a1);
    let gb = sim_own(c, span.y, b1);
    let seg = gb - ga;
    let size = vec3<f32>(colliders[c].grid.yzw) - vec3<f32>(1.0, 1.0, 1.0);
    var t0 = 0.0;
    var t1 = 1.0;
    for (var k = 0u; k < 3u; k = k + 1u) {
        if (abs(seg[k]) < 1e-9) {
            if (ga[k] < 0.0 || ga[k] >= size[k]) {
                return;
            }
        } else {
            let p = (0.0 - ga[k]) / seg[k];
            let q = (size[k] - ga[k]) / seg[k];
            t0 = max(t0, min(p, q));
            t1 = min(t1, max(p, q));
        }
    }
    if (t0 > t1) {
        return;
    }
    let len = max(length(seg), 1e-6);
    var t = t0;
    var d = 1.0;
    for (var k = 0u; k < 8u; k = k + 1u) {
        d = sim_distance(c, ga + seg * t);
        if (d <= 0.0 || t >= t1) {
            break;
        }
        t = min(t + max(d, 0.5) / len, t1);
    }
    if (d > 0.0 || t >= (*best).s) {
        return;
    }
    let at = ga + seg * t;
    let e = 0.5;
    let g = vec3<f32>(
        sim_distance(c, at + vec3<f32>(e, 0.0, 0.0)) - sim_distance(c, at - vec3<f32>(e, 0.0, 0.0)),
        sim_distance(c, at + vec3<f32>(0.0, e, 0.0)) - sim_distance(c, at - vec3<f32>(0.0, e, 0.0)),
        sim_distance(c, at + vec3<f32>(0.0, 0.0, e)) - sim_distance(c, at - vec3<f32>(0.0, 0.0, e)),
    );
    let n = colliders[c].from0.xyz * g.x + colliders[c].from1.xyz * g.y + colliders[c].from2.xyz * g.z;
    let n_len = length(n);
    if (n_len <= 1e-9 || n_len >= 1e6) {
        return;
    }
    (*best).s = t;
    (*best).n = n / n_len;
    (*best).which = c;
    (*best).at = sim_back(c, span.y, at);
    (*best).moving = sim_moving(c, at, span);
    (*best).out = select(0.0, -d * length(colliders[c].to0.xyz), t <= t0 && t0 == 0.0);
}

fn sim_walls(c: u32, a: vec3<f32>, b: vec3<f32>, pose_a: f32, span: vec3<f32>, best: ptr<function, SimHit>) {
    let a1 = vec4<f32>(a, 1.0);
    let b1 = vec4<f32>(b, 1.0);
    let moved = any(colliders[c].was_from0 != colliders[c].from0)
        || any(colliders[c].was_from1 != colliders[c].from1)
        || any(colliders[c].was_from2 != colliders[c].from2);
    var pa = a;
    var pb = b;
    if (moved) {
        pa = sim_back(c, 1.0, sim_own(c, pose_a, a1));
        pb = sim_back(c, 1.0, sim_own(c, span.y, b1));
    }
    let lo = min(pa.xy, pb.xy);
    let hi = max(pa.xy, pb.xy);
    if (hi.x < colliders[c].lo.x || lo.x > colliders[c].hi.x || hi.y < colliders[c].lo.y || lo.y > colliders[c].hi.y) {
        return;
    }
    let r = pb.xy - pa.xy;
    let g = colliders[c].grid;
    let last = vec2<i32>(i32(g.z) - 1, i32(g.w) - 1);
    let from_cell = clamp(vec2<i32>(floor((lo - colliders[c].lo) / colliders[c].cell)), vec2<i32>(0, 0), last);
    let to_cell = clamp(vec2<i32>(floor((hi - colliders[c].lo) / colliders[c].cell)), vec2<i32>(0, 0), last);
    for (var cy = from_cell.y; cy <= to_cell.y; cy = cy + 1) {
        for (var cx = from_cell.x; cx <= to_cell.x; cx = cx + 1) {
            let cell = u32(cy) * g.z + u32(cx);
            let end = sim_word(g.x + cell + 1u);
            for (var it = sim_word(g.x + cell); it < end; it = it + 1u) {
                let v = sim_edge(colliders[c].first + sim_word(g.y + it));
                let w = v.zw - v.xy;
                let den = r.x * w.y - r.y * w.x;
                if (abs(den) < 1e-12) {
                    continue;
                }
                let qp = v.xy - pa.xy;
                let s = (qp.x * w.y - qp.y * w.x) / den;
                let u = (qp.x * r.y - qp.y * r.x) / den;
                if (s >= 0.0 && s <= 1.0 && u >= 0.0 && u <= 1.0 && s < (*best).s) {
                    var n = normalize(vec2<f32>(-w.y, w.x));
                    if (dot(pa.xy - v.xy, n) < 0.0) {
                        n = -n;
                    }
                    (*best).s = s;
                    (*best).n = vec3<f32>(n, 0.0);
                    (*best).which = c;
                    (*best).at = a + (b - a) * s;
                    (*best).moving = vec3<f32>(0.0, 0.0, 0.0);
                    (*best).out = 0.0;
                    if (moved) {
                        let own = mix(sim_own(c, pose_a, a1), sim_own(c, span.y, b1), s);
                        (*best).at = sim_back(c, span.y, own);
                        (*best).moving = sim_moving(c, own, span);
                    }
                }
            }
        }
    }
}
