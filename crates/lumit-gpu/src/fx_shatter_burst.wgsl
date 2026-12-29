struct Params {
    centre: vec2<f32>,
    disperse: f32,
    start_radius: f32,
    size: f32,
    density: f32,
    planes: u32,
    speed: f32,
    spread: f32,
    gap: f32,
    stretch: f32,
    turns: f32,
    thickness: f32,
    edge_width: f32,
    body: f32,
    shine: f32,
    colour: vec4<f32>,
    colour_2: vec4<f32>,
    edge: vec4<f32>,
    light: vec4<f32>,
    refraction: f32,
    fade_from: f32,
    seed: u32,
    composite: u32,
    mix_amt: f32,
    jagged: f32,
    hollow: f32,
    highlight: f32,
    highlight_width: f32,
    bevel: f32,
    bevel_inset: f32,
    clarity: f32,
    reflection: f32,
    variation: f32,
    tilt_range: f32,
    spin_turns: f32,
    facets: f32,
    heat: f32,
    textured: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;

const TAU: f32 = 6.28318530718;
const MAX_ZOOM_LOG: f32 = 20.0;
const EASE_IN: f32 = 0.15;
const TEXTURE_GLINT: f32 = 0.25;

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn plane_key(k: u32) -> u32 {
    return pcg(p.seed ^ (k * 0x9E3779B9u));
}

fn cell_key(g: vec2<i32>, plane: u32) -> u32 {
    return pcg(pcg(plane ^ bitcast<u32>(g.x)) ^ bitcast<u32>(g.y));
}

fn rnd(key: u32, n: u32) -> f32 {
    return f32(pcg(key ^ n) >> 8u) / 16777216.0;
}

fn site(g: vec2<i32>, key: u32) -> vec2<f32> {
    return vec2<f32>(f32(g.x) + 0.1 + 0.8 * rnd(key, 0u), f32(g.y) + 0.1 + 0.8 * rnd(key, 1u));
}

fn away(x: vec2<f32>, g: vec2<i32>) -> f32 {
    let off = max(abs(x - vec2<f32>(g) - vec2<f32>(0.5)) - vec2<f32>(0.41), vec2<f32>(0.0));
    return off.x * off.x + off.y * off.y;
}

const RINGS = array<vec2<i32>, 24>(
    vec2<i32>(0, -1), vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, 1),
    vec2<i32>(-1, -1), vec2<i32>(1, -1), vec2<i32>(-1, 1), vec2<i32>(1, 1),
    vec2<i32>(0, -2), vec2<i32>(-2, 0), vec2<i32>(2, 0), vec2<i32>(0, 2),
    vec2<i32>(-1, -2), vec2<i32>(1, -2), vec2<i32>(-2, -1), vec2<i32>(2, -1),
    vec2<i32>(-2, 1), vec2<i32>(2, 1), vec2<i32>(-1, 2), vec2<i32>(1, 2),
    vec2<i32>(-2, -2), vec2<i32>(2, -2), vec2<i32>(-2, 2), vec2<i32>(2, 2),
);

fn inside(x: vec2<f32>, s: vec2<f32>, g: vec2<i32>, plane: u32) -> vec3<f32> {
    var rings = RINGS;
    var e = 1e9;
    var out = vec2<f32>(1.0, 0.0);
    let r = length(x - s);
    for (var i = 0; i < 24; i++) {
        let c = g + rings[i];
        let far = r + 2.0 * max(e, 0.0);
        if (away(x, c) > far * far) {
            continue;
        }
        let n = site(c, cell_key(c, plane));
        let d = n - s;
        let l = sqrt(d.x * d.x + d.y * d.y);
        let m = (s + n) * 0.5 - x;
        let here = (m.x * d.x + m.y * d.y) / l;
        if (here < e) {
            e = here;
            out = d / l;
        }
    }
    return vec3<f32>(e, out);
}

struct Cell {
    s: vec2<f32>,
    g: vec2<i32>,
    key: u32,
};

