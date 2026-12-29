struct PhysFloorArgs {
    origin: vec4<f32>,
    u: vec4<f32>,
    v: vec4<f32>,
    n: vec4<f32>,
    count: u32,
    level: u32,
    own: i32,
    shadows: u32,
}

struct PhysCard {
    o: vec3<f32>,
    w: f32,
    u: vec3<f32>,
    h: f32,
    v: vec3<f32>,
    flags: u32,
    n: vec3<f32>,
    moving: u32,
    d_o: vec3<f32>,
    mask_at: u32,
    d_u: vec3<f32>,
    mask_w: u32,
    d_v: vec3<f32>,
    mask_h: u32,
}

struct PhysFloorCell {
    s: vec4<f32>,
    m: vec4<f32>,
}

@group(0) @binding(20) var<storage, read_write> phys_floor_fixed: array<atomic<u32>>;
@group(0) @binding(34) var<storage, read> phys_floor_fixed_in: array<u32>;
@group(0) @binding(21) var<storage, read_write> phys_floor_levels: array<vec4<f32>>;
@group(0) @binding(22) var<uniform> phys_floor: PhysFloorArgs;
@group(0) @binding(23) var<storage, read> phys_cards: array<PhysCard>;
@group(0) @binding(24) var<storage, read> phys_card_masks: array<u32>;

const PHYS_FLOOR_SIDE: u32 = 1024u;
const PHYS_FLOOR_WORDS: u32 = 14u;
const PHYS_FLOOR_SAMPLES: f32 = 16.0;
const PHYS_FLOOR_MOMENTS: f32 = 17592186044416.0;
const PHYS_FLOOR_COARSE_AT: u32 = 699008u;
const PHYS_FLOOR_COARSE: u32 = 600000u;
const PHYS_FLOOR_OFF: f32 = 0.02;
const PHYS_FLOOR_DIM: f32 = 0.0003;

var<private> phys_floor_wide: f32 = 0.0;
var<private> phys_floor_bend: f32;

fn phys_floor_add(i: u32, v: f32, scale: f32) {
    if (v == 0.0 || !(abs(v) < 1e30)) {
        return;
    }
    let x = phys_to_fixed(v, scale);
    let old = atomicAdd(&phys_floor_fixed[i], x.x);
    let up = x.y + select(0u, 1u, old > ~x.x);
    if (up != 0u) {
        atomicAdd(&phys_floor_fixed[i + 1u], up);
    }
}

fn phys_floor_word(i: u32, scale: f32) -> f32 {
    return phys_from_fixed(vec2<u32>(phys_floor_fixed_in[i], phys_floor_fixed_in[i + 1u]), scale);
}

fn phys_floor_path(p0: vec3<f32>, p1: vec3<f32>, c: vec3<f32>) {
    let a = phys_floor;
    let o = a.origin.xyz;
    let cell = a.origin.w;
    let d = p1 - p0;
    let hm = max((phys_dot(p0 - o, a.n.xyz) + phys_dot(p1 - o, a.n.xyz)) * 0.5, 0.0);
    let steps = ceil(sqrt(phys_dot(d, d)) / (max(max(hm, a.u.w), cell) * 0.5));
    let n = u32(clamp(select(1.0, steps, steps == steps), 1.0, PHYS_FLOOR_SAMPLES));
    let inv = 1.0 / f32(n);
    for (var i = 0u; i < n; i = i + 1u) {
        let q = d * ((f32(i) + 0.5) * inv) + p0 - o;
        let h = phys_dot(q, a.n.xyz);
        if (h <= 0.0001) {
            continue;
        }
        let u = phys_dot(q, a.u.xyz) / cell;
        let v = phys_dot(q, a.v.xyz) / cell;
        let fu = floor(u);
        let fv = floor(v);
        if (max(fu, fv) > 1023.0 || min(fu, fv) < 0.0) {
            continue;
        }
        let r = min(max((length(vec2<f32>(u, v) - 512.0) / 512.0 - 0.7) / 0.3, 0.0), 1.0);
        let fade = 1.0 - r * r * (3.0 - (r + r));
        if (fade <= 0.0) {
            continue;
        }
        let cc = c * (inv * fade);
        let l = phys_luma(cc);
        let du = cell * (u - fu - 0.5);
        let dv = cell * (v - fv - 0.5);
        let k = (u32(fv) * PHYS_FLOOR_SIDE + u32(fu)) * PHYS_FLOOR_WORDS;
        phys_floor_add(k, cc.x, PHYS_TWO_POW_32);
        phys_floor_add(k + 2u, cc.y, PHYS_TWO_POW_32);
        phys_floor_add(k + 4u, cc.z, PHYS_TWO_POW_32);
        phys_floor_add(k + 6u, h * l, PHYS_TWO_POW_32);
        phys_floor_add(k + 8u, du * l, PHYS_FLOOR_MOMENTS);
        phys_floor_add(k + 10u, dv * l, PHYS_FLOOR_MOMENTS);
        phys_floor_add(k + 12u, (du * du + dv * dv) * l, PHYS_FLOOR_MOMENTS);
    }
}

