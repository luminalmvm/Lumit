struct PhysJob {
    p0x: f32,
    p0y: f32,
    p0z: f32,
    p1x: f32,
    p1y: f32,
    p1z: f32,
    u0: f32,
    u1: f32,
    r: f32,
    g: f32,
    b: f32,
    diameter: f32,
    weight: f32,
    samples: u32,
}

struct PhysView {
    pos0: vec4<f32>,
    right0: vec4<f32>,
    up0: vec4<f32>,
    fwd0: vec4<f32>,
    pos1: vec4<f32>,
    right1: vec4<f32>,
    up1: vec4<f32>,
    fwd1: vec4<f32>,
    lens: vec4<f32>,
    light: vec4<f32>,
    step: vec4<f32>,
    shutter: vec4<f32>,
    size: vec4<u32>,
    jobs: vec4<u32>,
    iris: vec4<f32>,
    bokeh: vec4<f32>,
    swirl: vec4<f32>,
    depth: vec4<f32>,
    out: vec4<f32>,
}

struct PhysSpan {
    soft: u32,
    swept: u32,
    level: u32,
    n: u32,
    a: vec2<f32>,
    ab: vec2<f32>,
    rl: f32,
    work: f32,
    reach: f32,
    rgb: vec3<f32>,
    b: f32,
    za: f32,
    dz: f32,
}

struct PhysEye {
    pos: vec3<f32>,
    right: vec3<f32>,
    up: vec3<f32>,
    fwd: vec3<f32>,
}

struct PhysDisc {
    blades: i32,
    angle: f32,
    round: f32,
    aspect: f32,
    cateye: f32,
    rim: f32,
    onion: f32,
    fringe: f32,
    swirl: f32,
    edge: f32,
}

struct PhysPoint {
    live: bool,
    normal_draw: bool,
    fx: i32,
    fy: i32,
    k: i32,
    inv2s2: f32,
    reach: f32,
    rgb: vec3<f32>,
    bokeh: bool,
    m: mat2x2<f32>,
    off: vec2<f32>,
    r: f32,
    iris: PhysDisc,
}

struct PhysTrail {
    open: bool,
    a: vec3<f32>,
    b: vec3<f32>,
    ta: f32,
    tb: f32,
    sum: vec3<f32>,
    dsum: f32,
    hsum: f32,
    s: f32,
    reach: f32,
    laid: u32,
}

@group(0) @binding(8) var<storage, read_write> phys_jobs: array<PhysJob>;
@group(0) @binding(9) var<storage, read_write> phys_light: array<atomic<u32>>;
@group(0) @binding(10) var<uniform> phys_view: PhysView;
@group(0) @binding(11) var<storage, read_write> phys_bins: array<atomic<u32>>;
@group(0) @binding(18) var phys_occluder: texture_2d<f32>;
@group(0) @binding(21) var<storage, read_write> phys_args: array<u32, 12>;

const PHYS_LEVELS: u32 = 7u;
const PHYS_LEVEL_RIM: u32 = 2u;
const PHYS_LIGHT_WORDS: u32 = 6u;
const PHYS_TAIL_WORDS: u32 = 16u;
const PHYS_LANES: u32 = 64u;
const PHYS_TILE_WORK: f32 = 240.0;
const PHYS_TILE_WORK_SMEAR: f32 = 160.0;
const PHYS_TILE_WORK_STILL: f32 = 400.0;
const PHYS_TILE_WORK_SHAPED: f32 = 64.0;
override PHYS_SHAPED: bool = true;
const PHYS_TILE: u32 = 16u;
const PHYS_TILE_WORDS: u32 = 1536u;
const PHYS_BINS_HEAD: u32 = 16u;
const PHYS_MASK_TILES: u32 = 32u;
const PHYS_PAIRS_PER_JOB: u32 = 16u;
const PHYS_SAMPLES: u32 = 4096u;
const PHYS_BEND: f32 = 0.25;
const PHYS_DIM: f32 = 0.0006;
const PHYS_DIM_BASE: f32 = 3.0;

var<workgroup> phys_tile_sum: array<atomic<u32>, 1536>;
var<workgroup> phys_tile_head: vec4<u32>;
var<workgroup> phys_scan: array<u32, 256>;
var<workgroup> phys_tile_spans: array<PhysSpan, 64>;

fn phys_level_rim(level: u32) -> u32 {
    return select(PHYS_LEVEL_RIM, 0u, level == 0u);
}

fn phys_level_dim(n: u32, level: u32) -> u32 {
    return ((n + (1u << level) - 1u) >> level) + 2u * phys_level_rim(level);
}

fn phys_level_middle(level: u32) -> vec2<f32> {
    return vec2<f32>(f32(phys_level_dim(phys_view.size.x, level)), f32(phys_level_dim(phys_view.size.y, level))) * 0.5;
}

fn phys_level_base(level: u32) -> u32 {
    var off = 0u;
    for (var k = 0u; k < level; k = k + 1u) {
        off = off + phys_level_dim(phys_view.size.x, k) * phys_level_dim(phys_view.size.y, k);
    }
    return off * PHYS_LIGHT_WORDS;
}

fn phys_tail() -> u32 {
    return phys_level_base(PHYS_LEVELS);
}

fn phys_add_limbs(i: u32, x: vec2<u32>) {
    let old = atomicAdd(&phys_light[i], x.x);
    let up = x.y + select(0u, 1u, old > ~x.x);
    if (up != 0u) {
        atomicAdd(&phys_light[i + 1u], up);
    }
}

fn phys_light_add(i: u32, v: f32) {
    if (!(v > 0.0)) {
        return;
    }
    phys_add_limbs(i, phys_to_fixed(v, PHYS_TWO_POW_32));
}

fn phys_lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn phys_flag(bit: u32) -> bool {
    return (u32(phys_view.depth.z) & bit) != 0u;
}

fn phys_hide(level: u32, px: i32, py: i32, z: f32, r: f32) -> f32 {
    if (!phys_flag(2u)) {
        return 1.0;
    }
    let dims = vec2<i32>(textureDimensions(phys_occluder));
    let s = f32(1u << level);
    let rim = f32(phys_level_rim(level));
    let q = clamp(vec2<i32>((vec2<f32>(f32(px), f32(py)) + 0.5 - rim) * s), vec2<i32>(0), dims - 1);
    let behind = textureLoad(phys_occluder, q, 0).r + phys_view.depth.y;
    let w = phys_view.depth.x * z;
    let soft = max(r * s * w / phys_view.lens.x, 1e-6);
    return clamp(0.5 + (behind - w) / (soft + soft), 0.0, 1.0);
}

fn phys_depth_word(i: u32) -> u32 {
    return phys_tail() + PHYS_TAIL_WORDS + (i / PHYS_LIGHT_WORDS) * 2u;
}

fn phys_fixed_or_none(v: f32) -> vec2<u32> {
    if (!(v > 0.0)) {
        return vec2<u32>(0u);
    }
    return phys_to_fixed(v, PHYS_TWO_POW_32);
}

fn phys_deposit(i: u32, c: vec3<f32>, z: f32) {
    let r = phys_fixed_or_none(c.x);
    let g = phys_fixed_or_none(c.y);
    let b = phys_fixed_or_none(c.z);
    let was_r = atomicAdd(&phys_light[i], r.x);
    let was_g = atomicAdd(&phys_light[i + 2u], g.x);
    let was_b = atomicAdd(&phys_light[i + 4u], b.x);
    let was = vec3<u32>(was_r, was_g, was_b);
    let up = vec3<u32>(r.y, g.y, b.y) + select(vec3<u32>(0u), vec3<u32>(1u), was > ~vec3<u32>(r.x, g.x, b.x));
    if (any(up != vec3<u32>(0u))) {
        atomicAdd(&phys_light[i + 1u], up.x);
        atomicAdd(&phys_light[i + 3u], up.y);
        atomicAdd(&phys_light[i + 5u], up.z);
    }
    if (phys_flag(1u)) {
        phys_light_add(phys_depth_word(i), z * phys_lum(c));
    }
}

fn phys_tile_add_one(i: u32, v: f32) {
    if (!(v > 0.0)) {
        return;
    }
    let x = phys_to_fixed(v, PHYS_TWO_POW_32);
    let old = atomicAdd(&phys_tile_sum[i], x.x);
    let up = x.y + select(0u, 1u, old > ~x.x);
    if (up != 0u) {
        atomicAdd(&phys_tile_sum[i + 1u], up);
    }
}

