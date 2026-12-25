struct PhysFlakeTask {
    n: u32,
    level: u32,
    shape: u32,
    point: u32,
    p0: vec3<f32>,
    u0: f32,
    p1: vec3<f32>,
    u1: f32,
    ta: vec3<f32>,
    half: f32,
    tb: vec3<f32>,
    blur: f32,
    rgb: vec3<f32>,
    rl: f32,
    scale: f32,
    cell: u32,
}

@group(0) @binding(30) var<storage, read> phys_shapes: array<vec2<f32>>;
@group(0) @binding(31) var phys_sprite: texture_2d<f32>;

const PHYS_SHAPE_TEXELS: u32 = 5456u;

fn phys_flake_none() -> PhysFlakeTask {
    let z = vec3<f32>(0.0);
    return PhysFlakeTask(0u, 0u, 0u, 0u, z, 0.0, z, 0.0, z, 0.0, z, 0.0, z, 0.0, 0.0, 0u);
}

fn phys_flake_normal(st: PhysStatePlate, mid: vec3<f32>) -> PhysPlate {
    let eye = phys_eye_at(0.5);
    let vf = phys_normalize(eye.pos - mid);
    var t = eye.up;
    if (phys_look.cells.x != 0u) {
        var an = phys_look.sprite.x + (phys_plate_r(st.id, 7u) - 0.5) * phys_look.sprite.y + phys_look.sprite.z * st.age;
        if (phys_look.flake.y == 1u) {
            an = an + atan2(-phys_dot(st.vel, eye.up), phys_dot(st.vel, eye.right));
        }
        t = eye.up * cos(an) + eye.right * sin(an);
    } else if (phys_look.flake.y == 1u) {
        let m = st.vel - vf * phys_dot(vf, st.vel);
        if (phys_dot(m, m) > 1e-14) {
            t = m;
        }
    } else {
        let an = (phys_plate_r(st.id, 7u) + st.age * (phys_look.plate.x * (phys_plate_r(st.id, 8u) - 0.5))) * PHYS_TAU;
        t = eye.up * cos(an) + eye.right * sin(an);
    }
    let uu = phys_normalize(t - vf * phys_dot(vf, t));
    let sg = select(-1.0, 1.0, phys_dot(eye.right, cross(eye.up, eye.fwd)) >= 0.0);
    return PhysPlate(cross(vf, uu) * sg, -uu, vec3<f32>(0.0));
}

fn phys_flake_prepare(slot: u32) -> PhysFlakeTask {
    var out = phys_flake_none();
    let st = phys_state_plate(slot);
    let job = st.job;
    let rgb = vec3<f32>(job.r, job.g, job.b);
    let d = job.diameter;
    let w = job.weight;
    if (rgb.x + rgb.y + rgb.z <= 1e-6 || !phys_finite(rgb.x + rgb.y + rgb.z) || !phys_finite(d) || !phys_finite(w)) {
        return out;
    }
    let p0 = vec3<f32>(job.p0x, job.p0y, job.p0z);
    let p1 = vec3<f32>(job.p1x, job.p1y, job.p1z);
    let a = phys_project(p0, phys_eye_at(job.u0));
    let b = phys_project(p1, phys_eye_at(job.u1));
    if (a.z < 0.01 || b.z < 0.01 || !phys_finite(b.z + (b.y + ((a.z + (a.y + a.x)) + b.x)))) {
        return out;
    }
    let zm = (a.z + b.z) * 0.5;
    let s = phys_view.lens.x / zm;
    let rg = (d * 0.5) * s;
    let coc = ((phys_view.light.x * 0.5) * abs(zm - phys_view.lens.w)) / zm;
    let r = coc + max(rg, phys_view.light.y);
    let level = phys_level_of(select(r, coc + phys_view.light.y, phys_look.cells.x != 0u), 32.0);
    let scale = exp2(-f32(level));
    let margin = r * scale + 2.0;
    let lw = f32(phys_level_dim(phys_view.size.x, level));
    let lh = f32(phys_level_dim(phys_view.size.y, level));
    if (max(a.x, b.x) * scale < -margin || min(a.x, b.x) * scale > margin + lw || max(a.y, b.y) * scale < -margin || min(a.y, b.y) * scale > margin + lh) {
        return out;
    }
    let mid = (p0 + p1) * 0.5;
    var ta = st.ta;
    var tb = st.tb;
    if (phys_look.flake.y != 0u) {
        let f = phys_flake_normal(st, mid);
        ta = f.ta;
        tb = f.tb;
    }
    var half = (d * 0.5) / 0.62;
    var cell = 0u;
    if (phys_look.cells.x != 0u) {
        half = d * 0.5;
        tb = tb * phys_look.sprite.w;
        cell = phys_sprite_cell(st);
    }
    let blur = scale * (phys_view.light.y * 0.5 + coc);
    let len = scale * length(b.xy - a.xy);
    var step = max(min(scale * (r * phys_view.step.x), phys_view.step.y), 0.5);
    let point = coc > rg * 8.0;
    if (len > 0.5 && !point) {
        let eye = phys_eye_at(0.5);
        let c = phys_project(mid, eye);
        let pa = phys_project(ta * half + mid, eye);
        let pb = phys_project(tb * half + mid, eye);
        let m = (b.xy - a.xy) * (scale / len);
        let across = abs(dot(pa.xy - c.xy, m)) + abs(dot(pb.xy - c.xy, m));
        step = min(step, max(scale * (across * 0.62) + blur, 0.3));
    }
    let n = min(job.samples, u32(max(i32(ceil(len / step)), 1)));
    let area = s * ((d * (d * 0.785398185)) * s);
    let facing = abs(phys_dot(phys_normalize(cross(ta, tb)), phys_normalize(mid - phys_eye_at(0.5).pos)));
    let e = (scale * scale) * facing * ((w * (area * (phys_view.light.z * phys_view.light.w))) * 2.0) / f32(n);
    out = PhysFlakeTask(n, level, phys_plate_shape(st.id), select(0u, 1u, point), p0, job.u0, p1, job.u1, ta, half, tb, blur, rgb * e, min(max(rg, coc) * scale, 40.0), scale, cell);
    return out;
}