fn phys_floor_job(job: PhysJob) {
    let c = vec3<f32>(job.r, job.g, job.b);
    let sum = c.x + c.y + c.z;
    if (!(sum > 1e-12) || !phys_finite(sum) || !phys_finite(job.diameter) || !phys_finite(job.weight)) {
        return;
    }
    let k = job.diameter * job.diameter * 0.785398185 * job.weight * phys_floor.n.w;
    phys_floor_path(vec3<f32>(job.p0x, job.p0y, job.p0z), vec3<f32>(job.p1x, job.p1y, job.p1z), c * k);
}

@compute @workgroup_size(64)
fn phys_floor_state(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k >= phys_pick.count) {
        return;
    }
    phys_floor_job(phys_state_job(phys_pick.first + k));
}

@compute @workgroup_size(64)
fn phys_floor_jobs(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k >= phys_floor.count) {
        return;
    }
    phys_floor_job(phys_jobs[k]);
}

fn phys_floor_base(level: u32) -> u32 {
    var off = 0u;
    for (var k = 1u; k < level; k = k + 1u) {
        let n = PHYS_FLOOR_SIDE >> k;
        off = off + n * n;
    }
    return off;
}

fn phys_floor_at(level: u32, i: u32, j: u32) -> PhysFloorCell {
    if (level == 0u) {
        let k = (j * PHYS_FLOOR_SIDE + i) * PHYS_FLOOR_WORDS;
        return PhysFloorCell(
            vec4<f32>(phys_floor_word(k, PHYS_TWO_POW_32), phys_floor_word(k + 2u, PHYS_TWO_POW_32), phys_floor_word(k + 4u, PHYS_TWO_POW_32), phys_floor_word(k + 6u, PHYS_TWO_POW_32)),
            vec4<f32>(phys_floor_word(k + 8u, PHYS_FLOOR_MOMENTS), phys_floor_word(k + 10u, PHYS_FLOOR_MOMENTS), phys_floor_word(k + 12u, PHYS_FLOOR_MOMENTS), 0.0),
        );
    }
    let at = (phys_floor_base(level) + j * (PHYS_FLOOR_SIDE >> level) + i) * 2u;
    return PhysFloorCell(phys_floor_levels[at], phys_floor_levels[at + 1u]);
}

@compute @workgroup_size(8, 8)
fn phys_floor_sum(@builtin(global_invocation_id) gid: vec3<u32>) {
    let level = phys_floor.level;
    let n = PHYS_FLOOR_SIDE >> level;
    if (gid.x >= n || gid.y >= n) {
        return;
    }
    let s = phys_floor.origin.w * 0.25 * f32(1u << level);
    var sum = vec4<f32>(0.0);
    var mom = vec3<f32>(0.0);
    for (var b = 0u; b < 2u; b = b + 1u) {
        for (var a = 0u; a < 2u; a = a + 1u) {
            let c = phys_floor_at(level - 1u, gid.x * 2u + a, gid.y * 2u + b);
            let sx = select(-s, s, a == 1u);
            let sy = select(-s, s, b == 1u);
            let l = phys_luma(c.s.xyz);
            sum = sum + c.s;
            mom = mom + vec3<f32>(
                c.m.x + sx * l,
                c.m.y + sy * l,
                c.m.z + 2.0 * (sx * c.m.x + sy * c.m.y) + (sx * sx + sy * sy) * l,
            );
        }
    }
    let at = (phys_floor_base(level) + gid.y * n + gid.x) * 2u;
    phys_floor_levels[at] = sum;
    phys_floor_levels[at + 1u] = vec4<f32>(mom, 0.0);
}