fn phys_tile_add(p: u32, c: vec3<f32>, z: f32, level: u32, px: i32, py: i32) {
    let i = p * PHYS_LIGHT_WORDS;
    phys_tile_add_one(i, c.x);
    phys_tile_add_one(i + 2u, c.y);
    phys_tile_add_one(i + 4u, c.z);
    if (phys_flag(1u)) {
        let lw = phys_level_dim(phys_view.size.x, level);
        phys_light_add(phys_depth_word(phys_level_base(level) + (u32(py) * lw + u32(px)) * PHYS_LIGHT_WORDS), z * phys_lum(c));
    }
}

fn phys_finite(x: f32) -> bool {
    return abs(x) <= 3.4028235e38;
}

fn phys_eye_at(t: f32) -> PhysEye {
    let v = phys_view;
    return PhysEye(
        t * (v.pos1.xyz - v.pos0.xyz) + v.pos0.xyz,
        phys_normalize(t * (v.right1.xyz - v.right0.xyz) + v.right0.xyz),
        phys_normalize(t * (v.up1.xyz - v.up0.xyz) + v.up0.xyz),
        phys_normalize(t * (v.fwd1.xyz - v.fwd0.xyz) + v.fwd0.xyz),
    );
}

fn phys_project(p: vec3<f32>, eye: PhysEye) -> vec3<f32> {
    let d = p - eye.pos;
    let z = phys_dot(d, eye.fwd);
    let s = phys_view.lens.x / z;
    return vec3<f32>(
        s * phys_dot(d, eye.right) + phys_view.lens.y,
        phys_view.lens.z - phys_dot(d, eye.up) * s,
        z,
    );
}

fn phys_level_of(r: f32, base: f32) -> u32 {
    if (r <= base) {
        return 0u;
    }
    return u32(min(i32(ceil(log2(r / base))), 6));
}

fn phys_erf(x: f32) -> f32 {
    let a = abs(x);
    let far = a >= 1.00296;
    let t = select(x * x, a, far);
    let u = select(x, -t, far);
    var p = select(8.48349446e-05, 0.000112198715, far);
    p = p * t + select(-0.000821309164, -0.00132752524, far);
    p = p * t + select(0.00521348882, 0.00839653518, far);
    p = p * t + select(-0.0268687736, -0.0402465835, far);
    p = p * t + select(0.112840049, 0.159504309, far);
    p = p * t + select(-0.376126647, 0.912917674, far);
    p = p * t + select(0.128379151, 0.62906, far);
    p = p * u + u;
    if (far) {
        let e = 1.0 - exp2(p);
        return select(-e, e, x >= 0.0);
    }
    return p;
}

fn phys_gauss_sum(k: i32, f: i32, c: f32, inv2s2: f32) -> f32 {
    var s = 0.0;
    for (var i = -k; i <= k; i = i + 1) {
        let d = (f32(i + f) + 0.5) - c;
        s = s + exp2((inv2s2 * (d * d)) * -1.44269502);
    }
    return s;
}

fn phys_disc_row(dy: f32, x: f32, fx: i32, k: i32, reach: f32) -> vec2<i32> {
    let h2 = reach * reach - dy * dy;
    if (h2 <= 0.0) {
        return vec2<i32>(1, 0);
    }
    let h = sqrt(h2);
    return vec2<i32>(
        max(-k, i32(floor((x - h) - 0.5)) - fx),
        min(k, i32(ceil((x + h) - 0.5)) - fx),
    );
}

fn phys_feather(r: f32) -> f32 {
    return max(-phys_view.step.z, 0.0) * r * 0.5;
}

fn phys_footprint(r: f32, soft: bool) -> i32 {
    let sigma = max(r * 0.7, 0.35);
    return select(i32(ceil(r + max(1.0, phys_feather(r)))), i32(ceil(sigma * 2.5)), r < 1.5 || soft);
}

fn phys_edge(level: u32, r: f32) -> f32 {
    return select(0.5, 1.0, level > 0u && r > 8.0);
}

fn phys_round(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool) -> PhysPoint {
    let normal_draw = r < 1.5 || soft;
    let sigma = max(r * 0.7, 0.35);
    let k = phys_footprint(r, soft);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    let inv2s2 = 1.0 / (sigma * (sigma + sigma));
    var iris = phys_disc(0.0);
    iris.edge = max(phys_edge(level, r), phys_feather(r));
    let reach = r + iris.edge;
    var sum = 0.0;
    if (normal_draw) {
        if (sigma >= 1.0) {
            let e = phys_erf(f32(k) / (sigma * 1.41421354));
            sum = e * ((sigma * (sigma * 6.28318548)) * e);
        } else {
            sum = phys_gauss_sum(k, fx, x, inv2s2) * phys_gauss_sum(k, fy, y, inv2s2);
        }
    } else if (r >= 3.0) {
        sum = r * (r * 3.14159274) + 1.04719755 * iris.edge * iris.edge;
    } else {
        for (var j = -k; j <= k; j = j + 1) {
            let dy = (f32(j + fy) + 0.5) - y;
            let span = phys_disc_row(dy, x, fx, k, reach);
            for (var i = span.x; i <= span.y; i = i + 1) {
                let dx = (f32(i + fx) + 0.5) - x;
                sum = sum + clamp((reach - sqrt(dx * dx + dy * dy)) * 0.5 / iris.edge, 0.0, 1.0);
            }
        }
    }
    return PhysPoint(sum > 0.0, normal_draw, fx, fy, k, inv2s2, reach, rgb * (1.0 / sum), false, mat2x2<f32>(1.0, 0.0, 0.0, 1.0), vec2<f32>(0.0), r, iris);
}

fn phys_disc(b: f32) -> PhysDisc {
    let v = phys_view;
    if (b <= 0.0) {
        return PhysDisc(0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5);
    }
    let aspect = select(pow(v.iris.w, b), 1.0, v.iris.w == 1.0);
    return PhysDisc(i32(v.iris.x), v.iris.y, v.iris.z, aspect, b * v.bokeh.x, b * v.bokeh.y, b * v.bokeh.z, b * v.bokeh.w, b * v.swirl.x, 0.5);
}

fn phys_plain(b: f32) -> bool {
    let v = phys_view;
    return !PHYS_SHAPED || b <= 0.0 || ((v.iris.x <= 2.0 || v.iris.z >= 0.999) && v.iris.w == 1.0 && all(v.bokeh == vec4<f32>(0.0)) && v.swirl.x == 0.0);
}

fn phys_reach(r: f32, soft: bool, b: f32) -> i32 {
    let k = phys_footprint(r, soft);
    if (phys_plain(b)) {
        return k;
    }
    let iris = phys_disc(b);
    let sa = sqrt(iris.aspect);
    let grow = (1.0 + 0.07 * iris.fringe) * max(sa, 1.0 / sa) * sqrt(1.0 + 2.0 * iris.swirl);
    return i32(ceil(f32(k) * grow));
}

fn phys_overlap(off: vec2<f32>, r: f32) -> f32 {
    let l = length(off);
    if (l <= 0.0) {
        return 1.0;
    }
    let x = l / (r + r);
    if (x >= 1.0) {
        return 0.0;
    }
    return (2.0 * acos(x) - 2.0 * x * sqrt(1.0 - x * x)) / 3.14159274;
}

fn phys_disc_weight(d: vec2<f32>, r: f32, off: vec2<f32>, iris: PhysDisc) -> f32 {
    let l = length(d);
    if (l >= r + iris.edge) {
        return 0.0;
    }
    var re = r;
    if (iris.blades >= 3) {
        let seg = 6.28318548 / f32(iris.blades);
        var m = (atan2(d.y, d.x) - iris.angle) % seg;
        if (m < 0.0) {
            m = m + seg;
        }
        let bs = cos(seg * 0.5) / cos(m - seg * 0.5);
        re = r * (iris.round * (1.0 - bs) + bs);
    }
    let ramp = 0.5 / iris.edge;
    var w = clamp((re - l) * ramp + 0.5, 0.0, 1.0);
    if (w > 0.0 && max(iris.rim, iris.onion) > 0.0) {
        let q = min(l / max(re, 0.001), 1.0);
        let q2 = q * q;
        w = w * ((1.0 - iris.rim) + 3.0 * iris.rim * q2 * q2);
        if (iris.onion > 0.0) {
            w = w * (1.0 + 0.55 * iris.onion * q * cos(34.5575218 * q));
        }
    }
    if (w > 0.0 && (off.x != 0.0 || off.y != 0.0)) {
        w = w * clamp((r - length(d - off)) * ramp + 0.5, 0.0, 1.0);
    }
    return w;
}