fn nearest(q: vec2<f32>, plane: u32) -> Cell {
    var rings = RINGS;
    let gq = vec2<i32>(i32(floor(q.x)), i32(floor(q.y)));
    var cell: Cell;
    cell.g = gq;
    cell.key = cell_key(gq, plane);
    cell.s = site(gq, cell.key);
    var best = (cell.s.x - q.x) * (cell.s.x - q.x) + (cell.s.y - q.y) * (cell.s.y - q.y);
    for (var i = 0; i < 8; i++) {
        let c = gq + rings[i];
        if (away(q, c) > best) {
            continue;
        }
        let key = cell_key(c, plane);
        let si = site(c, key);
        let d = (si.x - q.x) * (si.x - q.x) + (si.y - q.y) * (si.y - q.y);
        if (d < best) {
            best = d;
            cell.s = si;
            cell.g = c;
            cell.key = key;
        }
    }
    return cell;
}

fn may_fly(at: vec2<f32>) -> bool {
    let reach = length(at);
    return (reach - 1.3) * p.size <= p.start_radius && (reach + 1.3) * p.size >= p.hollow * p.start_radius;
}

fn flies(at: vec2<f32>, key: u32) -> bool {
    let home = at * p.size;
    let reach = sqrt(home.x * home.x + home.y * home.y);
    return reach <= p.start_radius && reach >= p.hollow * p.start_radius && rnd(key, 5u) < p.density;
}

