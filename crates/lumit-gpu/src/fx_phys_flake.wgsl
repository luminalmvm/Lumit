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
    soft: f32,
}

@group(0) @binding(30) var<storage, read> phys_shapes: array<vec2<f32>>;
@group(0) @binding(31) var phys_sprite: texture_2d<f32>;
@group(0) @binding(32) var<storage, read_write> phys_costs: array<vec2<f32>>;

var<workgroup> phys_lane_costs: array<f32, 64>;

const PHYS_SHAPE_TEXELS: u32 = 5456u;
const PHYS_TAPS: u32 = 16u;
const PHYS_LAY_COST: f32 = 16.0;

struct PhysTaps {
    n: u32,
    kept: u32,
    radius: f32,
    grow: f32,
    back: mat2x2<f32>,
}

fn phys_tap(i: u32, turned: vec2<f32>) -> vec2<f32> {
    return turned * sqrt((f32(i) + 0.5) / f32(PHYS_TAPS));
}

fn phys_tap_turn(d: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(-0.7373688 * d.x - 0.6754903 * d.y, 0.6754903 * d.x - 0.7373688 * d.y);
}

fn phys_taps(level: u32, x: f32, y: f32, blur: f32, widened: f32) -> PhysTaps {
    var out = PhysTaps(1u, 1u, 0.0, 1.0, mat2x2<f32>(1.0, 0.0, 0.0, 1.0));
    if (blur <= 0.7) {
        return out;
    }
    out.n = PHYS_TAPS;
    out.kept = 0xFFFFu;
    out.radius = max(blur - 0.8 * widened, 0.5 * blur);
    if (phys_plain(1.0)) {
        return out;
    }
    var iris = phys_disc(1.0);
    iris.edge = 0.02;
    iris.rim = 0.0;
    iris.onion = 0.0;
    let sa = sqrt(iris.aspect);
    let middle = phys_level_middle(level);
    let hd = max(length(middle - f32(phys_level_rim(level))), 0.001);
    let pc = vec2<f32>(x, y) - middle;
    let rho = length(pc) / hd;
    let ks = sqrt(1.0 + 2.0 * max(iris.swirl, 0.0) * rho * rho);
    let n = pc / max(length(pc), 0.001);
    let turn = mat2x2<f32>(ks, 0.0, 0.0, ks) + mat2x2<f32>(n * n.x, n * n.y) * (1.0 / ks - ks);
    out.back = turn * mat2x2<f32>(1.0 / sa, 0.0, 0.0, sa);
    out.grow = max(sa, 1.0 / sa) * ks;
    let off = vec2<f32>(sa * ks, ks / sa) * (1.6 * iris.cateye / hd) * pc;
    var kept = 0u;
    var turned = vec2<f32>(1.0, 0.0);
    for (var i = 0u; i < PHYS_TAPS; i = i + 1u) {
        if (phys_disc_weight(phys_tap(i, turned), 1.0, off, iris) > 0.5) {
            kept = kept | (1u << i);
        }
        turned = phys_tap_turn(turned);
    }
    out.kept = select(kept, 1u, kept == 0u);
    return out;
}