fn phys_bokeh(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool, b: f32) -> PhysPoint {
    var iris = phys_disc(b);
    iris.edge = max(phys_edge(level, r), phys_feather(r));
    let normal_draw = r < select(1.5, 1.0, level > 0u) || soft;
    let sa = sqrt(iris.aspect);
    var m = mat2x2<f32>(sa, 0.0, 0.0, 1.0 / sa);
    let c = phys_level_middle(level);
    let hd = max(length(c - f32(phys_level_rim(level))), 0.001);
    let pc = vec2<f32>(x, y) - c;
    let lc = length(pc);
    var ks = 1.0;
    if (iris.swirl > 0.0 && lc > 0.001) {
        let n = pc / lc;
        let rho = lc / hd;
        ks = sqrt(1.0 + 2.0 * iris.swirl * rho * rho);
        let t = mat2x2<f32>(1.0 / ks, 0.0, 0.0, 1.0 / ks) + mat2x2<f32>(n * n.x, n * n.y) * (ks - 1.0 / ks);
        m = m * t;
    }
    var off = vec2<f32>(0.0);
    if (iris.cateye > 0.0) {
        off = vec2<f32>(sa * ks, ks / sa) * ((1.6 * iris.cateye * r) / hd) * pc;
    }
    let k = phys_reach(r, soft, b);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    let sigma = max(r * 0.7, 0.35);
    let inv2s2 = 1.0 / (sigma * (sigma + sigma));
    let kg = phys_footprint(r, soft);
    var sum = 0.0;
    if (normal_draw) {
        if (sigma >= 1.0) {
            let e = phys_erf(f32(kg) / (sigma * 1.41421354));
            sum = e * ((sigma * (sigma * 6.28318548)) * e);
        } else {
            sum = phys_gauss_sum(kg, fx, x, inv2s2) * phys_gauss_sum(kg, fy, y, inv2s2);
        }
    } else if (r >= 3.0) {
        var area = r * (r * 3.14159274);
        if (iris.blades >= 3) {
            let n = f32(iris.blades);
            area = mix(n * 0.5 * r * r * sin(6.28318548 / n), area, iris.round);
        }
        sum = (area + 1.04719755 * iris.edge * iris.edge) * phys_overlap(off, r);
    } else {
        for (var j = -k; j <= k; j = j + 1) {
            for (var i = -k; i <= k; i = i + 1) {
                let d = m * (vec2<f32>(f32(i + fx), f32(j + fy)) + 0.5 - vec2<f32>(x, y));
                sum = sum + phys_disc_weight(d, r, off, iris);
            }
        }
    }
    return PhysPoint(sum > 0.0, normal_draw, fx, fy, k, inv2s2, r + iris.edge, rgb * (1.0 / sum), true, m, off, r, iris);
}

fn phys_round_weight(pt: PhysPoint, px: i32, py: i32, x: f32, y: f32) -> f32 {
    let dx = (f32(px) + 0.5) - x;
    let dy = (f32(py) + 0.5) - y;
    let d2 = dx * dx + dy * dy;
    if (pt.normal_draw) {
        return exp2((pt.inv2s2 * d2) * -1.44269502);
    }
    return clamp((pt.reach - sqrt(d2)) * 0.5 / pt.iris.edge, 0.0, 1.0);
}

fn phys_point_weight(pt: PhysPoint, px: i32, py: i32, x: f32, y: f32) -> vec3<f32> {
    let dx = (f32(px) + 0.5) - x;
    let dy = (f32(py) + 0.5) - y;
    if (pt.bokeh) {
        let d = pt.m * vec2<f32>(dx, dy);
        if (pt.normal_draw) {
            return vec3<f32>(exp2((pt.inv2s2 * dot(d, d)) * -1.44269502));
        }
        let g = phys_disc_weight(d, pt.r, pt.off, pt.iris);
        if (pt.iris.fringe <= 0.0) {
            return vec3<f32>(g);
        }
        let kf = 1.0 + 0.07 * pt.iris.fringe;
        let red = phys_disc_weight(d, pt.r * kf, pt.off * kf, pt.iris) / (kf * kf);
        let blue = phys_disc_weight(d, pt.r / kf, pt.off / kf, pt.iris) * (kf * kf);
        return vec3<f32>(red, g, blue);
    }
    let d2 = dx * dx + dy * dy;
    if (pt.normal_draw) {
        return vec3<f32>(exp2((pt.inv2s2 * d2) * -1.44269502));
    }
    return vec3<f32>(clamp((pt.reach - sqrt(d2)) * 0.5 / pt.iris.edge, 0.0, 1.0));
}

fn phys_enough(pt: PhysPoint, w: vec3<f32>) -> bool {
    return select(w.y, w.x + w.y + w.z, pt.bokeh) >= 0.001;
}

fn phys_lay_point(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool, b: f32) {
    let lw = phys_level_dim(phys_view.size.x, level);
    let lh = phys_level_dim(phys_view.size.y, level);
    let k = phys_footprint(r, soft);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    if (fx - k >= i32(lw) || fy - k >= i32(lh) || ((k + fx) | (k + fy)) < 0) {
        return;
    }
    let pt = phys_round(level, x, y, r, rgb, soft);
    if (!pt.live) {
        return;
    }
    let base = phys_level_base(level);
    if (level > 0u) {
        atomicMax(&phys_light[phys_tail() + level], 1u);
    }
    for (var py = max(fy - k, 0); py <= min(fy + k, i32(lh) - 1); py = py + 1) {
        var span = vec2<i32>(-k, k);
        if (!pt.normal_draw) {
            span = phys_disc_row((f32(py) + 0.5) - y, x, fx, k, pt.reach);
        }
        for (var px = max(fx + span.x, 0); px <= min(fx + span.y, i32(lw) - 1); px = px + 1) {
            let w = phys_round_weight(pt, px, py, x, y);
            if (w >= 0.001) {
                phys_deposit(base + (u32(py) * lw + u32(px)) * PHYS_LIGHT_WORDS, pt.rgb * w, 0.0);
            }
        }
    }
}

fn phys_splat_seen(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool, z: f32) {
    let lw = phys_level_dim(phys_view.size.x, level);
    let lh = phys_level_dim(phys_view.size.y, level);
    let k = phys_footprint(r, soft);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    if (fx - k >= i32(lw) || fy - k >= i32(lh) || ((k + fx) | (k + fy)) < 0) {
        return;
    }
    let pt = phys_round(level, x, y, r, rgb, soft);
    if (!pt.live) {
        return;
    }
    let base = phys_level_base(level);
    if (level > 0u) {
        atomicMax(&phys_light[phys_tail() + level], 1u);
    }
    for (var py = max(fy - k, 0); py <= min(fy + k, i32(lh) - 1); py = py + 1) {
        var span = vec2<i32>(-k, k);
        if (!pt.normal_draw) {
            span = phys_disc_row((f32(py) + 0.5) - y, x, fx, k, pt.reach);
        }
        for (var px = max(fx + span.x, 0); px <= min(fx + span.y, i32(lw) - 1); px = px + 1) {
            let w = phys_round_weight(pt, px, py, x, y);
            if (w >= 0.001) {
                phys_deposit(base + (u32(py) * lw + u32(px)) * PHYS_LIGHT_WORDS, pt.rgb * w * phys_hide(level, px, py, z, r), z);
            }
        }
    }
}

fn phys_splat_iris(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool, b: f32, z: f32) {
    let lw = phys_level_dim(phys_view.size.x, level);
    let lh = phys_level_dim(phys_view.size.y, level);
    let k = phys_reach(r, soft, b);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    if (fx - k >= i32(lw) || fy - k >= i32(lh) || ((k + fx) | (k + fy)) < 0) {
        return;
    }
    let pt = phys_bokeh(level, x, y, r, rgb, soft, b);
    if (!pt.live) {
        return;
    }
    let base = phys_level_base(level);
    if (level > 0u) {
        atomicMax(&phys_light[phys_tail() + level], 1u);
    }
    for (var py = max(fy - k, 0); py <= min(fy + k, i32(lh) - 1); py = py + 1) {
        var span = vec2<i32>(-k, k);
                for (var px = max(fx + span.x, 0); px <= min(fx + span.y, i32(lw) - 1); px = px + 1) {
            let w = phys_point_weight(pt, px, py, x, y);
            if (phys_enough(pt, w)) {
                phys_deposit(base + (u32(py) * lw + u32(px)) * PHYS_LIGHT_WORDS, pt.rgb * w * phys_hide(level, px, py, z, r), z);
            }
        }
    }
}