fn phys_card_mask(c: PhysCard, s: f32, t: f32) -> f32 {
    if (c.mask_w < 1u || c.mask_h < 1u) {
        return 1.0;
    }
    let x = s * f32(c.mask_w) - 0.5;
    let y = t * f32(c.mask_h) - 0.5;
    let ix = i32(floor(x));
    let iy = i32(floor(y));
    let fx = x - f32(ix);
    let fy = y - f32(iy);
    let mx = i32(c.mask_w) - 1;
    let my = i32(c.mask_h) - 1;
    let x0 = u32(min(max(ix, 0), mx));
    let x1 = u32(min(max(ix, -1) + 1, mx));
    let y0 = u32(min(max(iy, 0), my)) * c.mask_w;
    let y1 = u32(min(max(iy, -1) + 1, my)) * c.mask_w;
    let byte = phys_card_byte(c.mask_at + y0 + x0);
    let b01 = phys_card_byte(c.mask_at + y0 + x1);
    let b10 = phys_card_byte(c.mask_at + y1 + x0);
    let b11 = phys_card_byte(c.mask_at + y1 + x1);
    return ((1.0 - fy) * ((1.0 - fx) * byte + fx * b01) + fy * ((1.0 - fx) * b10 + fx * b11)) * 0.00392156886;
}

fn phys_card_byte(k: u32) -> f32 {
    return f32((phys_card_masks[k >> 2u] >> ((k & 3u) * 8u)) & 255u);
}

fn phys_floor_shadow(p: vec3<f32>, x: vec3<f32>) -> f32 {
    var t = 1.0;
    for (var i = 0u; i < phys_floor.shadows; i = i + 1u) {
        let c = phys_cards[i];
        let d0 = phys_dot(p - c.o, c.n);
        let d1 = phys_dot(x - c.o, c.n);
        if (d0 * d1 >= 0.0) {
            continue;
        }
        let k = d0 / (d0 - d1);
        let hit = (x - p) * k + p - c.o;
        let s = phys_dot(hit, c.u) / c.w;
        let r = phys_dot(hit, c.v) / c.h;
        if (s < 0.0 || s > 1.0 || r < 0.0 || r > 1.0) {
            continue;
        }
        t = t * (1.0 - phys_card_mask(c, s, r));
        if (t <= 0.0) {
            return 0.0;
        }
    }
    return t;
}

fn phys_floor_cell_glow(c: PhysFloorCell, cu: f32, cv: f32, fu: f32, fv: f32, foot: f32, p: vec3<f32>) -> vec3<f32> {
    let l = phys_luma(c.s.xyz);
    if (l <= 0.0) {
        return vec3<f32>(0.0);
    }
    let a = phys_floor;
    let il = 1.0 / l;
    let mu = il * c.m.x;
    let mv = il * c.m.y;
    let hb = c.s.w * il;
    let spread = max(il * c.m.z - mu * mu - mv * mv, 0.0);
    let r = max(sqrt(foot + hb * hb + spread * 0.5), a.u.w);
    let du = fu - cu - mu;
    let dv = fv - cv - mv;
    let q = r * r + du * du + dv * dv;
    var e = c.s.xyz * (r * inverseSqrt(q * q * q));
    if (q >= 4.0 * phys_floor_wide * phys_floor_wide) {
        phys_floor_bend = phys_floor_bend + phys_luma(e) * 1.5 * phys_floor_wide * phys_floor_wide / q;
    } else {
        phys_floor_bend = phys_floor_bend + l / (r * r);
    }
    if (a.shadows > 0u && a.own < 0) {
        let lp = a.origin.xyz + (cu + mu) * a.u.xyz + (cv + mv) * a.v.xyz + max(hb, a.u.w * 0.25) * a.n.xyz;
        let rl = max(sqrt(spread) * 0.85, a.u.w * 0.5);
        let taps = select(1u, 5u, rl > 1e-5);
        var t = 0.0;
        for (var k = 0u; k < taps; k = k + 1u) {
            let side = select(a.v.xyz, a.u.xyz, k < 3u);
            var at = lp;
            if (k > 0u) {
                at = select(lp - rl * side, lp + rl * side, (k & 1u) == 1u);
            }
            let s = phys_floor_shadow(p, at);
            t = select(t + s, s, k == 0u);
        }
        if (taps > 1u) {
            t = t * 0.2;
        }
        e = e * t;
    }
    return e;
}

fn phys_floor_rough_level(dx: f32, dy: f32, inv: f32) -> f32 {
    let t = min(max(inv * max(abs(dx), abs(dy)) - 2.0, 0.0), 1.0);
    return t * t * (3.0 - (t + t));
}