fn phys_flake_cell(base: u32, size: u32, x: i32, y: i32) -> vec2<f32> {
    if (x < 0 || y < 0 || x >= i32(size) || y >= i32(size)) {
        return vec2<f32>(0.0, 1.0);
    }
    return phys_shapes[base + u32(y) * size + u32(x)];
}

fn phys_flake_sample(base: u32, size: u32, u: f32, v: f32) -> vec2<f32> {
    let fx = floor(u);
    let fy = floor(v);
    let ix = i32(fx);
    let iy = i32(fy);
    let ax = u - fx;
    let ay = v - fy;
    let t00 = phys_flake_cell(base, size, ix, iy);
    let t10 = phys_flake_cell(base, size, ix + 1, iy);
    let t01 = phys_flake_cell(base, size, ix, iy + 1);
    let t11 = phys_flake_cell(base, size, ix + 1, iy + 1);
    let w00 = (1.0 - ax) * (1.0 - ay);
    let w10 = ax * (1.0 - ay);
    let w01 = ay * (1.0 - ax);
    let w11 = ax * ay;
    let alpha = w11 * t11.x + (w01 * t01.x + (w00 * t00.x + w10 * t10.x));
    var shade = 1.0;
    if (alpha > 1e-6) {
        shade = (w11 * (t11.y * t11.x) + (w01 * (t01.y * t01.x) + (w00 * (t00.y * t00.x) + w10 * (t10.y * t10.x)))) / alpha;
    }
    return vec2<f32>(alpha, shade);
}