fn phys_tile_point(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool, z: f32, box: vec4<i32>, first: u32, lanes: u32) {
    let k = phys_footprint(r, soft);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    let x0 = max(fx - k, box.x);
    let y0 = max(fy - k, box.y);
    let bw = min(fx + k, box.z) - x0 + 1;
    let bh = min(fy + k, box.w) - y0 + 1;
    if (bw <= 0 || bh <= 0) {
        return;
    }
    let pt = phys_round(level, x, y, r, rgb, soft);
    if (!pt.live) {
        return;
    }
    for (var t = first; t < u32(bw * bh); t = t + lanes) {
        let px = x0 + i32(t % u32(bw));
        let py = y0 + i32(t / u32(bw));
        let w = phys_round_weight(pt, px, py, x, y);
        if (w >= 0.001) {
            phys_tile_add(u32(py - box.y) * PHYS_TILE + u32(px - box.x), pt.rgb * w * phys_hide(level, px, py, z, r), z, level, px, py);
        }
    }
}

fn phys_tile_iris(level: u32, x: f32, y: f32, r: f32, rgb: vec3<f32>, soft: bool, b: f32, z: f32, box: vec4<i32>, first: u32, lanes: u32) {
    let k = phys_reach(r, soft, b);
    let fx = i32(floor(x));
    let fy = i32(floor(y));
    let x0 = max(fx - k, box.x);
    let y0 = max(fy - k, box.y);
    let bw = min(fx + k, box.z) - x0 + 1;
    let bh = min(fy + k, box.w) - y0 + 1;
    if (bw <= 0 || bh <= 0) {
        return;
    }
    let pt = phys_bokeh(level, x, y, r, rgb, soft, b);
    if (!pt.live) {
        return;
    }
    for (var t = first; t < u32(bw * bh); t = t + lanes) {
        let px = x0 + i32(t % u32(bw));
        let py = y0 + i32(t / u32(bw));
        let w = phys_point_weight(pt, px, py, x, y);
        if (phys_enough(pt, w)) {
            phys_tile_add(u32(py - box.y) * PHYS_TILE + u32(px - box.x), pt.rgb * w * phys_hide(level, px, py, z, r), z, level, px, py);
        }
    }
}

fn phys_swept_z(span: PhysSpan, px: i32, py: i32) -> f32 {
    let l2 = dot(span.ab, span.ab);
    let q = vec2<f32>(f32(px) + 0.5, f32(py) + 0.5) - span.a;
    let t = select(0.0, clamp(dot(q, span.ab) / l2, 0.0, 1.0), l2 > 1e-8);
    return span.za + t * span.dz;
}

fn phys_smear_weight(span: PhysSpan, px: i32, py: i32, len: f32) -> f32 {
    let sigma = max(span.rl * 0.7, 0.35);
    let along = span.ab / len;
    let q = vec2<f32>(f32(px) + 0.5, f32(py) + 0.5) - span.a;
    let u = dot(along, q);
    let v = abs(along.y * q.x - along.x * q.y);
    let far = sigma * 2.6 + 0.4;
    if (v >= far || u <= -far || u >= len + far) {
        return 0.0;
    }
    let across = 0.707106781 / sqrt(max(sigma * sigma - 0.0833333333, 0.04));
    let ends = 0.707106781 / sigma;
    let wide = phys_erf((v + 0.5) * across) - phys_erf((v - 0.5) * across);
    return 0.25 * wide * (phys_erf(u * ends) - phys_erf((u - len) * ends)) / len;
}

fn phys_swept_weight(span: PhysSpan, px: i32, py: i32) -> f32 {
    let len = sqrt(span.ab.x * span.ab.x + span.ab.y * span.ab.y);
    if (len < 0.0001) {
        return 0.0;
    }
    if (span.swept == 2u) {
        return phys_smear_weight(span, px, py, len);
    }
    let r = span.rl;
    let e = phys_edge(span.level, r);
    let ro = r + e;
    let ri = max(r - e, 0.0);
    let dx = span.ab.x / len;
    let dy = span.ab.y / len;
    let qx = (f32(px) + 0.5) - span.a.x;
    let qy = (f32(py) + 0.5) - span.a.y;
    let u = dx * qx + (dy * qy);
    let v = abs((dy * qx) - (dx * qy));
    if (v >= ro || !(u > -ro && u < ro + len)) {
        return 0.0;
    }
    let v2 = v * v;
    var hi = 0.0;
    if (v < ri) {
        hi = sqrt(ri * ri - v2);
    }
    let ho = sqrt(ro * ro - v2);
    let cover = max(min(u + ho, len) - max(u - ho, 0.0), 0.0) + max(min(u + hi, len) - max(u - hi, 0.0), 0.0);
    return (1.0 / ((r * r + e * e) * 3.14159274 * len)) * (cover * 0.5);
}

fn phys_even(a: vec3<f32>, b: vec3<f32>, r: f32) -> bool {
    if (!phys_flag(2u)) {
        return true;
    }
    let low = min(a.xy, b.xy) - 2.0 * r;
    let gap = (max(a.xy, b.xy) + 2.0 * r - low) * 0.5;
    var least = 1.0;
    var most = 0.0;
    for (var i = 0; i < 9; i = i + 1) {
        let q = vec2<i32>(floor(low + gap * vec2<f32>(f32(i % 3), f32(i / 3))));
        let h = phys_hide(0u, q.x, q.y, (a.z + b.z) * 0.5, r);
        least = min(least, h);
        most = max(most, h);
    }
    return most - least < 0.05;
}

fn phys_span(job: PhysJob) -> PhysSpan {
    var span = PhysSpan();
    var colour = vec3<f32>(job.r, job.g, job.b);
    let d = job.diameter;
    let w = job.weight;
    if (job.r + job.g + job.b <= 1e-6 || !phys_finite(job.r + job.g + job.b) || !phys_finite(d) || job.samples < 1u) {
        return span;
    }
    let a = phys_project(vec3<f32>(job.p0x, job.p0y, job.p0z), phys_eye_at(job.u0));
    if (a.z < 0.01) {
        return span;
    }
    let b = phys_project(vec3<f32>(job.p1x, job.p1y, job.p1z), phys_eye_at(job.u1));
    if (b.z < 0.01) {
        return span;
    }
    if (!phys_finite(b.z + (b.y + ((a.z + (a.y + a.x)) + b.x))) || !phys_finite(w)) {
        return span;
    }
    if (phys_flag(8u)) {
        let mv = clamp((b.xy - a.xy) / max(job.u1 - job.u0, 1e-6), vec2<f32>(-phys_view.out.y), vec2<f32>(phys_view.out.y));
        colour = vec3<f32>(mv + phys_view.out.y, 1.0) * phys_lum(colour);
    }
    let zm = (a.z + b.z) * 0.5;
    let s = phys_view.lens.x / zm;
    let area = s * ((d * (d * 0.785398185)) * s);
    let coc = ((phys_view.light.x * 0.5) * abs(zm - phys_view.lens.w)) / zm;
    let geo = max(phys_view.light.y, (d * 0.5) * s);
    let r = max(geo, coc);
    let soft = phys_view.step.z > 0.5;
    let light = max(colour.r, max(colour.g, colour.b)) * w * area * phys_view.light.z * phys_view.light.w;
    let peak = light * select(2.0, 1.0, phys_plain(1.0)) / (r * (3.14159274 * r + 2.0 * distance(a.xy, b.xy)));
    let dim = peak < PHYS_DIM && !soft && !phys_flag(8u);
    let small = r <= PHYS_DIM_BASE;
    let defocus = select(0.0, (coc - geo) / coc, coc > geo && !(dim && small));
    var level = 0u;
    var rl = 0.0;
    if (soft) {
        let l0 = phys_level_of(r, 10.0);
        level = phys_level_of(r + r, 10.0);
        let sc = exp2(-f32(level));
        rl = r * sc;
        if (level > l0) {
            rl = sqrt(max(sc * ((r * (r * 0.49) + f32(1u << (l0 + l0)) * 0.25) * sc) - 0.25, 0.0)) / 0.7;
        }
    } else {
        let coarse = dim && !small && phys_even(a, b, r);
        level = phys_level_of(r, select(32.0, PHYS_DIM_BASE, coarse));
        rl = r * exp2(-f32(level));
        if (coarse) {
            let wide = rl * rl + 0.416666667 * exp2(-f32(level + level)) - 0.444444444;
            rl = select(sqrt(wide * 0.510204082), sqrt(wide - 0.416666667), wide > 2.67 || !phys_plain(defocus));
        }
    }
    let scale = exp2(-f32(level));
    rl = min(rl, 40.0);
    let rim = f32(phys_level_rim(level));
    let xa = a.x * scale + rim;
    let ya = a.y * scale + rim;
    let xb = b.x * scale + rim;
    let yb = b.y * scale + rim;
    let margin = rl + 2.0;
    let lw = f32(phys_level_dim(phys_view.size.x, level));
    let lh = f32(phys_level_dim(phys_view.size.y, level));
    if (max(xa, xb) < -margin || min(xa, xb) > margin + lw || max(ya, yb) < -margin || min(ya, yb) > margin + lh) {
        return span;
    }
    let dx = xb - xa;
    let dy = yb - ya;
    let s1 = max(min(rl * phys_view.step.x, phys_view.step.y), 0.5);
    let s2 = max(s1, max(rl * 0.7, 0.35) * 1.2);
    let normal_draw = rl < 1.5 || soft;
    let n = min(job.samples, u32(max(i32(ceil(sqrt(dx * dx + dy * dy) / select(s1, s2, normal_draw))), 1)));
    let e = scale * (scale * (w * (area * (phys_view.light.z * phys_view.light.w))));
    let plain = phys_plain(defocus);
    let smear = normal_draw && n > 3u && plain;
    let swept = smear || (rl >= 1.5 && n > 3u && !soft && plain && phys_view.step.z == 0.0);
    let k = phys_reach(rl, soft, defocus);
    let foot = select(rl + rl + 3.0, f32(k + k + 1), normal_draw || !plain || phys_view.step.z < 0.0);
    let reach = select(f32(k), select(ceil(rl + 0.5) + 1.0, f32(k + 1), smear), swept);
    let work = select(foot * foot * f32(n), foot * (length(vec2<f32>(dx, dy)) + foot), smear);
    let whole = select(1.0, 1.0 / phys_erf(1.83847763 + 0.282842712 / max(rl * 0.7, 0.35)), smear);
    span = PhysSpan(u32(soft), select(u32(swept), 2u, smear), level, n, vec2<f32>(xa, ya), vec2<f32>(dx, dy), rl, work, reach, colour * select(e / f32(n), e * whole, swept), defocus, a.z, b.z - a.z);
    return span;
}

