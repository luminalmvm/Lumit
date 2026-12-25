struct PhysPass {
    dt: f32,
    t0: f32,
    h0: f32,
    turns: u32,
    coarse_len: f32,
    coarse_step: f32,
    cap: u32,
    blocks: u32,
    first: u32,
    count: u32,
    base: u32,
    births: u32,
    offset: f32,
    span: f32,
    seed: u32,
    pose_dt: f32,
    from_pos: vec4<f32>,
    from_dir: vec4<f32>,
    from_axis: vec4<f32>,
    from_end: vec4<f32>,
    to_pos: vec4<f32>,
    to_dir: vec4<f32>,
    to_axis: vec4<f32>,
    to_end: vec4<f32>,
};

const PHYS_ID_MIX: u32 = 625341585u;
const PHYS_ROW: u32 = 65535u;
const PHYS_SKIP: u32 = 0x20000u;
const PHYS_EMBER: u32 = 0x4000u;
const PHYS_DEG: f32 = 0.0174532924;
const PHYS_PI: f32 = 3.14159274;
const PHYS_LOG2_E_EMIT: f32 = 1.44269502;

@group(0) @binding(0) var<uniform> ps: PhysPass;
@group(0) @binding(1) var<uniform> phys_s: array<vec4<u32>, PHYS_SETTINGS_VEC4S>;
@group(0) @binding(2) var<uniform> phys_d: array<vec4<u32>, PHYS_DERIVED_VEC4S>;
@group(0) @binding(3) var<storage, read_write> state: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read> phys_map: array<u32>;

const PHYS_MAP_BURSTS: u32 = 32u;
const PHYS_MAP_CDF: u32 = 56u;
const PHYS_MAP_COLOUR: u32 = 1u;
const PHYS_MAP_EMPTY: u32 = 2u;
const PHYS_BLACK: u32 = 0x10000000u;

fn phys_su(i: u32) -> u32 {
    return phys_s[i >> 2u][i & 3u];
}

fn phys_sf(i: u32) -> f32 {
    return bitcast<f32>(phys_su(i));
}

fn phys_si(i: u32) -> i32 {
    return bitcast<i32>(phys_su(i));
}

fn phys_du(i: u32) -> u32 {
    return phys_d[i >> 2u][i & 3u];
}

fn phys_df(i: u32) -> f32 {
    return bitcast<f32>(phys_du(i));
}

fn phys_dv(i: u32) -> vec3<f32> {
    return vec3<f32>(phys_df(i), phys_df(i + 1u), phys_df(i + 2u));
}

fn phys_lerp_hash(x: f32, salt: u32) -> f32 {
    let fl = floor(x);
    let f = x - fl;
    let i = bitcast<u32>(i32(fl)) * 668265261u;
    let a = phys_unit_float(phys_mix32(i ^ salt));
    let b = phys_unit_float(phys_mix32((i + 668265261u) ^ salt));
    return f * (b - a) + a;
}

fn phys_rotate_emit(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        p.z * 0.593457 + (p.x * 0.492625 + p.y * -0.636498),
        p.z * -0.004012 + (p.x * 0.792613 + p.y * 0.609712),
        p.z * 0.804856 + (p.y * 0.472358 + p.x * -0.359284),
    );
}

