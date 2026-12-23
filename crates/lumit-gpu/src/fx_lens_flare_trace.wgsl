// Lens flare (docs/08-EFFECTS.md §3.27, docs/impl/lens-flare.md). Three
// compute entry points of the per-frame ghost pipeline:
//   probe: a coarse spray over the whole pupil for every ghost and light,
//          recording which part of the pupil carries light onto the picture.
//   aim:   turns that into the ghost's pupil window and ray count.
//   trace: one thread per ray of the window, carrying eight spectral
//          throughputs through the prescription to the sensor.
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
struct Ray {
    pos_x: f32,
    pos_y: f32,
    weight: f32,
    _pad: f32,
    r: f32,
    g: f32,
    b: f32,
    _pad2: f32,
};

struct Window {
    u0: f32,
    v0: f32,
    du: f32,
    dv: f32,
    side: u32,
    cell_area_px: f32,
    pad0: f32,
    pad1: f32,
};

// One flare source (see fx_lens_flare_detect.wgsl): position as a raster
// fraction, colour already multiplied by its gate weight, and the half-extent
// of its emitting area as a raster fraction (zero is a point source).
// All-zero rgb is a dead slot the passes skip.
struct Light {
    pos_x: f32,
    pos_y: f32,
    r: f32,
    g: f32,
    b: f32,
    ext_x: f32,
    ext_y: f32,
    _pad2: f32,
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
    pad0: u32,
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

fn light_dead(l: Light) -> bool {
    return l.r <= 0.0 && l.g <= 0.0 && l.b <= 0.0;
}

// Per-ray source integration — the WGSL twin of
// lumit_core's `source_jitter`, op for op, with the three constants pinned
// against it by test. Each ray takes its light from its OWN point of the
// source's ±extent rectangle, so a source of any size costs exactly the rays
// a point does and the per-ray splat footprints inflate to cover the spacing
// between neighbours — which is what makes the replicated ghost copies
// impossible rather than merely rare. Each BAND re-samples the source at its
// own phase, so the bands' summed pictures average each other's residual
// ripple away.
// 1/rho of the plastic constant and 1/psi of the supergolden ratio — two
// rationally independent cubic units, each a good 1D rotation alone
// (lumit_core `PHI_U`'s comment tells the story) — and the golden
// per-band phase step, at the digits an f32 holds.
const PHI_U: f32 = 0.7548777;
const PHI_V: f32 = 0.6823278;
const PHI_BAND: f32 = 0.618034;

// A triangle wave, uniform on [-1, 1]. Not `fract`: `fract` jumps the whole
// range at each wrap, and the splat footprints are central differences over
// the very neighbours a jump would separate by the width of the source.
fn tri(x: f32) -> f32 {
    return 2.0 * abs(2.0 * (fract(x) - 0.5)) - 1.0;
}

fn source_jitter(i: u32, j: u32, band: u32, ext: vec2<f32>) -> vec2<f32> {
    let p = f32(band) * PHI_BAND;
    return vec2<f32>(
        tri((f32(i) + 0.5) * PHI_U + p) * ext.x,
        tri((f32(j) + 0.5) * PHI_V + p) * ext.y,
    );
}

fn cauchy_ior(a: f32, b: f32, lambda_nm: f32) -> f32 {
    let um = lambda_nm * 1e-3;
    return a + b / (um * um);
}

// The iris mask (lumit_core `pupil_mask`): polygon bound blended toward the
// circle by roundness, feathered by softness.
fn pupil_mask(u: f32, v: f32) -> f32 {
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
    let t = clamp((r - (bound - soft)) / soft, 0.0, 1.0);
    return 1.0 - t * t * (3.0 - 2.0 * t);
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
    if (dot(n, dir) > 0.0) {
        n = -n;
    }
    out.pos = hit;
    out.normal = n;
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

struct Walk {
    pos: vec3<f32>,
    dir: vec3<f32>,
    thru: Thru,
    rrel2: f32,
    ok: bool,
};

fn walk(combo: Combo, start: vec3<f32>, aim_dir: vec3<f32>, lit: bool) -> Walk {
    var w: Walk;
    w.pos = start;
    w.dir = aim_dir;
    w.thru.lo = vec4<f32>(1.0);
    w.thru.hi = vec4<f32>(1.0);
    w.rrel2 = 0.0;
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
        if (hit.missed) {
            w.rrel2 = max(w.rrel2, 4.0);
        }
        let semi_r = clear_radius(s);
        w.rrel2 = max(w.rrel2, dot(w.pos.xy, w.pos.xy) / (semi_r * semi_r));
        if (!lit && w.rrel2 >= 1.0) {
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
        if (lit) {
            let cos_i = abs(dot(hit.normal, w.dir));
            let plain = fresnel_cos(cos_i, current, n2);
            w.thru = surface_event(w.thru, combo.band, idx, u32(back), cos_i, plain, turn);
        }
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
            let refr = refract_dir(w.dir, hit.normal, current / n2);
            if (refr.w < 0.5) {
                w.rrel2 = max(w.rrel2, 4.0);
            } else {
                w.dir = refr.xyz;
            }
            current = n2;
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

const FOUND_WORDS: u32 = 8u;

@compute @workgroup_size(64)
fn probe(@builtin(global_invocation_id) gid: vec3<u32>) {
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
    let i = gid.x % n;
    let j = gid.x / n;
    let step = 2.0 / f32(n - 1u);
    let u = f32(i) * step - 1.0;
    let v = f32(j) * step - 1.0;
    let lim = 1.0 + step;
    if (u * u + v * v > lim * lim) {
        return;
    }
    let jit = source_jitter(i, j, 0u, vec2<f32>(light.ext_x, light.ext_y));
    let dir = dir_of(light.pos_x + jit.x, light.pos_y + jit.y);
    let w = walk(combo, vec3<f32>(u * tp.pupil_mm, v * tp.pupil_mm, tp.start_z_mm), dir, false);
    if (!w.ok) {
        return;
    }
    let land = landing(w.pos, w.dir);
    let size = vec2<f32>(tp.raster_w, tp.raster_h);
    let margin = 2.0 * tp.target_px;
    if (land.z < 0.5 || any(land.xy < vec2<f32>(-margin)) || any(land.xy > size + margin)) {
        return;
    }
    let at = window_of(gid.z, first) * FOUND_WORDS;
    let px = vec2<u32>(clamp(land.xy, vec2<f32>(0.0), size));
    atomicMax(&found[at], n - i);
    atomicMax(&found[at + 1u], i + 1u);
    atomicMax(&found[at + 2u], n - j);
    atomicMax(&found[at + 3u], j + 1u);
    atomicMax(&found[at + 4u], u32(tp.raster_w) + 1u - px.x);
    atomicMax(&found[at + 5u], px.x + 1u);
    atomicMax(&found[at + 6u], u32(tp.raster_h) + 1u - px.y);
    atomicMax(&found[at + 7u], px.y + 1u);
}

@compute @workgroup_size(64)
fn aim(@builtin(global_invocation_id) gid: vec3<u32>) {
    let total = tp.windows * tp.light_count;
    if (gid.x >= total) {
        return;
    }
    let combo = combos[(gid.x % tp.windows) * tp.bands];
    let g1 = f32(tp.grid - 1u);
    let mm = tp.pupil_mm * tp.screen_transform;
    var w: Window;
    if (combo.bounce_b >= tp.surface_count) {
        let step = 2.0 / f32(max(tp.barrel_side, 2u) - 1u);
        w.u0 = -1.0;
        w.v0 = -1.0;
        w.du = step;
        w.dv = step;
        w.side = tp.barrel_side;
        w.cell_area_px = step * step * mm * mm;
        windows[gid.x] = w;
        return;
    }
    let at = gid.x * FOUND_WORDS;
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
    w.u0 = (lo.x - 1.0) * step - 1.0;
    w.v0 = (lo.y - 1.0) * step - 1.0;
    w.du = cells.x * step / f32(side - 1u);
    w.dv = cells.y * step / f32(side - 1u);
    w.side = side;
    w.cell_area_px = w.du * w.dv * mm * mm;
    windows[gid.x] = w;
}

@compute @workgroup_size(8, 8)
fn trace(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    if (wg.y >= tp.combo_count || wg.z >= tp.light_count) {
        return;
    }
    let win = windows[window_of(wg.z, wg.y)];
    let tiles = (win.side + 7u) / 8u;
    if (wg.x >= tiles * tiles) {
        return;
    }
    let gi = (wg.x % tiles) * 8u + lid.x;
    let gj = (wg.x / tiles) * 8u + lid.y;
    if (gi >= win.side || gj >= win.side) {
        return;
    }
    let slot = (wg.z * tp.combo_count + wg.y) * tp.ray_stride + gj * win.side + gi;
    var out: Ray;
    out.weight = -1.0;
    let light = lights[tp.light_offset + wg.z];
    let combo = combos[tp.combo_offset + wg.y];
    let u = win.u0 + f32(gi) * win.du;
    let v = win.v0 + f32(gj) * win.dv;
    let spacing = max(win.du, win.dv);
    let lim = 1.0 + 1.5 * spacing;
    if (light_dead(light) || u * u + v * v > lim * lim) {
        rays[slot] = out;
        return;
    }
    var mask: f32;
    if (tp.pupil_side > 1u) {
        mask = pupil_at(u, v);
    } else {
        mask = ghost_mask(u, v, combo.ring_fresnel, spacing);
    }
    let jit = source_jitter(gi, gj, combo.band, vec2<f32>(light.ext_x, light.ext_y));
    let dir = dir_of(light.pos_x + jit.x, light.pos_y + jit.y);
    let w = walk(combo, vec3<f32>(u * tp.pupil_mm, v * tp.pupil_mm, tp.start_z_mm), dir, true);
    let land = landing(w.pos, w.dir);
    let rgb = band_rgb(w.thru, combo.band);
    if (w.ok && land.z > 0.5 && rgb.w > 0.5) {
        out.pos_x = land.x;
        out.pos_y = land.y;
        out.weight = feather(w.rrel2) * mask;
        out.r = rgb.x;
        out.g = rgb.y;
        out.b = rgb.z;
    }
    rays[slot] = out;
}