fn phys_draw_smear(span: PhysSpan) {
    let len = length(span.ab);
    if (len < 0.0001) {
        return;
    }
    let lw = phys_level_dim(phys_view.size.x, span.level);
    let lh = phys_level_dim(phys_view.size.y, span.level);
    let base = phys_level_base(span.level);
    if (span.level > 0u) {
        atomicMax(&phys_light[phys_tail() + span.level], 1u);
    }
    let sigma = max(span.rl * 0.7, 0.35);
    let along = span.ab / len;
    let far = sigma * 2.6 + 0.4;
    let across = 0.707106781 / sqrt(max(sigma * sigma - 0.0833333333, 0.04));
    let ends = 0.707106781 / sigma;
    let light = span.rgb * (0.25 / len);
    let low = min(span.a, span.a + span.ab) - far;
    let high = max(span.a, span.a + span.ab) + far;
    let y0 = max(i32(floor(low.y)), 0);
    let y1 = min(i32(floor(high.y)), i32(lh) - 1);
    let slant = abs(along.y) > 0.01;
    for (var py = y0; py <= y1; py = py + 1) {
        let qy = f32(py) + 0.5 - span.a.y;
        var row = vec2<f32>(low.x, high.x);
        if (slant) {
            let mid = span.a.x + qy * along.x / along.y;
            let half = far / abs(along.y);
            row = vec2<f32>(max(row.x, mid - half), min(row.y, mid + half));
        }
        let x0 = max(i32(floor(row.x)), 0);
        let x1 = min(i32(floor(row.y)), i32(lw) - 1);
        for (var px = x0; px <= x1; px = px + 1) {
            let qx = f32(px) + 0.5 - span.a.x;
            let u = along.x * qx + along.y * qy;
            let v = abs(along.y * qx - along.x * qy);
            if (v >= far || u <= -far || u >= len + far) {
                continue;
            }
            var w = phys_erf((v + 0.5) * across) - phys_erf((v - 0.5) * across);
            let e0 = u * ends;
            let e1 = (len - u) * ends;
            if (min(e0, e1) > 3.0) {
                w = w + w;
            } else {
                w = w * (phys_erf(e0) + phys_erf(e1));
            }
            let z = span.za + clamp(u / len, 0.0, 1.0) * span.dz;
            phys_deposit(base + (u32(py) * lw + u32(px)) * PHYS_LIGHT_WORDS, light * w * phys_hide(span.level, px, py, z, span.rl), z);
        }
    }
}

fn phys_draw_job(span: PhysSpan) {
    if (span.swept == 2u) {
        phys_draw_smear(span);
        return;
    }
    if (span.swept == 0u) {
        for (var i = 0u; i < span.n; i = i + 1u) {
            let t = (f32(i) + 0.5) / f32(span.n);
            let p = span.ab * t + span.a;
            phys_splat_seen(span.level, p.x, p.y, span.rl, span.rgb, span.soft != 0u, span.za + t * span.dz);
        }
        return;
    }
    let lw = phys_level_dim(phys_view.size.x, span.level);
    let lh = phys_level_dim(phys_view.size.y, span.level);
    let b = span.a + span.ab;
    let x0 = max(i32(floor(min(span.a.x, b.x) - span.reach)), 0);
    let x1 = min(i32(floor(max(span.a.x, b.x) + span.reach)), i32(lw) - 1);
    let y0 = max(i32(floor(min(span.a.y, b.y) - span.reach)), 0);
    let y1 = min(i32(floor(max(span.a.y, b.y) + span.reach)), i32(lh) - 1);
    let base = phys_level_base(span.level);
    if (span.level > 0u) {
        atomicMax(&phys_light[phys_tail() + span.level], 1u);
    }
    let long = length(span.ab);
    let steep = abs(span.ab.y) > 0.01 * long;
    for (var py = y0; py <= y1; py = py + 1) {
        var row = vec2<i32>(x0, x1);
        if (steep) {
            let mid = span.a.x + (f32(py) + 0.5 - span.a.y) * span.ab.x / span.ab.y - 0.5;
            let half = span.reach * long / abs(span.ab.y);
            row = vec2<i32>(max(x0, i32(floor(mid - half))), min(x1, i32(ceil(mid + half))));
        }
        for (var px = row.x; px <= row.y; px = px + 1) {
            let w = phys_swept_weight(span, px, py);
            if (w > 0.0) {
                let z = phys_swept_z(span, px, py);
                phys_deposit(base + (u32(py) * lw + u32(px)) * PHYS_LIGHT_WORDS, span.rgb * w * phys_hide(span.level, px, py, z, span.rl), z);
            }
        }
    }
}

fn phys_draw_iris(span: PhysSpan) {
    for (var i = 0u; i < span.n; i = i + 1u) {
        let t = (f32(i) + 0.5) / f32(span.n);
        let p = span.ab * t + span.a;
        phys_splat_iris(span.level, p.x, p.y, span.rl, span.rgb, span.soft != 0u, span.b, span.za + t * span.dz);
    }
}

fn phys_lay_span(span: PhysSpan) {
    if (phys_plain(span.b)) {
        phys_draw_job(span);
    } else {
        phys_draw_iris(span);
    }
}

fn phys_put(job: PhysJob) {
    let slot = atomicAdd(&phys_light[phys_tail() + 8u], 1u);
    if (slot < phys_view.jobs.z) {
        phys_jobs[slot] = job;
        return;
    }
    let span = phys_span(job);
    if (span.n != 0u) {
        phys_draw_job(span);
    }
}

fn phys_path(pa: vec3<f32>, pb: vec3<f32>, ta: f32, tb: f32, rgb: vec3<f32>, diameter: f32) {
    let open = phys_view.shutter.x;
    let close = phys_view.shutter.y;
    let t0 = max(ta, open);
    let t1 = min(tb, close);
    if (t1 <= t0) {
        return;
    }
    var p0 = pa;
    var p1 = pb;
    let h = tb - ta;
    if (h > 1e-9) {
        let d = pb - pa;
        p0 = d * ((t0 - ta) / h) + pa;
        p1 = d * ((t1 - ta) / h) + pa;
    }
    let span = max(close - open, 1e-9);
    let sum = (rgb.x + rgb.y) + rgb.z;
    if (!phys_finite(sum) || !phys_finite(diameter) || sum <= 1e-6) {
        return;
    }
    let slot = atomicAdd(&phys_light[phys_tail() + 8u], 1u);
    if (slot < phys_view.jobs.z) {
        phys_jobs[slot] = PhysJob(p0.x, p0.y, p0.z, p1.x, p1.y, p1.z, (t0 - open) / span, (t1 - open) / span, rgb.x, rgb.y, rgb.z, diameter, t1 - t0, PHYS_SAMPLES);
    }
}

fn phys_trail_room(t: ptr<function, PhysTrail>, more: u32) -> bool {
    return (*t).laid + more <= u32(phys_view.shutter.z);
}