fn phys_fan_out(d: vec3<f32>, up: vec3<f32>, st: ptr<function, u32>) -> vec3<f32> {
    let spread = phys_sf(PS_CONE);
    let ring = phys_sf(PS_CONE_FLAT) <= 0.0;
    if (spread >= 179.9 && !ring) {
        return phys_random_direction(st);
    }
    var b = up - d * phys_dot(d, up);
    if (phys_dot(b, b) < 1e-8) {
        if (abs(d.y) < 0.9) {
            b = cross(d, vec3<f32>(0.0, 1.0, 0.0));
        } else {
            b = cross(d, vec3<f32>(1.0, 0.0, 0.0));
        }
    }
    b = phys_normalize(b);
    let a0 = phys_draw01(st);
    let a1 = phys_draw01(st);
    var a = (spread * ((a0 + a1) - 1.0)) * PHYS_DEG;
    if (spread >= 179.9) {
        a = (a0 - 0.5) * PHYS_TAU;
    }
    let b0 = phys_draw01(st);
    let b1 = phys_draw01(st);
    let be = (phys_sf(PS_CONE_FLAT) * ((b0 + b1) - 1.0)) * PHYS_DEG;
    let cb = cos(be);
    let sb = sin(be);
    let ca = cos(a) * cb;
    let sa = sin(a) * cb;
    return phys_normalize(b * sb + (d * ca + cross(b, d) * sa));
}

fn phys_carry(at: u32, v: vec3<f32>, w: f32) -> vec3<f32> {
    let p = vec4<f32>(v, w);
    let x = vec4<f32>(phys_sf(at), phys_sf(at + 1u), phys_sf(at + 2u), phys_sf(at + 3u));
    let y = vec4<f32>(phys_sf(at + 4u), phys_sf(at + 5u), phys_sf(at + 6u), phys_sf(at + 7u));
    let z = vec4<f32>(phys_sf(at + 8u), phys_sf(at + 9u), phys_sf(at + 10u), phys_sf(at + 11u));
    return vec3<f32>(dot(x, p), dot(y, p), dot(z, p));
}

fn phys_map_f(i: u32) -> f32 {
    return bitcast<f32>(phys_map[i]);
}

fn phys_map_v(i: u32) -> vec3<f32> {
    return vec3<f32>(phys_map_f(i), phys_map_f(i + 1u), phys_map_f(i + 2u));
}

fn phys_floor_on_layer(up: vec3<f32>) -> f32 {
    let height = phys_sf(PS_FLOOR_HEIGHT);
    if (phys_su(PS_CARRIED) == 0u) {
        return height;
    }
    let k = max(length(phys_carry(PS_CARRY_FROM, up, 0.0)), 1e-6);
    return (height - phys_dot(phys_carry(PS_CARRY_FROM, vec3<f32>(0.0), 1.0), up)) / k;
}

fn phys_quantise(c: u32, top: f32, st: ptr<function, u32>) -> u32 {
    return u32(min(floor((top / 255.0) * f32(c & 255u) + phys_draw01(st)), top));
}

fn phys_lognormal(sigma: f32, st: ptr<function, u32>) -> f32 {
    return exp2((sigma * phys_normal_draw(st)) * PHYS_LOG2_E_EMIT);
}

fn phys_opening(t_abs: f32, t_on: f32, over: f32) -> f32 {
    if (over <= 0.0) {
        return 1.0;
    }
    return min(max((t_abs - t_on) / over, 0.0), 1.0);
}

