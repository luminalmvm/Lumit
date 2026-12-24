// Lens flare (docs/08-EFFECTS.md §3.27, docs/impl/lens-flare.md). The
// compute entry points of the per-frame ghost pipeline:
//   probe: a coarse spray over the whole pupil for every ghost and light,
//          recording which part of the pupil carries light onto the picture.
//          From a soft light each ray starts at its own point of the light.
//   slide: how a soft light's part of the pupil moves as the light point
//          does, and where to look again.
//   look:  the second spray for a soft light, along that slide.
//   aim:   turns what was found into the ghost's pupil window and ray count.
//   trace: one thread per ray of the window, carrying eight spectral
//          throughputs through the prescription to the sensor, and for a
//          soft light how its landing moves across the light.
// The CPU twin is lumit_core::fx::lens_flare (window.rs and trace.rs). The
// deposit in fx_lens_flare_deposit.wgsl reads the landings directly.

struct Surface {
    radius_mm: f32,     // 0 = flat
    z_mm: f32,          // vertex z (front vertex at 0, +z toward sensor)
    semi_ap_mm: f32,    // clear semi-aperture (the stop's scales by fstop)
    cauchy_a: f32,      // medium AFTER this surface (1.0 = air)
    cauchy_b: f32,
    coating_layers: f32,
    is_stop: f32,
    _pad: f32,
};

// One (path × wavelength) combo: the bounce surfaces, the wavelength the
// GEOMETRY is traced at, and the band's index into `band_subs` — the
// radiometric sub-samples the energy is carried at.
//
// `bounce_c`/`bounce_d` are the third and fourth bounces of a four-bounce
// path; `NO_BOUNCE` in `bounce_c` marks the two-bounce ghosts that
// were all this struct carried before, and they walk exactly the phases they
// always did. The two fields took two of the padding slots, so the layout
// mirrors lumit-gpu's `GpuCombo` at the size it always had.
//
// `ring_fresnel` is this ghost's own Fresnel number, which sets how fine the
// diffraction fringes on its rim are; 0 leaves the plain analytic polygon. It
// took the struct's last padding slot, so the layout is again unchanged.
struct Combo {
    bounce_a: u32,
    bounce_b: u32,
    lambda_nm: f32,
    barrel: f32,
    band: u32,
    bounce_c: u32,
    bounce_d: u32,
    ring_fresnel: f32,
};

const NO_BOUNCE: u32 = 0xffffffffu;

// One radiometric sub-sample of a band: where in the baked
// reflectance table its wavelength sits, and its RGB weight, already
// multiplied by the exposure gain and Ghost intensity. Eight per band,
// at `band * 8 + k`.
struct BandSub {
    lambda_idx: u32,
    r: f32,
    g: f32,
    b: f32,
};

// One traced corner: raster position (flare-buffer px), the GEOMETRIC weight
// (housing feather × iris mask; weight < 0 = dead) and the band-integrated
// energy the ray carries. The two are separate — the throughput is spectral
// and the weight is not — where one scalar once carried both.
//
// `room` and `iris` are how far inside its housing and its iris the ray
// passed, both in fractions of the housing, for the deposit to draw the edge
// from. A soft light's ghost has one more record a ray, from `rims` on, that
// all its bands share ([`write_lean`]).
struct Ray {
    pos_x: f32,
    pos_y: f32,
    weight: f32,
    room: f32,
    r: f32,
    g: f32,
    b: f32,
    iris: f32,
};

struct Window {
    u0: f32,
    v0: f32,
    du: f32,
    dv: f32,
    side: u32,
    cell_area_px: f32,
    // The grid is split into this many blocks each way, one for each cell of
    // the light (lumit_core `PupilWindow`).
    cells_x: u32,
    cells_y: u32,
    shear: vec4<f32>,
};

struct TraceParams {
    surface_count: u32,
    combo_count: u32,
    grid: u32,          // pupil corners per axis
    combo_offset: u32,  // first combo of this batch
    coating: f32,       // 0..1 Coating dial
    aspect: f32,        // frame h/w for the light direction
    focal_mm: f32,
    screen_transform: f32, // flare-buffer px per sensor mm
    raster_w: f32,
    raster_h: f32,
    light_count: u32,
    sensor_shift_mm: f32,
    pupil_mm: f32,         // spray radius, already × the f-stop scale
    start_z_mm: f32,
    sensor_z_mm: f32,
    stop_scale: f32,       // scales the stop surface's semi-aperture
    cell_area_px: f32,     // launch cell area in flare-buffer px²
    ray_stride: u32,       // rays per slot — THIS batch's grid²
    pupil_side: u32,
    blades: u32,
    rot_rad: f32,
    roundness: f32,        // effective (wide-open blended)
    softness: f32,
    light_offset: u32,     // first light of this chunk
    bands: u32,
    windows: u32,
    probe_side: u32,
    target_px: f32,
    barrel_side: u32,
    rims: u32,
    pad1: u32,
    pad2: u32,
};

@group(0) @binding(0) var<storage, read> surfaces: array<Surface>;
@group(0) @binding(1) var<storage, read> combos: array<Combo>;
@group(0) @binding(2) var<storage, read_write> rays: array<Ray>;
@group(0) @binding(3) var<storage, read_write> found: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read_write> windows: array<Window>;
@group(0) @binding(5) var<uniform> tp: TraceParams;
@group(0) @binding(6) var<storage, read> lights: array<Light>;
// The baked reflectance at the frame's own sub-samples, two vec4 a band:
// [surface][direction 0=fwd,1=rev][cos][band], then the pupil table.
@group(0) @binding(7) var<storage, read> reflectance: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read> band_subs: array<BandSub>;

// The light direction for a source at raster fraction (px, py) — the exact
// WGSL twin of lumit_core's `light_direction` (sensor y up, so the y
// fraction flips sign; half the 36 mm sensor width is 18; z toward the
// sensor is positive).
fn dir_of(px: f32, py: f32) -> vec3<f32> {
    let half_w = 18.0;
    let x = (px * 2.0 - 1.0) * half_w;
    let y = -(py * 2.0 - 1.0) * tp.aspect * half_w;
    return normalize(vec3<f32>(-x, -y, tp.focal_mm));
}

// How a ray's place and direction move as one number moves: a point of the
// light, or a point of the pupil (lumit_core `Lean`).
struct Lean {
    pos: vec3<f32>,
    dir: vec3<f32>,
};

const STRAIGHT: u32 = 0u;
const REFLECT: u32 = 1u;
const REFRACT: u32 = 2u;

fn lean_of_light(d: vec3<f32>, by: vec2<f32>) -> vec3<f32> {
    let v = vec3<f32>(-by.x, by.y * tp.aspect, 0.0) * 36.0;
    return (v - d * dot(d, v)) * (d.z / tp.focal_mm);
}