fn phys_trail_cut(t: ptr<function, PhysTrail>) {
    if ((*t).open) {
        let k = 1.0 / (*t).hsum;
        phys_path((*t).a, (*t).b, (*t).ta, (*t).tb, (*t).sum * k, (*t).dsum / (*t).hsum);
        (*t).open = false;
        (*t).laid = (*t).laid + 1u;
    }
}

fn phys_trail_joins(t: ptr<function, PhysTrail>, pb: vec3<f32>, h: f32, rgb: vec3<f32>, diameter: f32) -> bool {
    if (!phys_trail_room(t, 2u)) {
        return true;
    }
    let mean = (*t).sum * (1.0 / (*t).hsum);
    let tol = max(max(mean.x, mean.y), mean.z) * 0.04;
    let md = (*t).dsum / (*t).hsum;
    if (any(abs(rgb - mean) > vec3<f32>(tol)) || abs(diameter - md) > 0.04 * md) {
        return false;
    }
    if ((*t).s * length(pb - (*t).a) <= (*t).reach) {
        return true;
    }
    let run = (*t).tb - (*t).ta;
    let ahead = (*t).b + ((*t).b - (*t).a) * (h / max(run, 1e-9));
    return (*t).s * length(pb - ahead) * (run + h) <= 4.0 * h * max(PHYS_BEND, (*t).reach * 0.2);
}

fn phys_trail_step(t: ptr<function, PhysTrail>, pa: vec3<f32>, pb: vec3<f32>, ta: f32, h: f32, rgb: vec3<f32>, diameter: f32) {
    let tb = ta + h;
    let sound = phys_finite(rgb.x + rgb.y + rgb.z) && phys_finite(diameter);
    if (!sound || min(tb, phys_view.shutter.y) <= max(ta, phys_view.shutter.x)) {
        phys_trail_cut(t);
        return;
    }
    if ((*t).open && !phys_trail_joins(t, pb, h, rgb, diameter)) {
        phys_trail_cut(t);
    }
    if (!(*t).open) {
        let z = max(phys_dot(pa - phys_view.pos0.xyz, phys_view.fwd0.xyz), 0.001);
        let s = phys_view.lens.x / z;
        let r = max(max(phys_view.light.y, (diameter * 0.5) * s), ((phys_view.light.x * 0.5) * abs(z - phys_view.lens.w)) / z);
        *t = PhysTrail(true, pa, pa, ta, ta, vec3<f32>(0.0), 0.0, 0.0, s, select(r * 0.5, 0.0, r < 2.0), (*t).laid);
    }
    (*t).tb = tb;
    (*t).sum = h * rgb + (*t).sum;
    (*t).dsum = h * diameter + (*t).dsum;
    (*t).hsum = h + (*t).hsum;
    (*t).b = pb;
}

fn phys_tile_count() -> u32 {
    return phys_view.size.w;
}

fn phys_tiles_at(level: u32) -> vec2<u32> {
    return vec2<u32>(
        (phys_level_dim(phys_view.size.x, level) + PHYS_TILE - 1u) / PHYS_TILE,
        (phys_level_dim(phys_view.size.y, level) + PHYS_TILE - 1u) / PHYS_TILE,
    );
}

fn phys_tile_base(level: u32) -> u32 {
    var off = 0u;
    for (var k = 0u; k < level; k = k + 1u) {
        let t = phys_tiles_at(k);
        off = off + t.x * t.y;
    }
    return off;
}

fn phys_batch_count() -> u32 {
    if (phys_view.jobs.y > 0u) {
        return phys_view.jobs.y;
    }
    return min(atomicLoad(&phys_light[phys_tail() + 8u]), phys_view.jobs.z);
}

fn phys_queue_held() -> bool {
    return phys_view.jobs.y == 0u && atomicLoad(&phys_light[phys_tail() + 8u]) <= u32(phys_view.shutter.w);
}

fn phys_args_set(at: u32, groups: u32) {
    phys_args[at] = min(groups, 65535u);
    phys_args[at + 1u] = (groups + 65534u) / 65535u;
    phys_args[at + 2u] = 1u;
}

@compute @workgroup_size(1)
fn phys_lay_args() {
    let jobs = select((phys_batch_count() + PHYS_LANES - 1u) / PHYS_LANES, 0u, phys_queue_held());
    let binned = atomicLoad(&phys_bins[0]) != 0u;
    let spilt = atomicLoad(&phys_bins[1]) != 0u;
    phys_args_set(0u, jobs);
    phys_args_set(3u, select(0u, jobs, binned && !spilt));
    phys_args_set(6u, select(0u, phys_tile_count(), binned && !spilt));
    phys_args_set(9u, select(0u, jobs, spilt));
}

@compute @workgroup_size(1)
fn phys_lay_done() {
    if (!phys_queue_held()) {
        atomicStore(&phys_light[phys_tail() + 8u], 0u);
    }
}

fn phys_job(index: u32) -> PhysJob {
    return phys_jobs[phys_view.jobs.x + index];
}

fn phys_counts() -> u32 {
    return PHYS_BINS_HEAD;
}

fn phys_offsets() -> u32 {
    return PHYS_BINS_HEAD + phys_tile_count();
}

fn phys_cursors() -> u32 {
    return PHYS_BINS_HEAD + 2u * phys_tile_count();
}

fn phys_scratch() -> u32 {
    return PHYS_BINS_HEAD + 3u * phys_tile_count();
}

fn phys_pairs() -> u32 {
    return phys_scratch() + 3u * phys_view.jobs.w;
}

fn phys_near(span: PhysSpan, tx: u32, ty: u32) -> bool {
    let grow = span.reach + 1.0;
    var lo = 0.0;
    var hi = 1.0;
    for (var axis = 0; axis < 2; axis = axis + 1) {
        let a = span.a[axis];
        let d = span.ab[axis];
        let edge0 = f32(select(tx, ty, axis == 1) * PHYS_TILE) - grow;
        let edge1 = edge0 + f32(PHYS_TILE) + grow * 2.0;
        if (abs(d) < 1e-6) {
            if (a < edge0 || a > edge1) {
                return false;
            }
        } else {
            let t0 = (edge0 - a) / d;
            let t1 = (edge1 - a) / d;
            lo = max(lo, min(t0, t1));
            hi = min(hi, max(t0, t1));
        }
    }
    return lo <= hi;
}

fn phys_index(wg: vec3<u32>, groups: vec3<u32>, lane: u32) -> u32 {
    return (wg.y * groups.x + wg.x) * PHYS_LANES + lane;
}

@compute @workgroup_size(64)
fn phys_bin_count(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let index = phys_index(wg, groups, lane);
    if (index >= phys_batch_count()) {
        return;
    }
    let at = phys_scratch() + index * 3u;
    atomicStore(&phys_bins[at + 1u], 0u);
    let span = phys_span(phys_job(index));
    if (span.n == 0u) {
        return;
    }
    var least = select(select(PHYS_TILE_WORK, PHYS_TILE_WORK_SMEAR, span.swept == 2u), PHYS_TILE_WORK_STILL, span.n == 1u);
    if (!phys_plain(span.b)) {
        least = select(PHYS_TILE_WORK_SHAPED, 1e30, span.rl < 3.0);
    }
    if (span.work < least) {
        phys_lay_span(span);
        return;
    }
    let lw = i32(phys_level_dim(phys_view.size.x, span.level));
    let lh = i32(phys_level_dim(phys_view.size.y, span.level));
    let b = span.a + span.ab;
    let x0 = max(i32(floor(min(span.a.x, b.x) - span.reach)) - 1, 0);
    let x1 = min(i32(floor(max(span.a.x, b.x) + span.reach)) + 1, lw - 1);
    let y0 = max(i32(floor(min(span.a.y, b.y) - span.reach)) - 1, 0);
    let y1 = min(i32(floor(max(span.a.y, b.y) + span.reach)) + 1, lh - 1);
    if (x0 > x1 || y0 > y1) {
        return;
    }
    let tx0 = u32(x0) / PHYS_TILE;
    let ty0 = u32(y0) / PHYS_TILE;
    let bw = u32(x1) / PHYS_TILE - tx0 + 1u;
    let bh = u32(y1) / PHYS_TILE - ty0 + 1u;
    var mask = 0xFFFFFFFFu;
    if (bw * bh <= PHYS_MASK_TILES) {
        mask = 0u;
        for (var j = 0u; j < bw * bh; j = j + 1u) {
            let tx = tx0 + j % bw;
            let ty = ty0 + j / bw;
            if (phys_near(span, tx, ty)) {
                mask = mask | (1u << j);
            }
        }
    }
    let tiles = phys_tiles_at(span.level);
    let base = phys_tile_base(span.level);
    var m = 0u;
    for (var j = 0u; j < bw * bh; j = j + 1u) {
        if (bw * bh > PHYS_MASK_TILES || (mask & (1u << j)) != 0u) {
            let tile = base + (ty0 + j / bw) * tiles.x + tx0 + j % bw;
            atomicAdd(&phys_bins[phys_counts() + tile], 1u);
            m = m + 1u;
        }
    }
    if (m == 0u) {
        return;
    }
    atomicStore(&phys_bins[at], span.level | (tx0 << 4u) | (ty0 << 17u));
    atomicStore(&phys_bins[at + 1u], bw | (bh << 16u));
    atomicStore(&phys_bins[at + 2u], mask);
}