fn hole_at(pos: vec2<f32>) -> f32 {
    var hole = 0.0;
    let plane = plane_key(0u);
    for (var i = 0u; i < 4u; i++) {
        let off = vec2<f32>(f32(i % 2u), f32(i / 2u)) * 0.5 - vec2<f32>(0.25);
        let cell = nearest((pos + off - p.centre) / p.size, plane);
        if (flies(cell.s, cell.key)) {
            hole += 0.25;
        }
    }
    return hole;
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn sgn(x: f32) -> f32 {
    return select(1.0, -1.0, x < 0.0);
}

fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let c = clamp(vec2<i32>(x, y), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    let outside = x < 0 || y < 0 || x >= size.x || y >= size.y;
    return select(textureLoad(src, c, 0), vec4<f32>(0.0), outside);
}

fn behind(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    let top = tap(x0i, y0i, size) * (1.0 - tx) + tap(x0i + 1, y0i, size) * tx;
    let bottom = tap(x0i, y0i + 1, size) * (1.0 - tx) + tap(x0i + 1, y0i + 1, size) * tx;
    return top * (1.0 - ty) + bottom * ty;
}

fn warm(v: f32) -> vec3<f32> {
    let t = clamp(v, 0.0, 1.0);
    return p.colour.rgb + (p.colour_2.rgb - p.colour.rgb) * t;
}

fn to_ray(rel: vec2<f32>, r: vec2<f32>, c: f32) -> f32 {
    if (rel.x * r.x + rel.y * r.y < 0.0) {
        return sqrt(rel.x * rel.x + rel.y * rel.y);
    }
    return abs(c);
}

struct Hit {
    rgb: vec3<f32>,
    a: f32,
};

fn test_at(d: vec2<f32>, s: vec2<f32>, g: vec2<i32>, key: u32, plane: u32, a: vec2<f32>, b: vec2<f32>, stretch: f32, sq: f32, shrink: f32, ease: f32) -> vec3<f32> {
    let da = (d.x * a.x + d.y * a.y) / stretch;
    let db = (d.x * b.x + d.y * b.y) / sq;
    let x = vec2<f32>(s.x + (a.x * da + b.x * db) / shrink, s.y + (a.y * da + b.y * db) / shrink);
    let cut_a = TAU * rnd(key, 7u);
    let cut_n = vec2<f32>(cos(cut_a), sin(cut_a));
    let cut_at = (rnd(key, 8u) - 0.5) * 0.4 + (1.0 - p.jagged * ease) * 2.0;
    let cut = cut_at - ((x.x - s.x) * cut_n.x + (x.y - s.y) * cut_n.y);
    var hit = inside(x, s, g, plane);
    if (cut < hit.x) {
        hit = vec3<f32>(cut, cut_n);
    }
    let na = (hit.y * a.x + hit.z * a.y) / stretch;
    let nb = (hit.y * b.x + hit.z * b.y) / sq;
    let ns = vec2<f32>(a.x * na + b.x * nb, a.y * na + b.y * nb);
    let nl = max(sqrt(ns.x * ns.x + ns.y * ns.y), 1e-6);
    return vec3<f32>(hit.x * (shrink * min(sq, 1.0)), ns / nl);
}

fn layer(pos: vec2<f32>, plane: u32, z: f32, size2: vec2<i32>) -> Hit {
    var none: Hit;
    none.rgb = vec3<f32>(0.0);
    none.a = 0.0;
    let size = p.size;
    let textured = p.textured != 0u;
    let k = select(plane, 0u, textured);
    var ease = 1.0;
    if (textured) {
        ease = sstep(0.0, EASE_IN, p.disperse);
    }
    let kf = f32(k);
    let off = vec2<f32>(kf * 37.0, kf * 11.0);
    let q = vec2<f32>((pos.x - p.centre.x) / (z * size) + off.x, (pos.y - p.centre.y) / (z * size) + off.y);
    if (!may_fly(q - off)) {
        return none;
    }
    let plane_root = plane_key(k);
    let cell = nearest(q, plane_root);
    let s = cell.s;
    let g = cell.g;
    let key = cell.key;
    if (!flies(s - off, key) || (textured && u32(rnd(key, 18u) * f32(p.planes)) != plane)) {
        return none;
    }
    let r0 = rnd(key, 2u);
    let r1 = rnd(key, 3u);
    let r2 = rnd(key, 4u);
    let r3 = rnd(key, 9u);
    let spun = r0 + p.spin_turns * (1.0 + p.variation * (2.0 * r3 - 1.0));
    let ax = TAU * (spun - floor(spun));
    let a = vec2<f32>(cos(ax), sin(ax));
    let b = vec2<f32>(-a.y, a.x);
    let turn = r1 + p.turns * (1.0 + p.variation * (2.0 * r2 - 1.0));
    let full = TAU * (turn - floor(turn));
    var th = full;
    if (p.tilt_range < 3.14159265359 - 1e-4) {
        th = p.tilt_range * sin(full);
    }
    let tilt = 1.0 + (cos(th) - 1.0) * ease;
    let st = sin(th) * ease;
    let stretch = 1.0 - p.stretch * r2 * ease;
    let sq = max(abs(tilt) * stretch, 0.04);
    let shrink = max(1.0 - p.gap * ease, 0.05);
    let d = q - s;
    let face_hit = test_at(d, s, g, key, plane_root, a, b, stretch, sq, shrink, ease);
    let face = face_hit.x;
    let px_per = z * size;
    let soft = sstep(0.0, 1.0, face * px_per);
    var cover = 0.0;
    if (face > 0.0) {
        cover = soft + (1.0 - soft) * (1.0 - ease);
    }
    let back = sgn(tilt) * st * p.thickness / px_per;
    var side = 0.0;
    if (cover < 1.0 && back != 0.0) {
        side = test_at(vec2<f32>(d.x + b.x * back, d.y + b.y * back), s, g, key, plane_root, a, b, stretch, sq, shrink, ease).x;
    }
    if (face <= 0.0 && side <= 0.0) {
        return none;
    }
    let nn = vec3<f32>(b.x * st, b.y * st, abs(tilt));
    let nl = sqrt(nn.x * nn.x + nn.y * nn.y + nn.z * nn.z);
    let n0 = nn / nl;
    let l = p.light.xyz;
    let nd0 = n0.x * l.x + n0.y * l.y + n0.z * l.z;
    let diffuse0 = max(nd0, 0.0);
    let mixr = rnd(key, 6u);
    let side_cover = sstep(0.0, 1.0, side * px_per);
    let fda = (d.x * a.x + d.y * a.y) / stretch;
    let fdb = (d.x * b.x + d.y * b.y) / sq;
    var tex = vec4<f32>(0.0);
    if (textured) {
        let from_cell = s - off + (a * fda + b * fdb) / shrink;
        let at = p.centre + from_cell * size;
        tex = behind(at.x, at.y, size2);
    }
    let tint = warm(mixr);
    var wall: Hit;
    if (textured) {
        wall.rgb = tex.rgb * 0.35 * (0.4 + diffuse0) * side_cover;
        wall.a = tex.a * side_cover;
    } else {
        wall.rgb = tint * 0.35 * (0.4 + diffuse0) * side_cover;
        wall.a = side_cover * max(p.body, 0.6);
    }
    var h: Hit;
    if (face > 0.0) {
        let rel = vec2<f32>(
            (a.x * fda + b.x * fdb) / shrink - (rnd(key, 10u) - 0.5) * 0.3,
            (a.y * fda + b.y * fdb) / shrink - (rnd(key, 11u) - 0.5) * 0.3,
        );
        let f0 = TAU * rnd(key, 12u);
        let f1 = f0 + TAU * (0.28 + 0.1 * rnd(key, 13u));
        let f2 = f0 + TAU * (0.62 + 0.1 * rnd(key, 14u));
        let r0 = vec2<f32>(cos(f0), sin(f0));
        let r1 = vec2<f32>(cos(f1), sin(f1));
        let r2 = vec2<f32>(cos(f2), sin(f2));
        let c0 = r0.x * rel.y - r0.y * rel.x;
        let c1 = r1.x * rel.y - r1.y * rel.x;
        let c2 = r2.x * rel.y - r2.y * rel.x;
        var mid = 0.5 * (f2 + f0 + TAU);
        var pick = 17u;
        if (c0 >= 0.0 && c1 < 0.0) {
            mid = 0.5 * (f0 + f1);
            pick = 15u;
        } else if (c1 >= 0.0 && c2 < 0.0) {
            mid = 0.5 * (f1 + f2);
            pick = 16u;
        }
        let tip = p.facets * (0.3 + 0.5 * rnd(key, pick)) * ease;
        let fw = vec2<f32>(cos(mid), sin(mid));
        let fnn = vec3<f32>(n0.x + tip * fw.x, n0.y + tip * fw.y, n0.z);
        let fl = sqrt(fnn.x * fnn.x + fnn.y * fnn.y + fnn.z * fnn.z);
        let n = fnn / fl;
        let ridge_d = min(min(to_ray(rel, r0, c0), to_ray(rel, r1, c1)), to_ray(rel, r2, c2)) * (shrink * min(sq, 1.0)) * px_per;
        let nd = n.x * l.x + n.y * l.y + n.z * l.z;
        let diffuse = max(nd, 0.0);
        let rz = 2.0 * nd * n.z - l.z;
        let flash = pow(max(rz, 0.0), 16.0);
        let fresnel = max(1.0 - n.z, 0.0);
        let rw = ridge_d / (0.035 * size);
        let ridge = min(p.facets, 1.0) * 0.6 * exp(-(rw * rw)) * (0.3 + 0.7 * diffuse);
        let toward = sgn(b.x * l.x + b.y * l.y);
        let across = clamp(0.5 + (d.x * b.x + d.y * b.y) / max(0.5 * sq, 0.05) * 0.5 * toward, 0.0, 1.0);
        let body = warm(across * (0.3 + 0.7 * diffuse) + 0.3 * (mixr - 0.5));
        let lit = 0.35 + 0.75 * diffuse;
        let under = behind(pos.x + n.x * p.refraction, pos.y + n.y * p.refraction, size2);
        let ll = max(sqrt(l.x * l.x + l.y * l.y), 1e-6);
        let facing = clamp((face_hit.y * l.x + face_hit.z * l.y) / ll, 0.0, 1.0);
        let rim = (1.0 - sstep(0.0, max(p.edge_width, 0.01), face * px_per)) * (0.2 + 0.8 * facing);
        let bright = 1.0 + p.shine * (0.5 + diffuse);
        let inset = face * px_per - p.bevel_inset;
        let bevel_w = 0.023 * size + 0.15 * p.bevel_inset;
        let bevel = p.bevel * exp(-(inset / bevel_w) * (inset / bevel_w)) * (0.35 + 0.65 * (1.0 - facing)) * (0.4 + 0.6 * diffuse);
        let du = (fda - 0.6 * st) / p.highlight_width;
        let sweep = p.highlight * exp(-(du * du));
        let deep = clamp(face * px_per / (4.0 * p.edge_width + 0.3 * size), 0.0, 1.0);
        let body_a = p.body * (1.0 - p.clarity * deep);
        let bent = vec3<f32>(n.x + 0.35 * (fda * a.x + fdb * b.x), n.y + 0.35 * (fda * a.y + fdb * b.y), n.z);
        let bl = sqrt(bent.x * bent.x + bent.y * bent.y + bent.z * bent.z);
        let nc = bent / bl;
        let rv = vec3<f32>(2.0 * nc.z * nc.x, 2.0 * nc.z * nc.y, 2.0 * nc.z * nc.z - 1.0);
        let key = sstep(0.8, 0.86, rv.x * l.x + rv.y * l.y + rv.z * l.z);
        let top = 0.6 * sstep(0.55, 0.62, -rv.y);
        let horizon = 0.12 * (1.0 - abs(rv.y));
        let refl = p.reflection * (key + top + horizon) * (0.15 + 0.85 * fresnel * fresnel);
        let shine_c = (0.5 * p.edge.rgb + vec3<f32>(0.6)) * (1.0 - p.heat) + p.edge.rgb * p.heat;
        let light_on = p.edge.rgb * (fresnel * 0.08 + flash) * p.shine + p.edge.rgb * (sweep + bevel + ridge) * bright + shine_c * refl;
        var rgb: vec3<f32>;
        var alpha: f32;
        if (textured) {
            let flat_lit = max(1.0 + 0.75 * (diffuse - l.z), 0.0);
            let glint = TEXTURE_GLINT * ease;
            let c0 = tex.rgb * flat_lit + light_on * tex.a * glint;
            rgb = (c0 + (p.edge.rgb * bright * tex.a - c0) * rim * glint) * cover;
            alpha = tex.a * cover;
        } else {
            let lights = max(max(max(max(rim, flash), max(min(sweep, 1.0), min(bevel, 1.0))), min(refl, 1.0)), min(ridge, 1.0));
            alpha = (body_a + (1.0 - body_a) * lights) * cover;
            let glass = body * lit + under.rgb * 0.2 + light_on;
            let col = glass + (p.edge.rgb * bright - glass) * rim;
            let g2 = col.y + p.heat * 0.5 * max(col.x - 1.0, 0.0);
            let b2 = col.z + p.heat * 0.5 * max(g2 - 1.0, 0.0);
            rgb = vec3<f32>(col.x, g2, b2) * alpha;
        }
        let under_face = 1.0 - cover;
        h.rgb = rgb + wall.rgb * under_face;
        h.a = alpha + wall.a * under_face;
    } else {
        h = wall;
    }
    return h;
}

@compute @workgroup_size(8, 8)
fn shatter_burst(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size2 = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size2.x || xy.y >= size2.y) {
        return;
    }
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    var out = vec4<f32>(0.0);
    let fade = 1.0 - sstep(p.fade_from, 1.0, p.disperse);
    let last = f32(max(p.planes, 2u) - 1u);
    for (var k = 0u; k < p.planes; k++) {
        let rate = 1.0 + p.spread * f32(k) / last;
        let z = exp(min(p.disperse * p.speed * rate, MAX_ZOOM_LOG));
        let h = layer(pos, k, z, size2);
        let a = h.a * fade;
        out = vec4<f32>(h.rgb * fade + out.rgb * (1.0 - a), a + out.a * (1.0 - a));
    }
    let o = textureLoad(src, xy, 0);
    var kept = 1.0;
    if (p.textured != 0u) {
        kept = 1.0 - hole_at(pos);
    }
    let under = select(0.0, kept * (1.0 - out.a), p.composite != 0u);
    let res = out + o * under;
    textureStore(dst, xy, o + (res - o) * p.mix_amt);
}