fn lean_to(l: Lean, t: f32, dir: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let p = l.pos + t * l.dir;
    return p - dir * (dot(p, n) / dot(dir, n));
}

fn lean_reflect(l: Lean, dir: vec3<f32>, n: vec3<f32>, turn: vec3<f32>) -> vec3<f32> {
    let c = dot(dir, n);
    let dc = dot(l.dir, n) + dot(dir, turn);
    return l.dir - 2.0 * (c * turn + dc * n);
}

fn lean_past(
    l: Lean,
    t: f32,
    dir: vec3<f32>,
    n: vec3<f32>,
    curve: f32,
    bend: u32,
    o: f32,
) -> Lean {
    var out: Lean;
    out.pos = lean_to(l, t, dir, n);
    out.dir = l.dir;
    let turn = out.pos * curve;
    if (bend == REFLECT) {
        out.dir = lean_reflect(l, dir, n, turn);
    } else if (bend == REFRACT) {
        let c = -dot(dir, n);
        let dc = -(dot(l.dir, n) + dot(dir, turn));
        let root = sqrt(max(1.0 - o * o * (1.0 - c * c), 1e-6));
        let dk = o * dc - o * o * c * dc / root;
        out.dir = o * l.dir + dk * n + (o * c - root) * turn;
    }
    return out;
}

fn lean_land(l: Lean, pos: vec3<f32>, dir: vec3<f32>) -> vec2<f32> {
    let t = (tp.sensor_z_mm + tp.sensor_shift_mm - pos.z) / dir.z;
    let p = l.pos + t * l.dir;
    let land = (p.xy - dir.xy * (p.z / dir.z)) * vec2<f32>(1.0, -1.0) * tp.screen_transform;
    if (all(abs(land) < vec2<f32>(1e9))) {
        return land;
    }
    return vec2<f32>(0.0);
}

fn slid(shear: vec4<f32>, at: vec2<f32>) -> vec2<f32> {
    return shear.xy * at.x + shear.zw * at.y;
}

fn cauchy_ior(a: f32, b: f32, lambda_nm: f32) -> f32 {
    let um = lambda_nm * 1e-3;
    return a + b / (um * um);
}

fn pupil_room(u: f32, v: f32) -> f32 {
    let r = sqrt(u * u + v * v);
    let blades = f32(clamp(tp.blades, 3u, 16u));
    let tau = 6.283185307179586;
    let sector = tau / blades;
    let apothem = cos(3.141592653589793 / blades);
    let angle = atan2(v, u) - tp.rot_rad;
    var a = angle % sector;
    if (a < 0.0) {
        a = a + sector;
    }
    let poly_bound = apothem / cos(a - sector * 0.5);
    let bound = poly_bound + (1.0 - poly_bound) * clamp(tp.roundness, 0.0, 1.0);
    let soft = max(clamp(tp.softness, 0.0, 1.0) * bound, 1e-4);
    return (bound - r) / soft;
}