@compute @workgroup_size(256)
fn phys_bin_scan(@builtin(local_invocation_index) lane: u32) {
    let bins = phys_tile_count();
    let per = (bins + 255u) / 256u;
    let start = min(lane * per, bins);
    let stop = min(start + per, bins);
    var own = 0u;
    for (var i = start; i < stop; i = i + 1u) {
        own = own + atomicLoad(&phys_bins[phys_counts() + i]);
    }
    phys_scan[lane] = own;
    workgroupBarrier();
    for (var d = 1u; d < 256u; d = d * 2u) {
        var v = 0u;
        if (lane >= d) {
            v = phys_scan[lane - d];
        }
        workgroupBarrier();
        phys_scan[lane] = phys_scan[lane] + v;
        workgroupBarrier();
    }
    var run = phys_scan[lane] - own;
    for (var i = start; i < stop; i = i + 1u) {
        atomicStore(&phys_bins[phys_offsets() + i], run);
        run = run + atomicLoad(&phys_bins[phys_counts() + i]);
    }
    if (lane == 255u) {
        atomicStore(&phys_bins[0], phys_scan[255]);
        atomicStore(&phys_bins[1], select(0u, 1u, phys_scan[255] > PHYS_PAIRS_PER_JOB * phys_view.jobs.w));
    }
}

@compute @workgroup_size(64)
fn phys_bin_place(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let index = phys_index(wg, groups, lane);
    if (index >= phys_batch_count() || atomicLoad(&phys_bins[1]) != 0u) {
        return;
    }
    let at = phys_scratch() + index * 3u;
    let dims = atomicLoad(&phys_bins[at + 1u]);
    if (dims == 0u) {
        return;
    }
    let head = atomicLoad(&phys_bins[at]);
    let mask = atomicLoad(&phys_bins[at + 2u]);
    let level = head & 7u;
    let tx0 = (head >> 4u) & 8191u;
    let ty0 = head >> 17u;
    let bw = dims & 65535u;
    let bh = dims >> 16u;
    let tiles = phys_tiles_at(level);
    let base = phys_tile_base(level);
    for (var j = 0u; j < bw * bh; j = j + 1u) {
        if (bw * bh > PHYS_MASK_TILES || (mask & (1u << j)) != 0u) {
            let bin = base + (ty0 + j / bw) * tiles.x + tx0 + j % bw;
            let slot = atomicAdd(&phys_bins[phys_cursors() + bin], 1u);
            atomicStore(&phys_bins[phys_pairs() + atomicLoad(&phys_bins[phys_offsets() + bin]) + slot], index);
        }
    }
}

fn phys_tile_range(span: PhysSpan, box: vec4<i32>) -> vec2<i32> {
    let k = span.reach;
    var lo = 0.0;
    var hi = 1.0;
    for (var axis = 0; axis < 2; axis = axis + 1) {
        let a = span.a[axis];
        let d = span.ab[axis];
        let edge0 = f32(box[axis]) - k - 1.0;
        let edge1 = f32(box[axis + 2]) + k + 2.0;
        if (abs(d) < 1e-6) {
            if (a < edge0 || a > edge1) {
                return vec2<i32>(1, 0);
            }
        } else {
            let t0 = (edge0 - a) / d;
            let t1 = (edge1 - a) / d;
            lo = max(lo, min(t0, t1));
            hi = min(hi, max(t0, t1));
        }
    }
    if (lo > hi) {
        return vec2<i32>(1, 0);
    }
    let n = f32(span.n);
    return vec2<i32>(max(i32(floor(lo * n - 0.5)), 0), min(i32(ceil(hi * n - 0.5)), i32(span.n) - 1));
}

fn phys_tile_samples(span: PhysSpan, box: vec4<i32>, first: u32, lanes: u32) {
    let range = phys_tile_range(span, box);
    if (range.x > range.y) {
        return;
    }
    let m = u32(range.y - range.x + 1);
    var per = 1u;
    if (lanes > 1u) {
        while (2u * per * m < lanes + 1u && per < lanes) {
            per = per * 2u;
        }
    }
    let plain = phys_plain(span.b);
    for (var i = u32(range.x) + first / per; i <= u32(range.y); i = i + lanes / per) {
        let t = (f32(i) + 0.5) / f32(span.n);
        let p = span.ab * t + span.a;
        if (!plain) {
            phys_tile_iris(span.level, p.x, p.y, span.rl, span.rgb, span.soft != 0u, span.b, span.za + t * span.dz, box, first % per, per);
            continue;
        }
        phys_tile_point(span.level, p.x, p.y, span.rl, span.rgb, span.soft != 0u, span.za + t * span.dz, box, first % per, per);
    }
}

@compute @workgroup_size(64)
fn phys_tile(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let tile = wg.y * groups.x + wg.x;
    if (tile >= phys_tile_count()) {
        return;
    }
    if (lane == 0u) {
        var head = vec4<u32>(0u);
        if (atomicLoad(&phys_bins[1]) == 0u) {
            head = vec4<u32>(atomicLoad(&phys_bins[phys_counts() + tile]), atomicLoad(&phys_bins[phys_offsets() + tile]), 0u, 0u);
        }
        phys_tile_head = head;
    }
    let head = workgroupUniformLoad(&phys_tile_head);
    if (head.x == 0u) {
        return;
    }
    var level = 0u;
    var local = tile;
    for (var l = 0u; l < PHYS_LEVELS; l = l + 1u) {
        let t = phys_tiles_at(l);
        if (local < t.x * t.y) {
            level = l;
            break;
        }
        local = local - t.x * t.y;
    }
    let tiles = phys_tiles_at(level);
    let lw = i32(phys_level_dim(phys_view.size.x, level));
    let lh = i32(phys_level_dim(phys_view.size.y, level));
    let x0 = i32((local % tiles.x) * PHYS_TILE);
    let y0 = i32((local / tiles.x) * PHYS_TILE);
    let box = vec4<i32>(x0, y0, min(x0 + i32(PHYS_TILE) - 1, lw - 1), min(y0 + i32(PHYS_TILE) - 1, lh - 1));
    for (var i = lane; i < PHYS_TILE_WORDS; i = i + PHYS_LANES) {
        atomicStore(&phys_tile_sum[i], 0u);
    }
    workgroupBarrier();
    let pairs = phys_pairs() + head.y;
    for (var first = 0u; first < head.x; first = first + PHYS_LANES) {
        var mine = PhysSpan();
        if (first + lane < head.x) {
            mine = phys_span(phys_job(atomicLoad(&phys_bins[pairs + first + lane])));
        }
        phys_tile_spans[lane] = mine;
        workgroupBarrier();
        for (var j = 0u; j < min(PHYS_LANES, head.x - first); j = j + 1u) {
            let span = phys_tile_spans[j];
            if (span.n == 0u) {
                continue;
            }
            if (span.swept != 0u) {
                for (var p = lane; p < PHYS_TILE * PHYS_TILE; p = p + PHYS_LANES) {
                    let px = box.x + i32(p % PHYS_TILE);
                    let py = box.y + i32(p / PHYS_TILE);
                    if (px <= box.z && py <= box.w) {
                        let w = phys_swept_weight(span, px, py);
                        if (w > 0.0) {
                            let z = phys_swept_z(span, px, py);
                            phys_tile_add(p, span.rgb * w * phys_hide(span.level, px, py, z, span.rl), z, span.level, px, py);
                        }
                    }
                }
            } else {
                phys_tile_samples(span, box, lane, PHYS_LANES);
            }
        }
        workgroupBarrier();
    }
    let base = phys_level_base(level);
    var lit = false;
    for (var p = lane; p < PHYS_TILE * PHYS_TILE; p = p + PHYS_LANES) {
        let px = box.x + i32(p % PHYS_TILE);
        let py = box.y + i32(p / PHYS_TILE);
        if (px > box.z || py > box.w) {
            continue;
        }
        let g = base + (u32(py) * u32(lw) + u32(px)) * PHYS_LIGHT_WORDS;
        for (var c = 0u; c < PHYS_LIGHT_WORDS; c = c + 2u) {
            let lo = atomicLoad(&phys_tile_sum[p * PHYS_LIGHT_WORDS + c]);
            let hi = atomicLoad(&phys_tile_sum[p * PHYS_LIGHT_WORDS + c + 1u]);
            if ((lo | hi) != 0u) {
                phys_add_limbs(g + c, vec2<u32>(lo, hi));
                lit = true;
            }
        }
    }
    if (lit && level > 0u) {
        atomicMax(&phys_light[phys_tail() + level], 1u);
    }
}