fn phys_flake_none() -> PhysFlakeTask {
    let z = vec3<f32>(0.0);
    return PhysFlakeTask(0u, 0u, 0u, 0u, z, 0.0, z, 0.0, z, 0.0, z, 0.0, z, 0.0, 0.0, 0u, 0.0);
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
    let point = coc > rg * 1.25;
    let base = select(32.0, 16.0, coc > rg * 0.5 && !point);
    let level = phys_level_of(select(r, coc + phys_view.light.y, phys_look.cells.x != 0u), base);
    let scale = exp2(-f32(level));
    let margin = 1.5 * r * scale + 2.0;
    let lw = f32(phys_level_dim(phys_view.size.x, level));
    let lh = f32(phys_level_dim(phys_view.size.y, level));
    let rim = f32(phys_level_rim(level));
    let low = min(a.xy, b.xy) * scale + rim;
    let high = max(a.xy, b.xy) * scale + rim;
    if (high.x < -margin || low.x > margin + lw || high.y < -margin || low.y > margin + lh) {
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
    let shape = phys_plate_shape(st.id);
    var tint = vec3<f32>(e);
    if (point && phys_look.cells.x != 0u) {
        tint = e * phys_sprite_mean(cell) * (phys_look.sprite.w / 0.785398185);
    } else if (point) {
        tint = vec3<f32>(e * phys_flake_mean(shape).y);
    }
    out = PhysFlakeTask(n, level, shape, select(0u, 1u, point), p0, job.u0, p1, job.u1, ta, half, tb, blur, rgb * tint, min(max(rg, coc) * scale, 40.0), scale, cell, 0.85 * rg * scale);
    return out;
}

fn phys_sprite_mean(cell: u32) -> vec3<f32> {
    let top = textureNumLevels(phys_sprite) - 1u;
    let level = min(u32(ceil(log2(max(max(phys_look.fit.x, phys_look.fit.y), 1.0)))), top);
    let cols = max(phys_look.cells.w, 1u);
    let size = phys_look.fit.xy * exp2(-f32(level));
    let o = vec2<f32>(f32(cell % cols), f32(cell / cols)) * size;
    let dims = vec2<i32>(textureDimensions(phys_sprite, level));
    let lo = min(vec2<i32>(o + 0.01), dims - 1);
    let hi = clamp(vec2<i32>(round(o + size)), lo + 1, dims);
    var sum = vec3<f32>(0.0);
    for (var y = lo.y; y < hi.y; y = y + 1) {
        for (var x = lo.x; x < hi.x; x = x + 1) {
            sum = sum + textureLoad(phys_sprite, vec2<i32>(x, y), i32(level)).xyz;
        }
    }
    return sum / f32((hi.x - lo.x) * (hi.y - lo.y));
}

fn phys_flake_mean(shape: u32) -> vec2<f32> {
    var sum = vec2<f32>(0.0);
    for (var i = PHYS_SHAPE_TEXELS - 16u; i < PHYS_SHAPE_TEXELS; i = i + 1u) {
        let t = phys_shapes[shape * PHYS_SHAPE_TEXELS + i];
        sum = sum + vec2<f32>(t.x, t.x * t.y);
    }
    return vec2<f32>(sum.x / 16.0, select(1.0, sum.y / sum.x, sum.x > 1e-6));
}

fn phys_flake_disc(job: PhysFlakeTask, x: f32, y: f32, z: f32, first: u32, lanes: u32) {
    let r = job.rl;
    let soft = phys_view.step.z > 0.5;
    var pt = phys_round(job.level, x, y, r, job.rgb, soft);
    if (!phys_plain(1.0)) {
        pt = phys_bokeh(job.level, x, y, r, job.rgb, soft, 1.0);
    }
    if (!pt.live) {
        return;
    }
    var k = phys_reach(r, soft, 1.0);
    let edge = min(job.soft, 0.9 * r);
    if (!pt.normal_draw && r >= 3.0 && edge > pt.iris.edge) {
        let was = pt.iris.edge;
        pt.rgb = pt.rgb * ((3.0 * r * r + was * was) / (3.0 * r * r + edge * edge));
        pt.iris.edge = edge;
        pt.reach = r + edge;
        k = i32(ceil(f32(k) * (1.0 + edge / r)));
    }
    let lw = i32(phys_level_dim(phys_view.size.x, job.level));
    let lh = i32(phys_level_dim(phys_view.size.y, job.level));
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    let x0 = max(fx - k, 0);
    let y0 = max(fy - k, 0);
    let bw = min(fx + k, lw - 1) - x0 + 1;
    let bh = min(fy + k, lh - 1) - y0 + 1;
    if (bw <= 0 || bh <= 0) {
        return;
    }
    let lay = phys_level_base(job.level);
    for (var t = first; t < u32(bw * bh); t = t + lanes) {
        let px = x0 + i32(t % u32(bw));
        let py = y0 + i32(t / u32(bw));
        let w = phys_point_weight(pt, px, py, x, y);
        if (phys_enough(pt, w)) {
            phys_deposit(lay + (u32(py) * u32(lw) + u32(px)) * PHYS_LIGHT_WORDS, pt.rgb * w * phys_hide(job.level, px, py, z, r), z);
        }
    }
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

const PHYS_FLAKE_MOST: f32 = 8192.0;

fn phys_flake_quad(job: PhysFlakeTask, x: f32, y: f32, along: vec2<f32>, side: vec2<f32>, z: f32, sum: f32, first: u32, lanes: u32) -> f32 {
    let wmin = max(job.blur * 0.7, 0.7);
    var lg = along;
    var sh = side;
    if (dot(side, side) > dot(along, along)) {
        lg = side;
        sh = along;
    }
    var ll = length(lg);
    let was = sqrt(abs(along.x * side.y - along.y * side.x));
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
    let taps = phys_taps(job.level, x, y, job.blur, max(wmin - was, 0.0));
    if (taps.n > 1u && sum <= 0.0) {
        let share = f32(countOneBits(taps.kept)) / f32(taps.n);
        return abs(lg.x * sh.y - lg.y * sh.x) * 4.0 * share * phys_flake_mean(job.shape).x;
    }
    let lm = max(ll, 0.001);
    let mip = u32(clamp(floor(log2(max(max(32.0 / lm, (taps.radius * 20.0) / lm), 1.0))), 0.0, 4.0));
    let rim = select(1.0, 1.0 + exp2(f32(mip) - 6.0), taps.n > 1u);
    let kl = job.blur * taps.grow / ll + rim;
    let ks = job.blur * taps.grow / max(length(sh), 0.001) + rim;
    let l = lg * kl;
    let sd = sh * ks;
    let det = l.x * sd.y - l.y * sd.x;
    if (abs(det) < 1e-6) {
        return 0.0;
    }
    let inv = 1.0 / det;
    let offsets = array<u32, 5>(0u, 4096u, 5120u, 5376u, 5440u);
    let base = job.shape * PHYS_SHAPE_TEXELS + offsets[mip];
    let size = 64u >> mip;
    let lw = i32(phys_level_dim(phys_view.size.x, job.level));
    let lh = i32(phys_level_dim(phys_view.size.y, job.level));
    let ex = abs(l.x) + abs(sd.x) + 1.0;
    let ey = abs(l.y) + abs(sd.y) + 1.0;
    var x0 = max(i32(floor(x - ex)), 0);
    var x1 = min(lw - 1, i32(ceil(x + ex)));
    var y0 = max(i32(floor(y - ey)), 0);
    var y1 = min(lh - 1, i32(ceil(y + ey)));
    if (x1 < x0 || y1 < y0) {
        return 0.0;
    }
    if (sum <= 0.0) {
        if (ex * ey > PHYS_FLAKE_MOST) {
            return abs(lg.x * sh.y - lg.y * sh.x) * 4.0 * phys_flake_mean(job.shape).x;
        }
        x0 = i32(floor(x - ex));
        x1 = i32(ceil(x + ex));
        y0 = i32(floor(y - ey));
        y1 = i32(ceil(y + ey));
    }
    let bw = x1 - x0 + 1;
    let bh = y1 - y0 + 1;
    let lay = phys_level_base(job.level);
    let tx = taps.radius * taps.back[0];
    let ty = taps.radius * taps.back[1];
    let across_x = vec2<f32>(kl * inv * (sd.y * tx.x - sd.x * tx.y), ks * inv * (l.x * tx.y - l.y * tx.x));
    let across_y = vec2<f32>(kl * inv * (sd.y * ty.x - sd.x * ty.y), ks * inv * (l.x * ty.y - l.y * ty.x));
    var part = 0.0;
    for (var at = first; at < u32(bw * bh); at = at + lanes) {
        let px = x0 + i32(at % u32(bw));
        let py = y0 + i32(at / u32(bw));
        let dx = (f32(px) + 0.5) - x;
        let dy = (f32(py) + 0.5) - y;
        let s = inv * (sd.y * dx - sd.x * dy);
        let t = inv * (l.x * dy - l.y * dx);
        if (max(abs(s), abs(t)) > 1.0) {
            continue;
        }
        var tex = vec2<f32>(0.0, 1.0);
        if (taps.n == 1u) {
            tex = phys_flake_sample(base, size, ((kl * s) * 0.5 + 0.5) * f32(size) - 0.5, ((ks * t) * 0.5 + 0.5) * f32(size) - 0.5);
        } else {
            var turned = vec2<f32>(1.0, 0.0);
            var shade = 0.0;
            for (var i = 0u; i < taps.n; i = i + 1u) {
                if ((taps.kept & (1u << i)) != 0u) {
                    let d = phys_tap(i, turned);
                    let q = ((vec2<f32>(kl * s, ks * t) - across_x * d.x - across_y * d.y) * 0.5 + 0.5) * f32(size) - 0.5;
                    let one = phys_flake_sample(base, size, q.x, q.y);
                    tex.x = tex.x + one.x / f32(taps.n);
                    shade = shade + one.x * one.y / f32(taps.n);
                }
                turned = phys_tap_turn(turned);
            }
            tex.y = select(1.0, shade / tex.x, tex.x > 1e-6);
        }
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

fn phys_sprite_quad(job: PhysFlakeTask, x: f32, y: f32, along: vec2<f32>, side: vec2<f32>, z: f32, first: u32, lanes: u32) {
    let area = abs(along.x * side.y - along.y * side.x) * 4.0;
    if (area < 1e-6) {
        return;
    }
    let wmin = max(job.blur * 0.7, 0.7);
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
    let taps = phys_taps(job.level, x, y, job.blur, max(wmin - sqrt(area * 0.25), 0.0));
    let kl = job.blur * taps.grow / ll + 1.0;
    let ks = job.blur * taps.grow / ls + 1.0;
    let l = lg * kl;
    let sd = sh * ks;
    let det = l.x * sd.y - l.y * sd.x;
    if (abs(det) < 1e-6) {
        return;
    }
    let inv = 1.0 / det;
    let texels = max(phys_look.fit.x / (2.0 * ll), phys_look.fit.y / (2.0 * ls)) * max(taps.radius * 0.625, 1.0);
    let top = f32(textureNumLevels(phys_sprite) - 1u);
    let mip = u32(clamp(floor(log2(max(texels, 1.0))), 0.0, top));
    let share = 1.0 / f32(countOneBits(taps.kept));
    let wide = abs(lg.x * sh.y - lg.y * sh.x) * 4.0;
    let norm = phys_look.sprite.w * share / (wide * 0.785398185);
    let tx = taps.radius * taps.back[0];
    let ty = taps.radius * taps.back[1];
    let across_x = vec2<f32>(kl * inv * (sd.y * tx.x - sd.x * tx.y), ks * inv * (l.x * tx.y - l.y * tx.x));
    let across_y = vec2<f32>(kl * inv * (sd.y * ty.x - sd.x * ty.y), ks * inv * (l.x * ty.y - l.y * ty.x));
    let lw = i32(phys_level_dim(phys_view.size.x, job.level));
    let lh = i32(phys_level_dim(phys_view.size.y, job.level));
    let ex = abs(l.x) + abs(sd.x) + 1.0;
    let ey = abs(l.y) + abs(sd.y) + 1.0;
    let x0 = max(i32(floor(x - ex)), 0);
    let x1 = min(lw - 1, i32(ceil(x + ex)));
    let y0 = max(i32(floor(y - ey)), 0);
    let y1 = min(lh - 1, i32(ceil(y + ey)));
    let bw = x1 - x0 + 1;
    let bh = y1 - y0 + 1;
    if (bw <= 0 || bh <= 0) {
        return;
    }
    let lay = phys_level_base(job.level);
    for (var at = first; at < u32(bw * bh); at = at + lanes) {
        let px = x0 + i32(at % u32(bw));
        let py = y0 + i32(at / u32(bw));
        let dx = (f32(px) + 0.5) - x;
        let dy = (f32(py) + 0.5) - y;
        let s = inv * (sd.y * dx - sd.x * dy);
        let t = inv * (l.x * dy - l.y * dx);
        if (max(abs(s), abs(t)) > 1.0) {
            continue;
        }
        var tex = vec4<f32>(0.0);
        var turned = vec2<f32>(1.0, 0.0);
        for (var i = 0u; i < taps.n; i = i + 1u) {
            if ((taps.kept & (1u << i)) != 0u) {
                let d = phys_tap(i, turned) * f32(taps.n != 1u);
                let q = (vec2<f32>(kl * s, ks * t) - across_x * d.x - across_y * d.y) * 0.5 + 0.5;
                tex = tex + phys_sprite_sample(mip, job.cell, q.x, q.y);
            }
            turned = phys_tap_turn(turned);
        }
        if (max(tex.x, max(tex.y, tex.z)) < 1e-6) {
            continue;
        }
        let c = job.rgb * tex.xyz * norm * phys_hide(job.level, px, py, z, job.rl);
        phys_deposit(lay + (u32(py) * u32(lw) + u32(px)) * PHYS_LIGHT_WORDS, c, z);
    }
}

fn phys_flake_cost(job: PhysFlakeTask) -> f32 {
    if (job.n == 0u) {
        return 0.0;
    }
    let sprite = phys_look.cells.x != 0u;
    let looks = min(job.n, 16u);
    let rim = f32(phys_level_rim(job.level));
    let dims = vec2<f32>(f32(phys_level_dim(phys_view.size.x, job.level)), f32(phys_level_dim(phys_view.size.y, job.level)));
    var sum = 0.0;
    for (var i = 0u; i < looks; i = i + 1u) {
        let f = (f32(i) + 0.5) / f32(looks);
        let eye = phys_eye_at(mix(job.u0, job.u1, f));
        let pos = mix(job.p0, job.p1, f);
        let c = phys_project(pos, eye);
        if (c.z < 0.01) {
            continue;
        }
        let at = c.xy * job.scale + rim;
        var most = 0.0;
        var box = vec2<f32>(0.0);
        var each = 1.0;
        if (job.point != 0u) {
            box = vec2<f32>(f32(phys_reach(job.rl, phys_view.step.z > 0.5, 1.0)) * 1.9 + 1.0);
        } else {
            let pa = phys_project(job.ta * job.half + pos, eye);
            let pb = phys_project(job.tb * job.half + pos, eye);
            let taps = phys_taps(job.level, at.x, at.y, job.blur, 0.0);
            each = f32(taps.n);
            box = (abs(pa.xy - c.xy) + abs(pb.xy - c.xy)) * job.scale * 1.25 + 2.0 * (job.blur * taps.grow + max(job.blur * 0.7, 0.7) + 1.0);
            if (!sprite && taps.n == 1u) {
                most = min(4.0 * box.x * box.y, 4.0 * PHYS_FLAKE_MOST) * f32(max(PHYS_LANES / job.n, 1u));
            }
        }
        let size = clamp(at + box, vec2<f32>(0.0), dims) - clamp(at - box, vec2<f32>(0.0), dims);
        sum = sum + size.x * size.y * (each + PHYS_LAY_COST) + most;
    }
    let cost = sum * (f32(job.n) / f32(looks));
    return select(1.0, cost + 1.0, phys_finite(cost));
}

@compute @workgroup_size(64)
fn phys_flake_costs(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    var cost = 0.0;
    if (k < phys_pick.count) {
        cost = phys_flake_cost(phys_flake_prepare(phys_pick.first + k));
    }
    phys_lane_costs[lane] = cost;
    workgroupBarrier();
    if (lane == 0u) {
        var out = vec2<f32>(0.0);
        for (var i = 0u; i < 64u; i = i + 1u) {
            out = vec2<f32>(out.x + phys_lane_costs[i], max(out.y, phys_lane_costs[i]));
        }
        phys_costs[k / PHYS_LANES] = out;
    }
}

@compute @workgroup_size(64)
fn phys_flakes(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let piece = phys_index(wg, groups, 0u) / PHYS_LANES + phys_pick.pieces.y;
    if (piece >= phys_pick.pieces.z) {
        return;
    }
    let job = phys_flake_prepare(phys_pick.first + piece % phys_pick.count);
    let band = piece / phys_pick.count;
    if (lane == 0u && job.n > 0u && job.level > 0u) {
        atomicMax(&phys_light[phys_tail() + job.level], 1u);
    }
    let least = max(PHYS_LANES / max(job.n, 1u), 1u);
    let turns = min(phys_pick.pieces.x, 1u << (31u - countLeadingZeros(max(job.n / PHYS_LANES, 1u))));
    let lanes = least * (phys_pick.pieces.x / turns);
    let first = lane % least + least * (band / turns);
    let rim = f32(phys_level_rim(job.level));
    for (var i = lane / least + PHYS_LANES * (band % turns); i < job.n; i = i + PHYS_LANES * turns) {
        let f = (f32(i) + 0.5) / f32(job.n);
        let eye = phys_eye_at(mix(job.u0, job.u1, f));
        let pos = mix(job.p0, job.p1, f);
        let c = phys_project(pos, eye);
        if (c.z < 0.01) {
            continue;
        }
        let x = c.x * job.scale + rim;
        let y = c.y * job.scale + rim;
        if (job.point != 0u) {
            phys_flake_disc(job, x, y, c.z, first, lanes);
            continue;
        }
        let pa = phys_project(job.ta * job.half + pos, eye);
        let pb = phys_project(job.tb * job.half + pos, eye);
        let along = (pa.xy - c.xy) * job.scale;
        let side = (pb.xy - c.xy) * job.scale;
        if (phys_look.cells.x != 0u) {
            phys_sprite_quad(job, x, y, along, side, c.z, first, lanes);
            continue;
        }
        let sum = phys_flake_quad(job, x, y, along, side, c.z, 0.0, 0u, 1u);
        if (sum > 0.0) {
            phys_flake_quad(job, x, y, along, side, c.z, sum, first, lanes);
        }
    }
}