fn phys_floor_glow(fu: f32, fv: f32, foot: f32, p: vec3<f32>) -> vec3<f32> {
    var e = vec3<f32>(0.0);
    phys_floor_bend = 0.0;
    let cell0 = phys_floor.origin.w;
    for (var level = 0u; level < 8u; level = level + 1u) {
        let top = level == 7u;
        let n = PHYS_FLOOR_SIDE >> level;
        let c = cell0 * f32(1u << level);
        let inv = 1.0 / c;
        let kids = select(2u, 1u, top);
        let np = i32(n / kids);
        let cp = c * f32(kids);
        let ip = inv / f32(kids);
        var i0 = 0;
        var i1 = np - 1;
        var j0 = 0;
        var j1 = np - 1;
        if (!top) {
            i0 = max(i32(floor(fu * ip - 3.5)), 0);
            i1 = min(np - 1, i32(floor(fu * ip + 3.5)));
            j0 = max(i32(floor(fv * ip - 3.5)), 0);
            j1 = min(np - 1, i32(floor(fv * ip + 3.5)));
        }
        for (var pj = j0; pj <= j1; pj = pj + 1) {
            for (var pi = i0; pi <= i1; pi = pi + 1) {
                var wp = 0.0;
                if (!top) {
                    wp = phys_floor_rough_level(fu - cp * (f32(pi) + 0.5), fv - cp * (f32(pj) + 0.5), ip);
                    if (wp >= 1.0) {
                        continue;
                    }
                    let parent = phys_floor_at(level + 1u, u32(pi), u32(pj));
                    if (parent.s.x + parent.s.y + parent.s.z <= 0.0) {
                        continue;
                    }
                }
                for (var b = 0u; b < kids; b = b + 1u) {
                    for (var a = 0u; a < kids; a = a + 1u) {
                        let ci = u32(pi) * kids + a;
                        let cj = u32(pj) * kids + b;
                        let cu = c * (f32(ci) + 0.5);
                        let cv = c * (f32(cj) + 0.5);
                        var w = 1.0 - wp;
                        if (level > 0u) {
                            w = phys_floor_rough_level(fu - cu, fv - cv, inv) - wp;
                        }
                        if (w <= 0.0) {
                            continue;
                        }
                        let cell = phys_floor_at(level, ci, cj);
                        if (cell.s.x + cell.s.y + cell.s.z <= 0.0) {
                            continue;
                        }
                        e = e + w * phys_floor_cell_glow(cell, cu, cv, fu, fv, foot, p);
                    }
                }
            }
        }
    }
    return e;
}

fn phys_floor_hit(eye: vec3<f32>, dir: vec3<f32>) -> f32 {
    let a = phys_floor;
    let nd = phys_dot(a.n.xyz, dir);
    if (abs(nd) < 1e-6) {
        return -1.0;
    }
    return phys_dot(a.origin.xyz - eye, a.n.xyz) / nd;
}

struct PhysFloorRay {
    p: vec3<f32>,
    dir: vec3<f32>,
    t: f32,
    across: f32,
    down: f32,
}

fn phys_floor_ray(x: f32, y: f32, on: f32) -> PhysFloorRay {
    let eye = phys_eye_at(0.5);
    let f = phys_view.lens.x;
    let dir = eye.fwd + eye.right * ((x - phys_view.lens.y) / f) - eye.up * ((y - phys_view.lens.z) / f);
    let t = select(on, phys_floor_hit(eye.pos, dir), on <= 0.0);
    let tx = phys_floor_hit(eye.pos, dir + eye.right / f);
    let ty = phys_floor_hit(eye.pos, dir - eye.up / f);
    var ray = PhysFloorRay(eye.pos + dir * t, dir, t, 0.0, 0.0);
    if (tx > 0.0 && ty > 0.0) {
        ray.across = length((dir + eye.right / f) * tx - dir * t);
        ray.down = length((dir - eye.up / f) * ty - dir * t);
    }
    return ray;
}

fn phys_floor_seen(ray: PhysFloorRay) -> vec3<f32> {
    var foot = ray.across * 0.25 * ray.down;
    if (foot > 1e20) {
        foot = 0.0;
    }
    let q = ray.p - phys_floor.origin.xyz;
    return phys_floor_glow(phys_dot(q, phys_floor.u.xyz), phys_dot(q, phys_floor.v.xyz), foot, ray.p);
}

fn phys_floor_apart() -> u32 {
    let side = phys_view.size.xy / 4u + vec2<u32>(2u);
    return select(8u, 4u, side.x * side.y <= PHYS_FLOOR_COARSE);
}