@compute @workgroup_size(64)
fn phys_lay_direct(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let index = phys_index(wg, groups, lane);
    if (index >= phys_batch_count() || atomicLoad(&phys_bins[1]) == 0u) {
        return;
    }
    if (atomicLoad(&phys_bins[phys_scratch() + index * 3u + 1u]) == 0u) {
        return;
    }
    let span = phys_span(phys_job(index));
    if (span.n != 0u) {
        phys_lay_span(span);
    }
}

struct PhysStreak {
    line: vec4<f32>,
    light: vec4<f32>,
    more: vec4<f32>,
}

const PHYS_SHEET: u32 = 64u;

var<workgroup> phys_sheet_box: array<u32, 64>;
var<workgroup> phys_sheet: array<PhysStreak, 64>;

fn phys_sheet_put(j: u32, span: PhysSpan, box: vec4<i32>) {
    phys_sheet_box[j] = 0u;
    if (span.n == 0u) {
        return;
    }
    let end = span.a + span.ab;
    let lo = max(vec2<i32>(floor(min(span.a, end) - span.reach)), box.xy);
    let hi = min(vec2<i32>(floor(max(span.a, end) + span.reach)), box.zw);
    if (any(lo > hi)) {
        return;
    }
    let size = vec2<u32>(hi - lo + 1);
    let start = vec2<u32>(lo - box.xy);
    phys_sheet_box[j] = start.x | (start.y << 8u) | (size.x << 16u) | (size.y << 24u);
    var light = span.rgb;
    if (span.n == 1u) {
        let p = span.ab * 0.5 + span.a;
        light = phys_round(span.level, p.x, p.y, span.rl, span.rgb, span.soft != 0u).rgb;
    }
    phys_sheet[j] = PhysStreak(vec4<f32>(span.a, span.ab), vec4<f32>(light, span.rl), vec4<f32>(span.za, span.dz, f32(span.n), f32(span.swept + 4u * span.soft)));
}

@compute @workgroup_size(256)
fn phys_tile_round(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let tile = wg.y * groups.x + wg.x;
    if (tile >= phys_tile_count()) {
        return;
    }
    if (lane == 0u) {
        phys_tile_head = vec4<u32>(atomicLoad(&phys_bins[phys_counts() + tile]), atomicLoad(&phys_bins[phys_offsets() + tile]), 0u, 0u);
    }
    let head = workgroupUniformLoad(&phys_tile_head);
    if (head.x == 0u) {
        return;
    }
    var level = 0u;
    var local = tile;
    for (var l = 0u; l < PHYS_LEVELS; l = l + 1u) {
        let t = phys_tiles_at(l);
        if (local < t.x * t.y) {
            level = l;
            break;
        }
        local = local - t.x * t.y;
    }
    let tiles = phys_tiles_at(level);
    let lw = i32(phys_level_dim(phys_view.size.x, level));
    let lh = i32(phys_level_dim(phys_view.size.y, level));
    let corner = vec2<i32>(i32(local % tiles.x), i32(local / tiles.x)) * i32(PHYS_TILE);
    let box = vec4<i32>(corner, min(corner + i32(PHYS_TILE) - 1, vec2<i32>(lw, lh) - 1));
    let own = vec2<u32>((lane & 7u) | ((lane >> 2u) & 8u), ((lane >> 3u) & 3u) | ((lane >> 4u) & 12u));
    let at = corner + vec2<i32>(own);
    let deep = phys_flag(1u);
    let pairs = phys_pairs() + head.y;
    var lo = vec4<u32>(0u);
    var hi = vec4<u32>(0u);
    for (var first = 0u; first < head.x; first = first + PHYS_SHEET) {
        let count = min(PHYS_SHEET, head.x - first);
        if (lane < count) {
            phys_sheet_put(lane, phys_span(phys_job(atomicLoad(&phys_bins[pairs + first + lane]))), box);
        }
        workgroupBarrier();
        for (var j = 0u; j < count; j = j + 1u) {
            let edge = phys_sheet_box[j];
            let inside = own - vec2<u32>(edge & 255u, (edge >> 8u) & 255u) < vec2<u32>((edge >> 16u) & 255u, edge >> 24u);
            if (!all(inside)) {
                continue;
            }
            let line = phys_sheet[j].line;
            let light = phys_sheet[j].light;
            let more = phys_sheet[j].more;
            let soft = more.w >= 4.0;
            var span = PhysSpan();
            span.a = line.xy;
            span.ab = line.zw;
            span.rl = light.w;
            span.level = level;
            span.swept = u32(more.w) & 3u;
            span.n = u32(more.z);
            var w = 0.0;
            var z = more.x;
            if (span.swept != 0u) {
                w = phys_swept_weight(span, at.x, at.y);
                if (deep || phys_flag(2u)) {
                    span.za = z;
                    span.dz = more.y;
                    z = phys_swept_z(span, at.x, at.y);
                }
            } else if (span.n == 1u) {
                let p = line.zw * 0.5 + line.xy;
                z = z + 0.5 * more.y;
                w = phys_dot_weight(level, p, light.w, soft, at);
            } else {
                for (var i = 0u; i < span.n; i = i + 1u) {
                    let t = (f32(i) + 0.5) / f32(span.n);
                    let p = line.zw * t + line.xy;
                    let k = phys_footprint(light.w, soft);
                    if (all(abs(vec2<f32>(at) + 0.5 - p) <= vec2<f32>(f32(k) + 1.0))) {
                        let pt = phys_round(level, p.x, p.y, light.w, vec3<f32>(1.0), soft);
                        w = w + phys_dot_weight(level, p, light.w, soft, at) * pt.rgb.x;
                    }
                }
                z = z + 0.5 * more.y;
            }
            if (w <= 0.0) {
                continue;
            }
            let c = light.xyz * w * phys_hide(level, at.x, at.y, z, light.w);
            let r = phys_fixed_or_none(c.x);
            let g = phys_fixed_or_none(c.y);
            let b = phys_fixed_or_none(c.z);
            var d = vec2<u32>(0u);
            if (deep) {
                d = phys_fixed_or_none(z * phys_lum(c));
            }
            let low = vec4<u32>(r.x, g.x, b.x, d.x);
            hi = hi + vec4<u32>(r.y, g.y, b.y, d.y) + select(vec4<u32>(0u), vec4<u32>(1u), lo > ~low);
            lo = lo + low;
        }
        workgroupBarrier();
    }
    if (any(at > box.zw) || all((lo | hi) == vec4<u32>(0u))) {
        return;
    }
    let to = phys_level_base(level) + (u32(at.y) * u32(lw) + u32(at.x)) * PHYS_LIGHT_WORDS;
    phys_add_limbs(to, vec2<u32>(lo.x, hi.x));
    phys_add_limbs(to + 2u, vec2<u32>(lo.y, hi.y));
    phys_add_limbs(to + 4u, vec2<u32>(lo.z, hi.z));
    if (deep) {
        phys_add_limbs(phys_depth_word(to), vec2<u32>(lo.w, hi.w));
    }
    if (level > 0u) {
        atomicMax(&phys_light[phys_tail() + level], 1u);
    }
}

fn phys_dot_weight(level: u32, p: vec2<f32>, r: f32, soft: bool, at: vec2<i32>) -> f32 {
    let q = vec2<f32>(at) + 0.5 - p;
    let k = phys_footprint(r, soft);
    if (any(abs(at - vec2<i32>(floor(p))) > vec2<i32>(k))) {
        return 0.0;
    }
    var w = 0.0;
    if (r < 1.5 || soft) {
        let sigma = max(r * 0.7, 0.35);
        w = exp2(dot(q, q) / (sigma * (sigma + sigma)) * -1.44269502);
    } else {
        let edge = max(phys_edge(level, r), phys_feather(r));
        w = clamp((r + edge - length(q)) * 0.5 / edge, 0.0, 1.0);
    }
    return select(0.0, w, w >= 0.001);
}