fn phys_flake_quad(job: PhysFlakeTask, x: f32, y: f32, along: vec2<f32>, side: vec2<f32>, z: f32, sum: f32) -> f32 {
    let wmin = max(job.blur, 0.7);
    var lg = along;
    var sh = side;
    if (dot(side, side) > dot(along, along)) {
        lg = side;
        sh = along;
    }
    var ll = length(lg);
    if (ll < wmin) {
        if (ll <= 1e-6) {
            lg = vec2<f32>(wmin, 0.0);
        } else {
            lg = lg * (wmin / ll);
        }
        ll = wmin;
    }
    let across = abs(sh.y * lg.x - sh.x * lg.y) / ll;
    if (across < wmin) {
        let perp = vec2<f32>(-lg.y, lg.x) / ll;
        let sg = select(1.0, -1.0, dot(sh, perp) < 0.0);
        sh = perp * (sg * (wmin - across)) + sh;
    }
    let kl = job.blur / ll + 1.0;
    let ks = job.blur / max(length(sh), 0.001) + 1.0;
    let l = lg * kl;
    let sd = sh * ks;
    let det = l.x * sd.y - l.y * sd.x;
    if (abs(det) < 1e-6) {
        return 0.0;
    }
    let inv = 1.0 / det;
    let lm = max(ll, 0.001);
    let mip = u32(clamp(floor(log2(max(max(32.0 / lm, (job.blur * 32.0) / lm), 1.0))), 0.0, 4.0));
    let offsets = array<u32, 5>(0u, 4096u, 5120u, 5376u, 5440u);
    let base = job.shape * PHYS_SHAPE_TEXELS + offsets[mip];
    let size = 64u >> mip;
    let lw = i32(phys_level_dim(phys_view.size.x, job.level));
    let lh = i32(phys_level_dim(phys_view.size.y, job.level));
    let ex = abs(l.x) + abs(sd.x) + 1.0;
    let ey = abs(l.y) + abs(sd.y) + 1.0;
    let x0 = max(i32(floor(x - ex)), 0);
    let x1 = min(lw - 1, i32(ceil(x + ex)));
    let y0 = max(i32(floor(y - ey)), 0);
    let y1 = min(lh - 1, i32(ceil(y + ey)));
    let lay = phys_level_base(job.level);
    var part = 0.0;
    for (var py = y0; py <= y1; py = py + 1) {
        let dy = (f32(py) + 0.5) - y;
        for (var px = x0; px <= x1; px = px + 1) {
            let dx = (f32(px) + 0.5) - x;
            let s = inv * (sd.y * dx - sd.x * dy);
            let t = inv * (l.x * dy - l.y * dx);
            if (max(abs(s), abs(t)) > 1.0) {
                continue;
            }
            let tex = phys_flake_sample(base, size, ((kl * s) * 0.5 + 0.5) * f32(size) - 0.5, ((ks * t) * 0.5 + 0.5) * f32(size) - 0.5);
            if (tex.x < 0.001) {
                continue;
            }
            if (sum <= 0.0) {
                part = part + tex.x;
            } else {
                let c = job.rgb * ((tex.x * tex.y) / sum) * phys_hide(job.level, px, py, z, job.rl);
                phys_deposit(lay + (u32(py) * u32(lw) + u32(px)) * PHYS_LIGHT_WORDS, c, z);
            }
        }
    }
    return part;
}

fn phys_sprite_cell(st: PhysStatePlate) -> u32 {
    let n = phys_look.cells.z;
    if (n <= 1u) {
        return 0u;
    }
    let r = phys_unit_float(phys_mix32(st.id ^ 0x5BD1E995u));
    let rate = phys_look.fit.z;
    var u = 0.0;
    switch phys_look.cells.y {
        case 1u: { u = st.age * rate; }
        case 2u: { u = fract(st.age * rate); }
        case 3u: { u = select(0.0, st.age / st.life, st.life > 0.0); }
        case 4u: { u = r; }
        case 5u: { u = fract(r + st.age * rate); }
        default: { return 0u; }
    }
    return min(u32(clamp(u, 0.0, 1.0) * f32(n) + 1e-4), n - 1u);
}