@compute @workgroup_size(8, 8)
fn phys_floor_spread(@builtin(global_invocation_id) gid: vec3<u32>) {
    let apart = phys_floor_apart();
    let side = phys_view.size.xy / apart + vec2<u32>(2u);
    let i = gid.y * side.x + gid.x;
    if (gid.x >= side.x || gid.y >= side.y || i >= PHYS_FLOOR_COARSE) {
        return;
    }
    var seen = vec4<f32>(0.0);
    let ray = phys_floor_ray(f32(gid.x * apart), f32(gid.y * apart), 0.0);
    let wide = max(ray.across, ray.down) * f32(apart);
    if (ray.t > 0.0 && wide > 0.0) {
        var on = true;
        if (phys_floor.own >= 0) {
            let c = phys_cards[phys_floor.own];
            let at = ray.p - c.o;
            let near = vec2<f32>(phys_dot(at, c.u) / c.w, phys_dot(at, c.v) / c.h);
            let room = 1.5 * wide / vec2<f32>(c.w, c.h);
            on = all(near >= -room) && all(near <= vec2<f32>(1.0) + room);
        }
        if (on) {
            phys_floor_wide = wide;
            let e = phys_floor_seen(ray);
            let smooth_here = phys_floor_bend
                <= max(PHYS_FLOOR_OFF * phys_luma(e), PHYS_FLOOR_DIM / phys_floor.v.w);
            seen = vec4<f32>(e, select(0.0, 1.0, smooth_here));
        }
    }
    phys_floor_levels[PHYS_FLOOR_COARSE_AT + i] = seen;
}

fn phys_floor_between(gid: vec2<u32>) -> vec4<f32> {
    let apart = phys_floor_apart();
    let side = phys_view.size.x / apart + 2u;
    let u = (vec2<f32>(gid) + vec2<f32>(0.5)) / f32(apart);
    let c = vec2<u32>(floor(u));
    let f = u - floor(u);
    let i = PHYS_FLOOR_COARSE_AT + c.y * side + c.x;
    let a = phys_floor_levels[i];
    let b = phys_floor_levels[i + 1u];
    let d = phys_floor_levels[i + side];
    let e = phys_floor_levels[i + side + 1u];
    return vec4<f32>(mix(mix(a.xyz, b.xyz, f.x), mix(d.xyz, e.xyz, f.x), f.y), min(min(a.w, b.w), min(d.w, e.w)));
}

@compute @workgroup_size(8, 8)
fn phys_floor_paint(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = phys_view.size.x;
    let h = phys_view.size.y;
    if (gid.x >= w || gid.y >= h) {
        return;
    }
    let a = phys_floor;
    let eye = phys_eye_at(0.5);
    let f = phys_view.lens.x;
    let xn = (f32(gid.x) + 0.5 - phys_view.lens.y) / f;
    let yn = (f32(gid.y) + 0.5 - phys_view.lens.z) / f;
    let dir = eye.fwd + eye.right * xn - eye.up * yn;
    var t = phys_floor_hit(eye.pos, dir);
    var mask = 1.0;
    if (a.own >= 0) {
        var best = 1e30;
        var who = -1;
        for (var i = 0u; i < a.count; i = i + 1u) {
            let c = phys_cards[i];
            let nd = phys_dot(dir, c.n);
            if (abs(nd) < 1e-7) {
                continue;
            }
            let tc = phys_dot(c.o - eye.pos, c.n) / nd;
            if (tc <= 0.0 || tc >= best) {
                continue;
            }
            let hit = dir * tc + eye.pos - c.o;
            let s = phys_dot(hit, c.u) / c.w;
            let r = phys_dot(hit, c.v) / c.h;
            if (s < 0.0 || s > 1.0 || r < 0.0 || r > 1.0) {
                continue;
            }
            let m = phys_card_mask(c, s, r);
            if (m <= 0.004) {
                continue;
            }
            best = tc;
            who = i32(i);
            mask = m;
        }
        if (who != a.own) {
            return;
        }
        t = best;
    }
    if (!(t > 0.0)) {
        return;
    }
    let vis = phys_hide(0u, i32(gid.x), i32(gid.y), t, 1.0);
    if (vis <= 0.0) {
        return;
    }
    let ray = phys_floor_ray(f32(gid.x) + 0.5, f32(gid.y) + 0.5, t);
    var seen = vec4<f32>(0.0);
    if (a.shadows == 0u) {
        seen = phys_floor_between(gid.xy);
    }
    var e = seen.xyz;
    if (seen.w < 0.5) {
        e = phys_floor_seen(ray);
    }
    if (e.x + e.y + e.z <= 0.0) {
        return;
    }
    if (a.own < 0 && phys_surface.kind != 0u && phys_surface.floor > 0.0) {
        let m = phys_surface_at(ray.p, sqrt(ray.across * ray.down));
        e = e * (1.0 + phys_surface.floor * (m / max(phys_surface.mean, 0.02) - 1.0));
    }
    phys_deposit((gid.y * w + gid.x) * PHYS_LIGHT_WORDS, e * (a.v.w * mask * vis), t);
}