@compute @workgroup_size(64)
fn phys_emit(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let tid = (wid.y * PHYS_ROW + wid.x) * 64u + lid;
    if (tid >= ps.count) {
        return;
    }
    let slot = state[0].x + ps.first + tid;
    if (slot >= ps.cap) {
        return;
    }
    let id = ps.base + tid;
    let seed = phys_du(PD_SEED_HASH);
    var st = phys_mix32(seed ^ (id * PHYS_ID_MIX));
    let u_t = phys_draw01(&st);
    let tb = ps.span * ((u_t + f32(tid)) / f32(ps.count)) + ps.offset;
    let t_abs = ps.t0 + tb;
    var f = 0.0;
    var v_em = vec3<f32>(0.0);
    var p0 = ps.from_pos.xyz;
    let moved = ps.to_pos.xyz - p0;
    if (ps.pose_dt > 0.0) {
        f = tb / ps.pose_dt;
        v_em = (1.0 / ps.pose_dt) * moved;
    }
    let c = moved * f + p0;
    var dir = phys_normalize((ps.to_dir.xyz - ps.from_dir.xyz) * f + ps.from_dir.xyz);
    let axis = phys_normalize((ps.to_axis.xyz - ps.from_axis.xyz) * f + ps.from_axis.xyz);
    let t_on = phys_df(PD_EMIT_ON);
    let up = phys_dv(PD_UP);
    let emitter = phys_su(PS_SHAPE);
    var burst = 0u;
    var split_speed = 0.0;
    var burst_bias = vec3<f32>(0.0);
    for (var k = 0u; k < 2u; k++) {
        let at = PHYS_MAP_BURSTS + 12u * k;
        if (phys_map[at + 1u] != 0u && phys_map[at] == ps.base) {
            burst = phys_map[at + 1u];
            split_speed = phys_map_f(at + 2u);
            burst_bias = phys_map_v(at + 4u);
            p0 = phys_map_v(at + 8u);
        }
    }
    var pos = p0;
    var centre = c;
    var cflags = 0u;
    var dead = false;

    let nodes = phys_map[3];
    if (burst != 0u) {
        if (burst == 1u) {
            dir = phys_random_direction(&st);
        } else {
            dir = phys_normalize(burst_bias * 0.9 + phys_random_direction(&st));
        }
    } else if ((emitter == 7u || emitter == 4u) && nodes >= 2u) {
        let trace = PHYS_MAP_CDF + 2u * phys_map[0] * phys_map[1];
        let total = phys_map_f(trace + 4u * (nodes - 1u) + 3u);
        let at = total * phys_draw01(&st);
        var lo = 0u;
        var hi = select(nodes - 1u, 1u, nodes < 3u);
        while (hi - lo > 1u) {
            let mid = (lo + hi) >> 1u;
            if (phys_map_f(trace + 4u * mid + 3u) < at) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let a = phys_map_v(trace + 4u * lo);
        let b = phys_map_v(trace + 4u * hi);
        let la = phys_map_f(trace + 4u * lo + 3u);
        let k = min(max((at - la) / max(phys_map_f(trace + 4u * hi + 3u) - la, 1e-6), 0.0), 1.0);
        pos = (b - a) * k + a;
        let ab = b - a;
        if (sqrt(phys_dot(ab, ab)) > 1e-6) {
            dir = phys_normalize(ab);
        }
        dir = phys_fan_out(dir, phys_perpendicular(dir), &st);
    } else if (emitter == 1u) {
        let e1 = phys_perpendicular(axis);
        let e2 = cross(axis, e1);
        let hot = i32(trunc(phys_sf(PS_CIRCLE_BRIGHT_POINTS)));
        let spin = phys_sf(PS_CIRCLE_SPIN);
        let o = phys_opening(t_abs, t_on, phys_sf(PS_CIRCLE_OPENING));
        var r = phys_sf(PS_CIRCLE_RADIUS);
        var head = false;
        if (o < 1.0) {
            let k = 1.0 - o;
            r = r * ((1.0 - k * k) * 0.94 + 0.06);
            if (phys_draw01(&st) >= o * o) {
                head = true;
            }
        }
        let sg = select(1.0, -1.0, spin < 0.0);
        var th = 0.0;
        if (head) {
            let u = phys_draw01(&st);
            th = (t_abs * spin + ((o + o) - o * o) * (phys_sf(PS_CIRCLE_OPENING_TURNS) * sg)) * PHYS_TAU
                + u * (((o * (o * 0.88) + 0.12) * ((sg + sg) * -PHYS_PI)) * u);
        } else if (hot >= 1) {
            let fh = f32(hot);
            let k = min(hot - 1, i32(trunc(phys_draw01(&st) * fh)));
            let g = phys_normal_draw(&st);
            th = (t_abs * spin + (phys_sf(PS_CIRCLE_BRIGHT_WIDTH) * g + f32(k)) / fh) * PHYS_TAU;
        } else {
            th = phys_draw01(&st) * PHYS_TAU;
        }
        let rh = e1 * cos(th) + e2 * sin(th);
        pos = r * rh + c;
        let d0 = phys_normalize(
            axis * phys_sf(PS_CIRCLE_LIFT) + (rh * phys_sf(PS_CIRCLE_PUSH) + sg * cross(axis, rh)),
        );
        dir = phys_fan_out(d0, axis, &st);
    } else if (emitter == 3u) {
        let g = phys_opening(t_abs, t_on, phys_sf(PS_BALL_GROW));
        let kg = 1.0 - g;
        let r = phys_sf(PS_CIRCLE_RADIUS) * ((1.0 - kg * (kg * kg)) * 0.97 + 0.03);
        let hc = phys_dot(c, up);
        var lo = hc - r;
        if (phys_su(PS_BALL_DOME) != 0u) {
            lo = max(phys_floor_on_layer(up), lo);
        }
        var hi = hc + r;
        var opening = false;
        let o = phys_opening(t_abs, t_on, phys_sf(PS_BALL_DOME_RISE));
        if (phys_sf(PS_BALL_DOME_RISE) > 0.0 && o < 1.0) {
            let ko = 1.0 - o;
            hi = (hi - lo) * (1.0 - ko * ko) + lo;
            opening = true;
        }
        var n = phys_random_direction(&st);
        var front = false;
        if (opening) {
            front = phys_draw01(&st) < 0.3;
        }
        if (!front) {
            var ok = false;
            for (var k = 0; k < 12; k++) {
                let h = r * phys_dot(n, up) + hc;
                if (h >= lo && h <= hi) {
                    ok = true;
                    break;
                }
                n = phys_random_direction(&st);
            }
            front = !ok;
        }
        if (front) {
            let cz = min(max((hi - hc) / max(r, 1e-6), -1.0), 1.0);
            let sz = sqrt(max(1.0 - cz * cz, 0.0));
            let e1 = phys_perpendicular(up);
            let ph = phys_draw01(&st) * PHYS_TAU;
            n = cz * up + sz * (e1 * cos(ph) + cross(up, e1) * sin(ph));
        }
        pos = r * n + c;
        var d0 = n;
        let tangent = phys_sf(PS_BALL_ALONG_SURFACE);
        if (tangent > 0.0) {
            let w = phys_random_direction(&st);
            var t = cross(n, w);
            if (phys_dot(t, t) > 1e-8) {
                t = phys_normalize(t);
            } else {
                t = phys_perpendicular(n);
            }
            d0 = phys_normalize(t * tangent + n * (1.0 - tangent));
        }
        dir = phys_fan_out(d0, phys_perpendicular(d0), &st);
    } else if (emitter == 4u) {
        let e = (ps.to_end.xyz - ps.from_end.xyz) * f + ps.from_end.xyz;
        let l = e - c;
        let u = phys_draw01(&st);
        pos = u * l + c;
        if (sqrt(phys_dot(l, l)) > 1e-6) {
            dir = phys_normalize(l);
        }
        let jag = phys_sf(PS_LINE_SAG);
        if (jag > 0.0) {
            let e1 = phys_perpendicular(dir);
            let e2 = cross(dir, e1);
            let tick = bitcast<u32>(i32(trunc(floor(t_abs * phys_sf(PS_LINE_SAG_RATE)))));
            let key = (seed ^ (tick * 0x9E3779B1u)) ^ 710688273u;
            var nx = 0.0;
            var ny = 0.0;
            var amp = 1.0;
            var fr = 4.0;
            for (var k = 0u; k < 6u; k++) {
                let x = u * fr;
                nx = amp * (phys_lerp_hash(x, key + 81u * k) - 0.5) + nx;
                ny = amp * (phys_lerp_hash(x, (32586u + 51u * k) ^ key) - 0.5) + ny;
                amp = amp * 0.55;
                fr = fr * 2.3;
            }
            pos = (e1 * nx + e2 * ny) * (jag * sin(u * PHYS_PI)) + pos;
        }
        dir = phys_fan_out(dir, phys_perpendicular(dir), &st);
    } else if (emitter == 5u) {
        let c0 = phys_map_v(8u);
        let c1 = phys_map_v(20u);
        let lx = phys_normalize((phys_map_v(24u) - phys_map_v(12u)) * f + phys_map_v(12u));
        let ly = phys_normalize((phys_map_v(28u) - phys_map_v(16u)) * f + phys_map_v(16u));
        let lw = (phys_map_f(23u) - phys_map_f(11u)) * f + phys_map_f(11u);
        let lh = (phys_map_f(27u) - phys_map_f(15u)) * f + phys_map_f(15u);
        if (ps.pose_dt > 0.0) {
            v_em = (1.0 / ps.pose_dt) * (c1 - c0);
        }
        var x = phys_draw01(&st);
        var y = phys_draw01(&st);
        let mw = phys_map[0];
        let mh = phys_map[1];
        if (min(mw, mh) >= 1u) {
            let n = mw * mh;
            let uc = phys_draw01(&st);
            var lo = 0u;
            if (n >= 2u) {
                var hi = n - 1u;
                while (lo < hi) {
                    let mid = (lo + hi) >> 1u;
                    if (phys_map_f(PHYS_MAP_CDF + mid) < uc) {
                        lo = mid + 1u;
                    } else {
                        hi = mid;
                    }
                }
            }
            let row = lo / mw;
            let col = lo - row * mw;
            x = (x + f32(col)) / f32(mw);
            y = (y + f32(row)) / f32(mh);
            if ((phys_map[2] & PHYS_MAP_COLOUR) != 0u) {
                let cc = phys_map[PHYS_MAP_CDF + n + lo];
                let r5 = phys_quantise(cc, 31.0, &st);
                let g5 = phys_quantise(cc >> 8u, 31.0, &st);
                let b4 = phys_quantise(cc >> 16u, 15.0, &st);
                let code = r5 | (g5 << 5u) | (b4 << 10u);
                cflags = select(code << 18u, PHYS_BLACK, code == 0u);
            }
            dead = (phys_map[2] & PHYS_MAP_EMPTY) != 0u;
        }
        centre = (c1 - c0) * f + c0;
        pos = ly * (lh * y) + (lx * (lw * x) + centre);
        dir = phys_fan_out(dir, axis, &st);
        let sweep = phys_si(PS_SWEEP_FROM);
        if (sweep >= 1) {
            let sx = min(max((x - phys_map_f(4u)) / max(phys_map_f(5u) - phys_map_f(4u), 0.0001), 0.0), 1.0);
            var sw = sx;
            if (sweep == 2) {
                sw = 1.0 - sx;
            } else if (sweep >= 3) {
                let sy = min(max((y - phys_map_f(6u)) / max(phys_map_f(7u) - phys_map_f(6u), 0.0001), 0.0), 1.0);
                sw = select(1.0 - sy, sy, sweep == 3);
            }
            let start = phys_sf(PS_BIRTHS_FROM);
            let band = phys_sf(PS_SWEEP_WIDTH);
            let q = min(max((t_abs - start) / max(phys_sf(PS_BIRTHS_UNTIL) - start, 0.001), 0.0), 1.0) * (band + 1.0) - sw;
            dead = dead || q < 0.0 || q > band;
        }
    } else {
        pos = c;
        if (emitter == 8u) {
            let vnear = max(phys_sf(PS_VIEW_FROM), 0.001);
            let vfar = max(phys_sf(PS_VIEW_TO), vnear * 1.001);
            let k = 3.0 - phys_sf(PS_VIEW_FILL);
            let u = phys_draw01(&st);
            var d = 0.0;
            if (abs(k) < 0.001) {
                d = vnear * exp2(u * log2(vfar / vnear));
            } else {
                let nk = exp2(k * log2(vnear));
                d = exp2((1.0 / k) * log2(u * (exp2(k * log2(vfar)) - nk) + nk));
            }
            let m = phys_sf(PS_VIEW_BORDER) + 1.0;
            let sx = d * (phys_df(PD_TAN_HALF_X) * (m * (phys_draw01(&st) * 2.0 - 1.0)));
            let sy = d * (phys_df(PD_TAN_HALF_Y) * (m * (phys_draw01(&st) * 2.0 - 1.0)));
            pos = phys_dv(PD_CAM_UP) * sy
                + (phys_dv(PD_CAM_RIGHT) * sx + (d * phys_dv(PD_CAM_FORWARD) + phys_dv(PD_EYE)));
        }
        if (emitter == 2u) {
            let size = phys_dv(PD_BOX_EXTENT);
            let bx = phys_draw01(&st);
            let by = phys_draw01(&st);
            let bz = phys_draw01(&st);
            pos = size * (vec3<f32>(bx, by, bz) - 0.5) + pos;
            let soft = phys_sf(PS_BOX_FEATHER);
            if (soft > 0.0) {
                let gx = phys_normal_draw(&st);
                let gy = phys_normal_draw(&st);
                let gz = phys_normal_draw(&st);
                pos = (size * (soft * 0.25)) * vec3<f32>(gx, gy, gz) + pos;
            }
        }
        dir = phys_fan_out(dir, axis, &st);
    }

    var lobe = 1.0;
    let lobes = phys_sf(PS_FAN_DEPTH);
    if (lobes > 0.0 && burst == 0u) {
        let q = phys_rotate_emit(dir * phys_sf(PS_FAN_COUNT))
            + vec3<f32>(0.0, 0.0, f32(seed & 255u) * 0.37);
        lobe = max((lobes * 1.8) * phys_noise_slope(q, 7439u).x + 1.0, 0.05);
    }
    let spd = (lobe * select(phys_sf(PS_LAUNCH_SPEED), split_speed, burst != 0u)) * phys_lognormal(phys_sf(PS_LAUNCH_JITTER), &st);
    var vel = dir * spd + v_em * select(phys_sf(PS_CARRY_MOTION), 0.0, burst != 0u);

    let d_med = phys_df(PD_DIAMETER);
    var d = d_med * phys_lognormal(phys_sf(PS_GRAIN_JITTER), &st);
    let power = phys_sf(PS_GRAIN_POWER);
    if (power > 0.0) {
        let a = -1.0 / power;
        d = min((d_med * exp2(a)) * exp2(a * log2(max(phys_draw01(&st), 1e-4))), d_med * 30.0);
    }
    d = max(d, 5e-6);
    let kelvin_jitter = phys_sf(PS_KELVIN_JITTER);
    var temp = kelvin_jitter * phys_normal_draw(&st) + phys_sf(PS_KELVIN_START);
    var flame = (kelvin_jitter * 0.5) * phys_normal_draw(&st) + phys_sf(PS_BURN_KELVIN);
    var burn = 0.0;
    let burn_secs = phys_sf(PS_BURN_SECS);
    if (burn_secs > 0.0) {
        burn = (burn_secs * (d / d_med)) * phys_lognormal(phys_sf(PS_BURN_JITTER), &st);
    }
    var crack = 0.0;
    if (burn > 0.0 && phys_si(PS_SPLIT_GENERATIONS) >= 1) {
        if (phys_draw01(&st) < phys_sf(PS_SPLIT_CHANCE)) {
            crack = burn * (phys_draw01(&st) * 0.6 + 0.35);
        }
    }
    let shaped = pos;
    if (phys_su(PS_CARRIED) != 0u) {
        let on_arc = emitter == 4u && nodes >= 2u && burst == 0u;
        let p = select(pos, c, on_arc);
        let was = phys_carry(PS_CARRY_FROM, p, 1.0);
        let now = phys_carry(PS_CARRY_TO, p, 1.0);
        var along = mix(phys_carry(PS_CARRY_FROM, v_em, 0.0), phys_carry(PS_CARRY_TO, v_em, 0.0), f);
        if (ps.pose_dt > 0.0) {
            along = along + (now - was) / ps.pose_dt;
        }
        if (!on_arc) {
            pos = mix(was, now, f);
            dir = phys_normalize(mix(phys_carry(PS_CARRY_FROM, dir, 0.0), phys_carry(PS_CARRY_TO, dir, 0.0), f));
        }
        vel = dir * spd + along * select(phys_sf(PS_CARRY_MOTION), 0.0, burst != 0u);
    }
    let mode = phys_su(PS_GLOW_KIND);
    if (phys_su(PS_HOMING) != 0u && (mode == 1u || mode == 2u)) {
        let dist = phys_sf(PS_HOMING_REACH);
        var r = dist * (phys_draw01(&st) * 0.65 + 0.35);
        var aim = dir;
        let flow = phys_sf(PS_HOMING_SHEETS);
        if (flow > 0.0) {
            let shift = f32((phys_mix32(phys_su(PS_SEED)) & 255u) ^ 60u);
            let q = phys_rotate_emit(pos * (1.0 / phys_sf(PS_HOMING_SHEET_SIZE))) + vec3<f32>(0.37, 0.11, -0.23) * shift;
            let nv = vec3<f32>(
                phys_noise_slope(q, 6049u).x,
                phys_noise_slope(q + vec3<f32>(5.2, 1.3, -2.7), 11068u).x,
                phys_noise_slope(q + vec3<f32>(-3.1, 4.4, 1.9), 15965u).x,
            );
            var nh = dir;
            if (phys_dot(nv, nv) > 1e-8) {
                nh = phys_normalize(nv);
            }
            aim = phys_normalize(dir * (1.0 - flow) + nh * (flow * 1.5));
            r = max((((phys_noise_slope(q * 0.7, 20334u).x * 1.4 + 0.5) * 0.4 + 0.6) * dist), dist * 0.1);
        }
        vel = aim * r;
        temp = pos.x;
        flame = pos.y;
        burn = pos.z;
        crack = 0.0;
        pos = pos + vel;
    }

    var flags = cflags | select(0u, PHYS_SKIP, dead);
    if (mode == 1u) {
        if (phys_draw01(&st) < phys_sf(PS_EMBER_SHARE)) {
            flags = flags | PHYS_EMBER;
        }
    }
    let tear = phys_sf(PS_RAGGED);
    if (tear > 0.0 && burst == 0u) {
        let ridge = phys_su(PS_RAGGED_LINES) != 0u;
        var rel = shaped - centre;
        if (ridge && emitter == 3u) {
            rel = phys_normalize(rel + vec3<f32>(1e-7, 0.0, 0.0));
        }
        let p = phys_rotate_emit(rel * (1.0 / phys_sf(PS_RAGGED_SIZE)))
            + vec3<f32>(0.0, 0.0, t_abs * phys_sf(PS_RAGGED_DRIFT));
        let hs = phys_mix32(phys_su(PS_SEED));
        let n = phys_noise_slope(p * 2.7, hs ^ 0xA8BEF3CFu).x * 0.45 + phys_noise_slope(p, hs ^ 0xA8BE8717u).x;
        if ((ridge && abs(n) > (1.0 - tear) * 0.5) || (!ridge && n < (tear - 0.5) * 0.9)) {
            flags = flags | PHYS_SKIP;
        }
    }

    let at = 1u + slot * 4u;
    state[at] = vec4<u32>(bitcast<u32>(pos.x), bitcast<u32>(pos.y), bitcast<u32>(pos.z), bitcast<u32>(vel.x));
    state[at + 1u] = vec4<u32>(bitcast<u32>(vel.y), bitcast<u32>(vel.z), bitcast<u32>(temp), bitcast<u32>(flame));
    state[at + 2u] = vec4<u32>(bitcast<u32>(d), bitcast<u32>(burn), bitcast<u32>(crack), 0u);
    state[at + 3u] = vec4<u32>(bitcast<u32>(tb), id, st, flags);
}