fn pupil_mask(u: f32, v: f32) -> f32 {
    let t = clamp(pupil_room(u, v), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// Ghost-edge diffraction — the op-for-op twins of
// lumit_core's `fresnel_cs`, `knife_edge_intensity` and `ghost_mask`.
//
// A ghost's rim is not a clean cut: light bends round the blade and lays down
// fine fringes just inside it. At the Fresnel numbers real ghosts have — the
// hundreds to tens of thousands, see `ghost_fresnel_number` — that is a
// straight-edge problem, so it is a closed form of ONE number (the
// perpendicular distance to the blade) rather than a propagated aperture
// image. The interior of a ghost is therefore flat by construction.

// Fresnel integrals C(v), S(v) in the pi/2 convention, by the standard
// auxiliary-function rational approximation. Odd in v, so one evaluation
// serves both sides of the edge.
fn fresnel_cs(v: f32) -> vec2<f32> {
    let x = abs(v);
    let f = (1.0 + 0.926 * x) / (2.0 + 1.792 * x + 3.104 * x * x);
    let g = 1.0 / (2.0 + 4.142 * x + 3.492 * x * x + 6.670 * x * x * x);
    // x^2 mod 4 before the sine — see lumit_core's `fresnel_cs`. Deep inside a
    // ghost the unreduced phase runs to tens of thousands of radians, which a
    // GPU sine is not required to handle and measurably does not.
    let t = x * x;
    let arg = 1.5707963267948966 * (t - 4.0 * floor(t * 0.25));
    let sc = vec2<f32>(cos(arg), sin(arg));
    let cc = 0.5 + f * sc.y - g * sc.x;
    let ss = 0.5 - f * sc.x - g * sc.y;
    if (v < 0.0) {
        return vec2<f32>(-cc, -ss);
    }
    return vec2<f32>(cc, ss);
}

// The knife-edge intensity: 1 deep inside, 1/4 on the geometric edge, a first
// fringe of about 1.37 just inside it, decaying to 0 outside.
fn knife_edge_intensity(v: f32) -> f32 {
    let cs = fresnel_cs(v) + vec2<f32>(0.5, 0.5);
    return 0.5 * dot(cs, cs);
}

// Where the fringes fade into their own average, in v units — pinned against
// lumit_core's RING_WASH by test.
const RING_WASH_LO: f32 = 0.5;
const RING_WASH_HI: f32 = 2.0;

// The iris mask one ray sees, with this ghost's edge diffraction on it.
// `blur` is the ray grid's step in pupil units: fringes finer than that
// cannot be drawn, only aliased, so they cross over to their average — which
// is the plain iris edge.
fn ghost_mask(u: f32, v: f32, fresnel: f32, blur: f32) -> f32 {
    let analytic = pupil_mask(u, v);
    if (fresnel <= 0.0) {
        return analytic;
    }
    let r = sqrt(u * u + v * v);
    let blades = f32(clamp(tp.blades, 3u, 16u));
    let tau = 6.283185307179586;
    let sector = tau / blades;
    let apothem = cos(3.141592653589793 / blades);
    let angle = atan2(v, u) - tp.rot_rad;
    var a = angle % sector;
    if (a < 0.0) {
        a = a + sector;
    }
    // The radial bound `pupil_mask` uses, and the cosine that turns a radial
    // gap into the perpendicular distance to the blade.
    let cos_a = cos(a - sector * 0.5);
    let poly_bound = apothem / cos_a;
    let roundness = clamp(tp.roundness, 0.0, 1.0);
    let bound = poly_bound + (1.0 - poly_bound) * roundness;
    let cos_fac = cos_a + (1.0 - cos_a) * roundness;
    let scale = sqrt(2.0 * fresnel);
    let ringed = knife_edge_intensity((bound - r) * cos_fac * scale);
    let soft = max(clamp(tp.softness, 0.0, 1.0) * bound, 1e-4);
    let blur_v = max(max(blur, 0.0), soft) * scale;
    let t = clamp((blur_v - RING_WASH_LO) / (RING_WASH_HI - RING_WASH_LO), 0.0, 1.0);
    let wash = t * t * (3.0 - 2.0 * t);
    return ringed + (analytic - ringed) * wash;
}

// Unpolarised Fresnel by incidence cosine (lumit_core `fresnel_cos`).
fn fresnel_cos(cos_i_in: f32, n1: f32, n2: f32) -> f32 {
    let cos_i = abs(cos_i_in);
    let eta = n1 / n2;
    let sin2_t = eta * eta * (1.0 - cos_i * cos_i);
    if (sin2_t >= 1.0) {
        return 1.0;
    }
    let cos_t = sqrt(1.0 - sin2_t);
    let rs = (n1 * cos_i - n2 * cos_t) / (n1 * cos_i + n2 * cos_t);
    let rp = (n2 * cos_i - n1 * cos_t) / (n2 * cos_i + n1 * cos_t);
    return 0.5 * (rs * rs + rp * rp);
}

// Grid of the baked reflectance table — must equal lumit_core's
// `REFL_LAMBDA_BINS` / `REFL_COS_BINS`, which a test pins.
const REFL_LAMBDA_BINS: u32 = 69u;
const REFL_COS_BINS: u32 = 16u;
const PUPIL_REACH: f32 = 1.1;

fn table_at(i: u32) -> f32 {
    return reflectance[i >> 2u][i & 3u];
}

fn pupil_at(u: f32, v: f32) -> f32 {
    let n = tp.pupil_side;
    let last = f32(n - 1u);
    let fx = (u / PUPIL_REACH * 0.5 + 0.5) * last;
    let fy = (v / PUPIL_REACH * 0.5 + 0.5) * last;
    if (!(fx >= 0.0 && fy >= 0.0 && fx <= last && fy <= last)) {
        return 0.0;
    }
    let x0 = min(u32(fx), n - 2u);
    let y0 = min(u32(fy), n - 2u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let i = tp.surface_count * 2u * REFL_COS_BINS * tp.bands * 8u + y0 * n + x0;
    let a = table_at(i) + (table_at(i + 1u) - table_at(i)) * tx;
    let b = table_at(i + n) + (table_at(i + n + 1u) - table_at(i + n)) * tx;
    return a + (b - a) * ty;
}

const SPECTRAL_SUB: u32 = 8u;

// Ray–surface intersection (lumit_core `intersect`): flat plane at
// the vertex z, else ray–sphere picking the intersection closest to the
// vertex. A ray that MISSES the sphere (or finds it behind) continues
// VIRTUALLY through the vertex plane instead of dying — physically the
// mount absorbs it, so the caller forces its weight to zero, but killing it
// also killed every grid cell touching it and a ghost bounded by misses
// wore its pupil grid as a staircase. ok=false only for degenerate rays.
struct Isect {
    pos: vec3<f32>,
    normal: vec3<f32>,
    curve: f32,
    t: f32,
    ok: bool,
    missed: bool,
};

fn plane_hit(pos: vec3<f32>, dir: vec3<f32>, z_mm: f32, missed: bool) -> Isect {
    var out: Isect;
    out.ok = false;
    out.missed = missed;
    let t = (z_mm - pos.z) / dir.z;
    if (!(t > 1e-6)) {
        return out;
    }
    out.pos = pos + dir * t;
    out.normal = vec3<f32>(0.0, 0.0, select(1.0, -1.0, dir.z > 0.0));
    out.curve = 0.0;
    out.t = t;
    out.ok = true;
    return out;
}

fn intersect(pos: vec3<f32>, dir: vec3<f32>, radius: f32, z_mm: f32) -> Isect {
    var out: Isect;
    out.ok = false;
    out.missed = false;
    if (abs(dir.z) < 1e-12) {
        return out;
    }
    if (abs(radius) < 1e-6) {
        return plane_hit(pos, dir, z_mm, false);
    }
    let centre = vec3<f32>(0.0, 0.0, z_mm + radius);
    let oc = pos - centre;
    let a = dot(dir, dir);
    let b = 2.0 * dot(oc, dir);
    let c = dot(oc, oc) - radius * radius;
    let disc = b * b - 4.0 * a * c;
    var t = -1.0;
    if (disc >= 0.0) {
        let sd = sqrt(disc);
        let inv2a = 0.5 / a;
        let t1 = (-b - sd) * inv2a;
        let t2 = (-b + sd) * inv2a;
        if (t1 > 1e-6 && t2 > 1e-6) {
            let z1 = pos.z + t1 * dir.z;
            let z2 = pos.z + t2 * dir.z;
            t = select(t2, t1, abs(z1 - z_mm) < abs(z2 - z_mm));
        } else if (t1 > 1e-6) {
            t = t1;
        } else if (t2 > 1e-6) {
            t = t2;
        }
    }
    if (t <= 0.0) {
        return plane_hit(pos, dir, z_mm, true);
    }
    let hit = pos + dir * t;
    var n = (hit - centre) / abs(radius);
    out.curve = 1.0 / abs(radius);
    if (dot(n, dir) > 0.0) {
        n = -n;
        out.curve = -out.curve;
    }
    out.pos = hit;
    out.normal = n;
    out.t = t;
    out.ok = true;
    return out;
}

fn refract_dir(dir: vec3<f32>, n: vec3<f32>, o: f32) -> vec4<f32> {
    // xyz = direction, w = 1 live / 0 dead (TIR or degenerate).
    let cos_i = -dot(dir, n);
    let sin2_t = o * o * (1.0 - cos_i * cos_i);
    if (sin2_t >= 1.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let k = o * cos_i - sqrt(1.0 - sin2_t);
    let v = dir * o + n * k;
    let sq = dot(v, v);
    if (!(sq > 1e-18)) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    return vec4<f32>(normalize(v), 1.0);
}

fn reflect_dir(dir: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return normalize(dir - n * (2.0 * dot(dir, n)));
}

struct Thru {
    lo: vec4<f32>,
    hi: vec4<f32>,
};

fn surface_event(
    thru: Thru,
    band: u32,
    surf: u32,
    reverse: u32,
    cos_i: f32,
    plain: f32,
    is_reflection: bool,
) -> Thru {
    let mix_amt = select(clamp(tp.coating, 0.0, 1.0), 1.0, surfaces[surf].coating_layers < -0.5);
    let c = clamp(cos_i, 0.0, 1.0) * f32(REFL_COS_BINS) - 0.5;
    let j0 = min(u32(max(floor(c), 0.0)), REFL_COS_BINS - 1u);
    let j1 = min(j0 + 1u, REFL_COS_BINS - 1u);
    let f = clamp(c - f32(j0), 0.0, 1.0);
    let row = (surf * 2u + reverse) * REFL_COS_BINS;
    let at0 = ((row + j0) * tp.bands + band) * 2u;
    let at1 = ((row + j1) * tp.bands + band) * 2u;
    let lo = mix(reflectance[at0], reflectance[at1], f);
    let hi = mix(reflectance[at0 + 1u], reflectance[at1 + 1u], f);
    let p = vec4<f32>(plain);
    let rl = clamp(p + (lo - p) * mix_amt, vec4<f32>(0.0), vec4<f32>(1.0));
    let rh = clamp(p + (hi - p) * mix_amt, vec4<f32>(0.0), vec4<f32>(1.0));
    var out: Thru;
    if (is_reflection) {
        out.lo = thru.lo * rl;
        out.hi = thru.hi * rh;
    } else {
        out.lo = thru.lo * (vec4<f32>(1.0) - rl);
        out.hi = thru.hi * (vec4<f32>(1.0) - rh);
    }
    return out;
}

const GONE: f32 = 1.05;
const BENT_BACK: f32 = 1.5;

fn semi_of(s: Surface) -> f32 {
    if (s.is_stop > 0.5) {
        return s.semi_ap_mm * tp.stop_scale;
    }
    return s.semi_ap_mm;
}

fn clear_radius(s: Surface) -> f32 {
    let r = max(semi_of(s), 1e-6);
    if (abs(s.radius_mm) >= 1e-6) {
        return max(min(r, abs(s.radius_mm)), 1e-6);
    }
    return r;
}

// A ray and what it carries: the leans across the light, the lean across the
// pupil the second look asks for, the light left in it, and the fullest
// aperture it has passed with how that moves along each lean of the light.
struct Walk {
    pos: vec3<f32>,
    dir: vec3<f32>,
    across: Lean,
    down: Lean,
    pupil: Lean,
    thru: Thru,
    rrel2: f32,
    near: vec2<f32>,
    ok: bool,
};

struct Errand {
    lit: bool,
    leans: bool,
    pupil: bool,
    direct: bool,
    limit: f32,
};

fn walk(combo: Combo, begin: Walk, why: Errand) -> Walk {
    var w = begin;
    w.thru.lo = vec4<f32>(1.0);
    w.thru.hi = vec4<f32>(1.0);
    w.rrel2 = 0.0;
    w.near = vec2<f32>(0.0);
    w.ok = false;
    let turns = vec4<u32>(combo.bounce_a, combo.bounce_b, combo.bounce_c, combo.bounce_d);
    let four = turns.z != NO_BOUNCE;
    if (turns.x >= turns.y || turns.y >= tp.surface_count) {
        return w;
    }
    if (four && (turns.z >= tp.surface_count || turns.z <= turns.x || turns.w >= turns.z)) {
        return w;
    }
    let lambda = combo.lambda_nm;
    var current = 1.0;
    var idx = 0u;
    var leg = 0u;
    var next_turn = turns.y;
    let steps = tp.surface_count * 5u;
    for (var n = 0u; n < steps; n = n + 1u) {
        let back = (leg & 1u) == 1u;
        let s = surfaces[idx];
        let hit = intersect(w.pos, w.dir, s.radius_mm, s.z_mm);
        if (!hit.ok) {
            return w;
        }
        w.pos = hit.pos;
        let semi_r = clear_radius(s);
        let full = max(
            dot(w.pos.xy, w.pos.xy) / (semi_r * semi_r),
            select(0.0, GONE, hit.missed),
        );
        let nearest = full > w.rrel2;
        w.rrel2 = max(w.rrel2, full);
        if ((why.direct && hit.missed) || (!why.lit && w.rrel2 >= why.limit)) {
            return w;
        }
        let after = cauchy_ior(s.cauchy_a, s.cauchy_b, lambda);
        var n2 = after;
        if (back) {
            n2 = 1.0;
            if (idx > 0u) {
                let before = surfaces[idx - 1u];
                n2 = cauchy_ior(before.cauchy_a, before.cauchy_b, lambda);
            }
        }
        let turn = idx == next_turn;
        if (why.lit) {
            let cos_i = abs(dot(hit.normal, w.dir));
            let plain = fresnel_cos(cos_i, current, n2);
            w.thru = surface_event(w.thru, combo.band, idx, u32(back), cos_i, plain, turn);
        }
        let was = w.dir;
        let o = current / n2;
        var bend = REFLECT;
        if (turn) {
            w.dir = reflect_dir(w.dir, hit.normal);
            if (back) {
                current = after;
            }
            leg = leg + 1u;
            next_turn = NO_BOUNCE;
            if (leg == 1u) {
                next_turn = turns.x;
            } else if (leg == 2u) {
                next_turn = turns.z;
            } else if (leg == 3u) {
                next_turn = turns.w;
            }
        } else {
            let refr = refract_dir(w.dir, hit.normal, o);
            if (refr.w < 0.5) {
                if (why.direct) {
                    return w;
                }
                w.rrel2 = max(w.rrel2, BENT_BACK);
                bend = STRAIGHT;
            } else {
                w.dir = refr.xyz;
                bend = REFRACT;
            }
            current = n2;
        }
        if (why.leans) {
            w.across = lean_past(w.across, hit.t, was, hit.normal, hit.curve, bend, o);
            w.down = lean_past(w.down, hit.t, was, hit.normal, hit.curve, bend, o);
            if (why.pupil) {
                w.pupil = lean_past(w.pupil, hit.t, was, hit.normal, hit.curve, bend, o);
            }
            if (nearest) {
                let k = w.pos.xy / (semi_r * semi_r);
                w.near = vec2<f32>(dot(k, w.across.pos.xy), dot(k, w.down.pos.xy));
            }
        }
        if ((leg & 1u) == 1u) {
            idx = idx - 1u;
        } else {
            idx = idx + 1u;
            if (idx >= tp.surface_count) {
                w.ok = true;
                return w;
            }
        }
    }
    return w;
}

fn landing(pos: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if (abs(dir.z) < 1e-12) {
        return vec3<f32>(0.0);
    }
    let t = (tp.sensor_z_mm + tp.sensor_shift_mm - pos.z) / dir.z;
    if (!(t > -1e-3)) {
        return vec3<f32>(0.0);
    }
    let land = pos + dir * t;
    let px = land.x * tp.screen_transform + tp.raster_w / 2.0;
    let py = tp.raster_h / 2.0 - land.y * tp.screen_transform;
    if (!(abs(px) < 1e9) || !(abs(py) < 1e9)) {
        return vec3<f32>(0.0);
    }
    return vec3<f32>(px, py, 1.0);
}

fn feather(rrel2: f32) -> f32 {
    let ft = clamp((1.0 - sqrt(rrel2)) / 0.05, 0.0, 1.0);
    return ft * ft * (3.0 - 2.0 * ft);
}

fn band_rgb(thru: Thru, band: u32) -> vec4<f32> {
    var rgb = vec3<f32>(0.0);
    for (var k = 0u; k < SPECTRAL_SUB; k = k + 1u) {
        var t = thru.lo[k & 3u];
        if (k > 3u) {
            t = thru.hi[k & 3u];
        }
        if (!(abs(t) < 3.4e38)) {
            return vec4<f32>(0.0);
        }
        let sub = band_subs[band * SPECTRAL_SUB + k];
        rgb = rgb + t * vec3<f32>(sub.r, sub.g, sub.b);
    }
    return vec4<f32>(rgb, 1.0);
}

fn window_of(light: u32, combo: u32) -> u32 {
    return (tp.light_offset + light) * tp.windows + (tp.combo_offset + combo) / tp.bands;
}

const FOUND_WORDS: u32 = 16u;
const LOOK_SIDE: u32 = 32u;
const NEAR_SCALE: f32 = 262144.0;
const REACH_SCALE: f32 = 16384.0;
const NEAR_FILL: f32 = 4.0;
const NEAR_SPREAD: f32 = 3.0;
const SOFT_GROW: f32 = 2.0;
const CELL_GAPS: f32 = 8.0;
const CELL_PX: f32 = 2.0;
const EDGE_RAYS: f32 = 1.0;

fn probe_at(idx: u32) -> vec2<f32> {
    let k = vec2<u32>(idx + 1u) * vec2<u32>(3242174889u, 2447445413u);
    return vec2<f32>(k) / 2147483648.0 - 1.0;
}

var<workgroup> held: array<atomic<u32>, FOUND_WORDS>;

fn hold_sum(k: u32, v: f32) {
    let q = i32(round(v));
    if (q != 0) {
        atomicAdd(&held[k], bitcast<u32>(q));
    }
}

fn hold_most(k: u32, v: u32) {
    atomicMax(&held[k], v);
}

// One write to the shared sums for each group of rays, not one for each ray.
fn hand_over(at: u32, k: u32, add: bool) {
    let v = atomicLoad(&held[k]);
    if (v == 0u) {
        return;
    }
    if (add) {
        atomicAdd(&found[at + k], v);
    } else {
        atomicMax(&found[at + k], v);
    }
}

fn found_signed(at: u32) -> f32 {
    return f32(bitcast<i32>(atomicLoad(&found[at])));
}

fn ray_from(u: vec2<f32>, dir: vec3<f32>) -> Walk {
    var w: Walk;
    w.pos = vec3<f32>(u * tp.pupil_mm, tp.start_z_mm);
    w.dir = dir;
    return w;
}

fn lean_across(w_in: Walk, shape: Shape, shear: vec4<f32>) -> Walk {
    var w = w_in;
    w.across.pos = vec3<f32>(shear.xy * tp.pupil_mm, 0.0);
    w.across.dir = lean_of_light(w.dir, vec2<f32>(shape.half.x, 0.0));
    w.down.pos = vec3<f32>(shear.zw * tp.pupil_mm, 0.0);
    w.down.dir = lean_of_light(w.dir, vec2<f32>(0.0, shape.half.y));
    return w;
}

@compute @workgroup_size(64)
fn probe(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    if (li < FOUND_WORDS) {
        atomicStore(&held[li], 0u);
    }
    workgroupBarrier();
    probe_ray(gid);
    workgroupBarrier();
    if (li < FOUND_WORDS && gid.z < tp.light_count) {
        let at = window_of(gid.z, gid.y * tp.bands) * FOUND_WORDS;
        hand_over(at, li, shape_of(tp.light_offset + gid.z).soft);
    }
}

fn probe_ray(gid: vec3<u32>) {
    let n = tp.probe_side;
    let first = gid.y * tp.bands;
    if (gid.x >= n * n || first >= tp.combo_count || gid.z >= tp.light_count) {
        return;
    }
    let light = lights[tp.light_offset + gid.z];
    let combo = combos[tp.combo_offset + first + tp.bands / 2u];
    if (light_dead(light) || combo.bounce_b >= tp.surface_count) {
        return;
    }
    let shape = shape_of(tp.light_offset + gid.z);
    let i = gid.x % n;
    let j = gid.x / n;
    let step = 2.0 / f32(n - 1u);
    let u = f32(i) * step - 1.0;
    let v = f32(j) * step - 1.0;
    let lim = 1.0 + step;
    if (u * u + v * v > lim * lim) {
        return;
    }
    var from_light = vec2<f32>(light.pos_x, light.pos_y);
    var why: Errand;
    why.direct = true;
    why.limit = 1.0;
    let s = probe_at(gid.x);
    if (shape.soft) {
        from_light = shape.mid + s * shape.half;
        why.limit = 4.0;
    }
    let w = walk(combo, ray_from(vec2<f32>(u, v), dir_of(from_light.x, from_light.y)), why);
    if (!w.ok) {
        return;
    }
    let land = landing(w.pos, w.dir);
    let size = vec2<f32>(tp.raster_w, tp.raster_h);
    if (shape.soft) {
        if (land.z < 0.5) {
            return;
        }
        let out = max(max(-land.xy, land.xy - size), vec2<f32>(0.0)) / (0.5 * length(size));
        let over = NEAR_FILL * max(sqrt(w.rrel2) - 1.0, 0.0);
        let near = 1.0 / (1.0 + dot(out, out) + over * over);
        let k = near * near * near * near * NEAR_SCALE;
        hold_sum(0u, k);
        hold_sum(1u, k * s.x);
        hold_sum(2u, k * s.y);
        hold_sum(3u, k * u);
        hold_sum(4u, k * v);
        hold_sum(5u, k * s.x * s.x);
        hold_sum(6u, k * s.x * s.y);
        hold_sum(7u, k * s.y * s.y);
        hold_sum(8u, k * s.x * u);
        hold_sum(9u, k * s.x * v);
        hold_sum(10u, k * s.y * u);
        hold_sum(11u, k * s.y * v);
        hold_sum(12u, k * u * u);
        hold_sum(13u, k * v * v);
        return;
    }
    let margin = 2.0 * tp.target_px;
    if (land.z < 0.5 || any(land.xy < vec2<f32>(-margin)) || any(land.xy > size + margin)) {
        return;
    }
    let px = vec2<u32>(clamp(land.xy, vec2<f32>(0.0), size));
    hold_most(0u, n - i);
    hold_most(1u, i + 1u);
    hold_most(2u, n - j);
    hold_most(3u, j + 1u);
    hold_most(4u, u32(tp.raster_w) + 1u - px.x);
    hold_most(5u, px.x + 1u);
    hold_most(6u, u32(tp.raster_h) + 1u - px.y);
    hold_most(7u, px.y + 1u);
}

// Between a soft light's two looks: what the first one's rays agree on, by
// how nearly each reached the picture (lumit_core `soft_window`).
@compute @workgroup_size(64)
fn slide(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= tp.windows * tp.light_count) {
        return;
    }
    let light = gid.x / tp.windows;
    if (light_dead(lights[light]) || !shape_of(light).soft) {
        return;
    }
    let at = gid.x * FOUND_WORDS;
    let all = found_signed(at);
    var w: Window;
    if (all > 0.0) {
        let s = vec2<f32>(found_signed(at + 1u), found_signed(at + 2u)) / all;
        let u = vec2<f32>(found_signed(at + 3u), found_signed(at + 4u)) / all;
        let xx = found_signed(at + 5u) / all - s.x * s.x + 1e-3;
        let xy = found_signed(at + 6u) / all - s.x * s.y;
        let yy = found_signed(at + 7u) / all - s.y * s.y + 1e-3;
        let a = vec2<f32>(found_signed(at + 8u), found_signed(at + 9u)) / all - s.x * u;
        let b = vec2<f32>(found_signed(at + 10u), found_signed(at + 11u)) / all - s.y * u;
        let det = xx * yy - xy * xy;
        w.shear = vec4<f32>(a * yy - b * xy, b * xx - a * xy) / det;
        let left = vec2<f32>(found_signed(at + 12u), found_signed(at + 13u)) / all - u * u
            - w.shear.xy * a - w.shear.zw * b;
        let last = f32(LOOK_SIDE - 1u);
        let spare = 4.0 / f32(tp.probe_side - 1u);
        let step = 2.0 * (NEAR_SPREAD * sqrt(max(left, vec2<f32>(0.0))) + spare) / last;
        let corner = u - slid(w.shear, s) - 0.5 * step * last;
        w.u0 = corner.x;
        w.v0 = corner.y;
        w.du = step.x;
        w.dv = step.y;
        w.side = 1u;
    }
    windows[gid.x] = w;
    for (var k = 0u; k < FOUND_WORDS; k = k + 1u) {
        atomicStore(&found[at + k], 0u);
    }
}

@compute @workgroup_size(64)
fn look(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    if (li < FOUND_WORDS) {
        atomicStore(&held[li], 0u);
    }
    workgroupBarrier();
    look_ray(gid);
    workgroupBarrier();
    if (li < FOUND_WORDS) {
        hand_over(window_of(gid.z, gid.y * tp.bands) * FOUND_WORDS, li, li >= 4u && li < 8u);
    }
}

fn look_ray(gid: vec3<u32>) {
    let n = LOOK_SIDE;
    let first = gid.y * tp.bands;
    if (gid.x >= n * n || first >= tp.combo_count || gid.z >= tp.light_count) {
        return;
    }
    let light = lights[tp.light_offset + gid.z];
    let combo = combos[tp.combo_offset + first + tp.bands / 2u];
    if (light_dead(light) || combo.bounce_b >= tp.surface_count) {
        return;
    }
    let shape = shape_of(tp.light_offset + gid.z);
    let win = windows[window_of(gid.z, first)];
    if (!shape.soft || win.side == 0u) {
        return;
    }
    let i = gid.x % n;
    let j = gid.x / n;
    let s = probe_at(tp.probe_side * tp.probe_side + gid.x);
    let u = vec2<f32>(win.u0, win.v0) + vec2<f32>(f32(i), f32(j)) * vec2<f32>(win.du, win.dv)
        + slid(win.shear, s);
    let lim = 1.0 + max(win.du, win.dv);
    if (dot(u, u) > lim * lim) {
        return;
    }
    let from_light = shape.mid + s * shape.half;
    var begin = lean_across(ray_from(u, dir_of(from_light.x, from_light.y)), shape, win.shear);
    begin.pupil.pos = vec3<f32>(tp.pupil_mm, 0.0, 0.0);
    var why: Errand;
    why.leans = true;
    why.pupil = true;
    why.direct = true;
    why.limit = 1.0;
    let w = walk(combo, begin, why);
    if (!w.ok) {
        return;
    }
    let land = landing(w.pos, w.dir);
    if (land.z < 0.5) {
        return;
    }
    hold_most(8u, n - i);
    hold_most(9u, i + 1u);
    hold_most(10u, n - j);
    hold_most(11u, j + 1u);
    let size = vec2<f32>(tp.raster_w, tp.raster_h);
    let margin = 2.0 * tp.target_px;
    if (any(land.xy < vec2<f32>(-margin)) || any(land.xy > size + margin)) {
        return;
    }
    hold_most(0u, n - i);
    hold_most(1u, i + 1u);
    hold_most(2u, n - j);
    hold_most(3u, j + 1u);
    hold_sum(4u, REACH_SCALE);
    hold_sum(5u, REACH_SCALE * log(max(length(lean_land(w.across, w.pos, w.dir)), 1e-3)));
    hold_sum(6u, REACH_SCALE * log(max(length(lean_land(w.down, w.pos, w.dir)), 1e-3)));
    hold_sum(7u, REACH_SCALE * log(max(length(lean_land(w.pupil, w.pos, w.dir)), 1e-3)));
}

fn least_side(cells: u32) -> u32 {
    return max((6u * cells + 15u) / 16u * 16u, 16u * min(cells, 2u));
}

fn cells_for(light: f32, pupil: f32, side: u32) -> u32 {
    let want = light * f32(side) / max(pupil, 1e-3);
    var n = 1u;
    for (var k = 0u; k < 4u; k = k + 1u) {
        let coarse = want > CELL_GAPS * f32(n * n) || 2.0 * light > pupil * f32(n);
        if (coarse && light > CELL_PX * f32(n) && least_side(2u * n) <= tp.grid) {
            n = n * 2u;
        }
    }
    return n;
}

fn window_low(at: u32) -> vec2<f32> {
    return f32(LOOK_SIDE)
        - vec2<f32>(f32(atomicLoad(&found[at])), f32(atomicLoad(&found[at + 2u])));
}

fn window_high(at: u32) -> vec2<f32> {
    return vec2<f32>(f32(atomicLoad(&found[at + 1u])), f32(atomicLoad(&found[at + 3u]))) - 1.0;
}

fn soft_window(at: u32, seen: Window) -> Window {
    var w: Window;
    let i1 = atomicLoad(&found[at + 1u]);
    if (seen.side == 0u || i1 == 0u) {
        return w;
    }
    let mm = tp.pupil_mm * tp.screen_transform;
    let step = vec2<f32>(seen.du, seen.dv);
    let corner = vec2<f32>(seen.u0, seen.v0);
    let lo = corner + (window_low(at) - 1.0) * step;
    let hi = corner + (window_high(at) + 1.0) * step;
    let open_lo = corner + (window_low(at + 8u) - 1.0) * step;
    let open_hi = corner + (window_high(at + 8u) + 1.0) * step;
    let wide = hi - lo;
    let all = found_signed(at + 4u);
    let light = 2.0 * exp(vec2<f32>(found_signed(at + 5u), found_signed(at + 6u)) / all);
    let pupil = exp(found_signed(at + 7u) / all) * max(wide.x, wide.y);
    let grow = sqrt(clamp(max(light.x, light.y) / tp.target_px, 1.0, SOFT_GROW * SOFT_GROW));
    let want = u32(clamp(pupil * grow / tp.target_px, 1.0, f32(tp.grid)));
    var side = clamp((want + 15u) / 16u * 16u, 16u, max(tp.grid, 16u));
    let cells = vec2<u32>(cells_for(light.x, pupil, side), cells_for(light.y, pupil, side));
    side = max(side, least_side(max(cells.x, cells.y)));
    let rays = vec2<f32>(f32(side)) / vec2<f32>(cells);
    let between = pupil / rays;
    let part = light / vec2<f32>(cells);
    let pad = EDGE_RAYS * sqrt(part * part + between * between) / between;
    let reach = (pad - EDGE_RAYS) * wide / max(rays - 2.0 * pad, 0.5 * rays);
    let first = max(lo - reach, open_lo);
    let gap = (min(hi + reach, open_hi) - first) / (rays - 2.0 * EDGE_RAYS);
    w.u0 = first.x - EDGE_RAYS * gap.x;
    w.v0 = first.y - EDGE_RAYS * gap.y;
    w.du = gap.x;
    w.dv = gap.y;
    w.side = side;
    w.cells_x = cells.x;
    w.cells_y = cells.y;
    w.shear = seen.shear;
    w.cell_area_px = w.du * w.dv * mm * mm;
    return w;
}

const BARREL_CELLS: u32 = 8u;

@compute @workgroup_size(64)
fn aim(@builtin(global_invocation_id) gid: vec3<u32>) {
    let total = tp.windows * tp.light_count;
    if (gid.x >= total) {
        return;
    }
    let combo = combos[(gid.x % tp.windows) * tp.bands];
    let light = gid.x / tp.windows;
    let soft = !light_dead(lights[light]) && shape_of(light).soft;
    let g1 = f32(tp.grid - 1u);
    let mm = tp.pupil_mm * tp.screen_transform;
    var w: Window;
    w.cells_x = 1u;
    w.cells_y = 1u;
    if (combo.bounce_b >= tp.surface_count) {
        var step = 2.0 / f32(max(tp.barrel_side, 2u) - 1u);
        w.u0 = -1.0 - 0.5 * step;
        if (soft) {
            w.cells_x = BARREL_CELLS;
            w.cells_y = BARREL_CELLS;
            step = 2.0 * f32(BARREL_CELLS) / f32(tp.barrel_side);
            w.u0 = -1.0;
        }
        w.v0 = w.u0;
        w.du = step;
        w.dv = step;
        w.side = tp.barrel_side;
        w.cell_area_px = step * step * mm * mm;
        windows[gid.x] = w;
        return;
    }
    let at = gid.x * FOUND_WORDS;
    if (soft) {
        windows[gid.x] = soft_window(at, windows[gid.x]);
        return;
    }
    let i1 = atomicLoad(&found[at + 1u]);
    if (i1 == 0u) {
        windows[gid.x] = w;
        return;
    }
    let n = tp.probe_side;
    let lo = vec2<f32>(f32(n - atomicLoad(&found[at])), f32(n - atomicLoad(&found[at + 2u])));
    let hi = vec2<f32>(f32(i1 - 1u), f32(atomicLoad(&found[at + 3u]) - 1u));
    let land_lo = vec2<f32>(
        tp.raster_w + 1.0 - f32(atomicLoad(&found[at + 4u])),
        tp.raster_h + 1.0 - f32(atomicLoad(&found[at + 6u])),
    );
    let land_hi = vec2<f32>(
        f32(atomicLoad(&found[at + 5u])) - 1.0,
        f32(atomicLoad(&found[at + 7u])) - 1.0,
    );
    let cells = hi - lo + vec2<f32>(2.0);
    let reach = max(land_hi.x - land_lo.x, land_hi.y - land_lo.y);
    let stretch = max(cells.x, cells.y) / max(max(cells.x, cells.y) - 2.0, 1.0);
    let want = u32(ceil(min(reach * stretch / tp.target_px, g1))) + 1u;
    let side = clamp((want + 7u) / 8u * 8u, 16u, tp.grid);
    let step = 2.0 / f32(n - 1u);
    w.du = cells.x * step / f32(side - 1u);
    w.dv = cells.y * step / f32(side - 1u);
    w.u0 = (lo.x - 1.0) * step - 1.0 - 0.5 * w.du;
    w.v0 = (lo.y - 1.0) * step - 1.0 - 0.5 * w.dv;
    w.side = side;
    w.cell_area_px = w.du * w.dv * mm * mm;
    windows[gid.x] = w;
}

struct Aimed {
    cell: Cell,
    u: vec2<f32>,
    light: vec2<f32>,
    live: bool,
};

fn aimed(win: Window, light: Light, shape: Shape, i: u32, j: u32) -> Aimed {
    var a: Aimed;
    a.light = vec2<f32>(light.pos_x, light.pos_y);
    let cells = max(vec2<u32>(win.cells_x, win.cells_y), vec2<u32>(1u));
    let rays = max(vec2<u32>(win.side) / cells, vec2<u32>(1u));
    let at = vec2<u32>(i, j) / rays;
    let turn = vec2<u32>(5u * at.x + 2u * at.y, 14u * at.x + 5u * at.y);
    let lead = vec2<f32>((turn + 8u) % 16u) / 16.0;
    a.u = vec2<f32>(win.u0, win.v0)
        + (vec2<f32>(vec2<u32>(i, j) % rays) + lead) * vec2<f32>(win.du, win.dv);
    a.live = true;
    if (shape.soft) {
        a.cell = cell_of(shape, cells, at);
        a.live = any(a.cell.rgb > vec3<f32>(0.0));
        a.light = shape.mid + a.cell.at * shape.half;
        a.u = a.u + slid(win.shear, a.cell.at);
    }
    let spacing = max(win.du, win.dv);
    let lim = 1.0 + 1.5 * spacing;
    a.live = a.live && !light_dead(light) && dot(a.u, a.u) <= lim * lim;
    return a;
}

fn write_ray(slot: u32, w: Walk, band: u32, soft: bool, mask: f32, iris: f32) {
    var out: Ray;
    out.weight = -1.0;
    let land = landing(w.pos, w.dir);
    let rgb = band_rgb(w.thru, band);
    if (!w.ok || land.z < 0.5 || rgb.w < 0.5) {
        rays[slot] = out;
        return;
    }
    out.pos_x = land.x;
    out.pos_y = land.y;
    out.r = rgb.x;
    out.g = rgb.y;
    out.b = rgb.z;
    out.room = 1.0 - sqrt(w.rrel2);
    out.iris = iris;
    out.weight = mask;
    if (!soft) {
        out.weight = feather(w.rrel2) * mask;
    }
    rays[slot] = out;
}

fn write_lean(slot: u32, w: Walk, a: Aimed, iris: vec2<f32>) {
    if (!w.ok) {
        rays[slot] = lost_ray();
        return;
    }
    let x = lean_land(w.across, w.pos, w.dir);
    let y = lean_land(w.down, w.pos, w.dir);
    let b = a.cell.blur;
    let first = x * b.x + y * b.y;
    let second = x * b.y + y * b.z;
    let closing = -w.near / max(sqrt(w.rrel2), 1e-6);
    var more: Ray;
    more.pos_x = first.x;
    more.pos_y = first.y;
    more.weight = second.x;
    more.room = second.y;
    more.r = closing.x * b.x + closing.y * b.y;
    more.g = closing.x * b.y + closing.y * b.z;
    more.b = iris.x;
    more.iris = iris.y;
    rays[slot] = more;
}

const HOUSING_FADE: f32 = 0.05;
const NO_IRIS: f32 = 1e6;
const LOST: f32 = 1e30;

fn dead_ray() -> Ray {
    var out: Ray;
    out.weight = -1.0;
    return out;
}

fn lost_ray() -> Ray {
    var out = dead_ray();
    out.pos_x = LOST;
    return out;
}

fn iris_room(u: vec2<f32>) -> f32 {
    return HOUSING_FADE * pupil_room(u.x, u.y);
}

fn ghosts_in_batch() -> u32 {
    return (tp.combo_offset + tp.combo_count - 1u) / tp.bands - tp.combo_offset / tp.bands + 1u;
}

fn lean_slot(light: u32, ghost: u32, ray: u32) -> u32 {
    return tp.rims + (light * ghosts_in_batch() + ghost) * tp.ray_stride + ray;
}

fn lost(light: u32, combo: u32, ray: u32) -> bool {
    let ghost = (tp.combo_offset + combo) / tp.bands - tp.combo_offset / tp.bands;
    return rays[lean_slot(light, ghost, ray)].pos_x >= LOST;
}

struct Spot {
    at: vec2<u32>,
    slot: u32,
    win: Window,
    live: bool,
};

fn spot_of(wg: vec3<u32>, lid: vec2<u32>, combo: u32) -> Spot {
    var s: Spot;
    s.win = windows[window_of(wg.z, combo)];
    let tiles = (s.win.side + 7u) / 8u;
    if (wg.x >= tiles * tiles) {
        return s;
    }
    s.at = vec2<u32>(wg.x % tiles, wg.x / tiles) * 8u + lid;
    s.live = all(s.at < vec2<u32>(s.win.side));
    s.slot = s.at.y * s.win.side + s.at.x;
    return s;
}

@compute @workgroup_size(8, 8)
fn trace(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    if (wg.y >= tp.combo_count || wg.z >= tp.light_count) {
        return;
    }
    let spot = spot_of(wg, lid.xy, wg.y);
    if (!spot.live) {
        return;
    }
    let slot = (wg.z * tp.combo_count + wg.y) * tp.ray_stride + spot.slot;
    let light = lights[tp.light_offset + wg.z];
    let shape = shape_of(tp.light_offset + wg.z);
    let combo = combos[tp.combo_offset + wg.y];
    let win = spot.win;
    let a = aimed(win, light, shape, spot.at.x, spot.at.y);
    if (!a.live || (shape.soft && lost(wg.z, wg.y, spot.slot))) {
        rays[slot] = dead_ray();
        return;
    }
    // A cell's light crosses a stretch of the iris: a shape gives the splat an
    // edge to carry, a picture gives it an average.
    var mask: f32;
    var iris = NO_IRIS;
    if (tp.pupil_side > 1u) {
        if (shape.soft) {
            let way_a = iris_way(win, a.cell.blur.xy);
            let way_b = iris_way(win, a.cell.blur.yz);
            mask = 0.25 * (pupil_at(a.u.x + way_a.x, a.u.y + way_a.y)
                + pupil_at(a.u.x - way_a.x, a.u.y - way_a.y)
                + pupil_at(a.u.x + way_b.x, a.u.y + way_b.y)
                + pupil_at(a.u.x - way_b.x, a.u.y - way_b.y));
        } else {
            mask = pupil_at(a.u.x, a.u.y);
        }
    } else {
        mask = ghost_mask(a.u.x, a.u.y, combo.ring_fresnel, max(win.du, win.dv));
        if (shape.soft) {
            mask = 1.0 + mask - pupil_mask(a.u.x, a.u.y);
            iris = iris_room(a.u);
        }
    }
    var why: Errand;
    why.lit = true;
    why.direct = shape.soft;
    let w = walk(combo, ray_from(a.u, dir_of(a.light.x, a.light.y)), why);
    write_ray(slot, w, combo.band, shape.soft, mask, iris);
}

fn iris_way(win: Window, blur: vec2<f32>) -> vec2<f32> {
    return slid(win.shear, blur) * 1.4142135;
}

@compute @workgroup_size(8, 8)
fn lean(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    if (wg.y >= ghosts_in_batch() || wg.z >= tp.light_count) {
        return;
    }
    let shape = shape_of(tp.light_offset + wg.z);
    if (!shape.soft) {
        return;
    }
    let first = (tp.combo_offset / tp.bands + wg.y) * tp.bands;
    let spot = spot_of(wg, lid.xy, first - tp.combo_offset);
    if (!spot.live) {
        return;
    }
    let slot = lean_slot(wg.z, wg.y, spot.slot);
    let win = spot.win;
    let a = aimed(win, lights[tp.light_offset + wg.z], shape, spot.at.x, spot.at.y);
    if (!a.live) {
        rays[slot] = lost_ray();
        return;
    }
    var iris = vec2<f32>(0.0);
    if (tp.pupil_side <= 1u) {
        let way_a = iris_way(win, a.cell.blur.xy);
        let way_b = iris_way(win, a.cell.blur.yz);
        iris = vec2<f32>(
            iris_room(a.u + way_a) - iris_room(a.u - way_a),
            iris_room(a.u + way_b) - iris_room(a.u - way_b),
        ) * 0.35355339;
    }
    var why: Errand;
    why.leans = true;
    why.direct = true;
    why.limit = 1e9;
    let begin = lean_across(ray_from(a.u, dir_of(a.light.x, a.light.y)), shape, win.shear);
    write_lean(slot, walk(combos[first + tp.bands / 2u], begin, why), a, iris);
}