fn phys_sprite_texel(level: i32, p: vec2<i32>, lo: vec2<i32>, hi: vec2<i32>) -> vec4<f32> {
    if (any(p < lo) || any(p >= hi)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(phys_sprite, p, level);
}

fn phys_sprite_sample(level: u32, cell: u32, u: f32, v: f32) -> vec4<f32> {
    let k = exp2(-f32(level));
    let cols = max(phys_look.cells.w, 1u);
    let size = phys_look.fit.xy * k;
    let o = vec2<f32>(f32(cell % cols), f32(cell / cols)) * size;
    let dims = vec2<i32>(textureDimensions(phys_sprite, level));
    let lo = vec2<i32>(round(o));
    let hi = min(max(vec2<i32>(round(o + size)), lo + vec2<i32>(1)), dims);
    let p = o + vec2<f32>(u, v) * size - 0.5;
    let b = floor(p);
    let f = p - b;
    let i = vec2<i32>(b);
    let l = i32(level);
    let t00 = phys_sprite_texel(l, i, lo, hi);
    let t10 = phys_sprite_texel(l, i + vec2<i32>(1, 0), lo, hi);
    let t01 = phys_sprite_texel(l, i + vec2<i32>(0, 1), lo, hi);
    let t11 = phys_sprite_texel(l, i + vec2<i32>(1, 1), lo, hi);
    return mix(mix(t00, t10, f.x), mix(t01, t11, f.x), f.y);
}

fn phys_sprite_quad(job: PhysFlakeTask, x: f32, y: f32, along: vec2<f32>, side: vec2<f32>, z: f32) {
    let area = abs(along.x * side.y - along.y * side.x) * 4.0;
    if (area < 1e-6) {
        return;
    }
    let wmin = max(job.blur, 0.7);
    var lg = along;
    var sh = side;
    var ll = length(lg);
    if (ll < wmin) {
        if (ll <= 1e-6) {
            lg = vec2<f32>(wmin, 0.0);
        } else {
            lg = lg * (wmin / ll);
        }
        ll = wmin;
    }
    let across = abs(sh.y * lg.x - sh.x * lg.y) / ll;
    if (across < wmin) {
        let perp = vec2<f32>(-lg.y, lg.x) / ll;
        let sg = select(1.0, -1.0, dot(sh, perp) < 0.0);
        sh = perp * (sg * (wmin - across)) + sh;
    }
    let ls = max(length(sh), 0.001);
    let kl = job.blur / ll + 1.0;
    let ks = job.blur / ls + 1.0;
    let l = lg * kl;
    let sd = sh * ks;
    let det = l.x * sd.y - l.y * sd.x;
    if (abs(det) < 1e-6) {
        return;
    }
    let inv = 1.0 / det;
    let texels = max(phys_look.fit.x / (2.0 * ll), phys_look.fit.y / (2.0 * ls)) * max(job.blur, 1.0);
    let top = f32(textureNumLevels(phys_sprite) - 1u);
    let mip = u32(clamp(floor(log2(max(texels, 1.0))), 0.0, top));
    let norm = phys_look.sprite.w / (area * 0.785398185);
    let lw = i32(phys_level_dim(phys_view.size.x, job.level));
    let lh = i32(phys_level_dim(phys_view.size.y, job.level));
    let ex = abs(l.x) + abs(sd.x) + 1.0;
    let ey = abs(l.y) + abs(sd.y) + 1.0;
    let x0 = max(i32(floor(x - ex)), 0);
    let x1 = min(lw - 1, i32(ceil(x + ex)));
    let y0 = max(i32(floor(y - ey)), 0);
    let y1 = min(lh - 1, i32(ceil(y + ey)));
    let lay = phys_level_base(job.level);
    for (var py = y0; py <= y1; py = py + 1) {
        let dy = (f32(py) + 0.5) - y;
        for (var px = x0; px <= x1; px = px + 1) {
            let dx = (f32(px) + 0.5) - x;
            let s = inv * (sd.y * dx - sd.x * dy);
            let t = inv * (l.x * dy - l.y * dx);
            if (max(abs(s), abs(t)) > 1.0) {
                continue;
            }
            let tex = phys_sprite_sample(mip, job.cell, (kl * s) * 0.5 + 0.5, (ks * t) * 0.5 + 0.5);
            if (max(tex.x, max(tex.y, tex.z)) < 1e-6) {
                continue;
            }
            let c = job.rgb * tex.xyz * norm * phys_hide(job.level, px, py, z, job.rl);
            phys_deposit(lay + (u32(py) * u32(lw) + u32(px)) * PHYS_LIGHT_WORDS, c, z);
        }
    }
}

@compute @workgroup_size(64)
fn phys_flakes(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, 0u) / PHYS_LANES;
    if (k >= phys_pick.count) {
        return;
    }
    let job = phys_flake_prepare(phys_pick.first + k);
    if (lane == 0u && job.n > 0u && job.level > 0u) {
        atomicMax(&phys_light[phys_tail() + job.level], 1u);
    }
    for (var i = lane; i < job.n; i = i + PHYS_LANES) {
        let f = (f32(i) + 0.5) / f32(job.n);
        let eye = phys_eye_at(mix(job.u0, job.u1, f));
        let pos = mix(job.p0, job.p1, f);
        let c = phys_project(pos, eye);
        if (c.z < 0.01) {
            continue;
        }
        let x = c.x * job.scale;
        let y = c.y * job.scale;
        if (job.point != 0u) {
            phys_splat_seen(job.level, x, y, job.rl, job.rgb, phys_view.step.z > 0.5, c.z);
            continue;
        }
        let pa = phys_project(job.ta * job.half + pos, eye);
        let pb = phys_project(job.tb * job.half + pos, eye);
        let along = vec2<f32>(pa.x * job.scale - x, pa.y * job.scale - y);
        let side = vec2<f32>(pb.x * job.scale - x, pb.y * job.scale - y);
        if (phys_look.cells.x != 0u) {
            phys_sprite_quad(job, x, y, along, side, c.z);
            continue;
        }
        let sum = phys_flake_quad(job, x, y, along, side, c.z, 0.0);
        if (sum > 0.0) {
            phys_flake_quad(job, x, y, along, side, c.z, sum);
        }
    }
}
