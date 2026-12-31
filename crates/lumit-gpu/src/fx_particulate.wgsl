// Particulate (docs/08 §3.86) — the WGSL twin of
// `lumit_core::fx::points`, op for op.
//
// This file is prepended with `fx_noise_core.wgsl`, whose `nc_hash01` and
// `nc_value3` are the very lattice the CPU reference draws its dice and its
// turbulence from. There is one noise family in this engine and this kernel
// does not get a second one.
//
// **Four passes, and why there are four.**
//
//  1. `pt_alive`   — one thread per *candidate* (a birth this frame could still
//                    see). It answers one question, "is this one alive?", which
//                    costs one hash, and writes 1 or 0.
//  2. `pt_scan`    — a workgroup-local exclusive prefix sum over those flags,
//                    256 at a time, leaving each block's own total behind.
//  3. `pt_blocks`  — the block totals scanned in turn, and the indirect draw
//                    arguments written from the grand total.
//  4. `pt_scatter` — one thread per candidate again; the live ones evaluate the
//                    closed forms in full and write themselves to the slot the
//                    prefix sum gave them.
//
// A **prefix sum and never atomics** (particulate.md §5): a compacted slot has
// to be a function of the birth index, not of which workgroup reached the
// counter first, or `id` order — the thing that makes trails possible — would
// be a scheduling artefact and two renders of one frame could disagree.
//
// **The stream is one buffer of attribute-major regions.** particulate.md §4
// names eight arrays; the default WebGPU limit is eight storage buffers for a
// whole stage, and this pass needs five inputs of its own beside them. So the
// eight arrays are suballocated from one allocation at the offsets below — the
// same structure-of-arrays, reached by adding a constant instead of by binding
// a buffer. A consumer reads region by region exactly as it would read eight
// bindings.

struct Params {
    em_pos: vec2<f32>,
    em_wh: vec2<f32>,
    em_angle: f32,
    dir: f32,
    spread: f32,
    speed: f32,

    speed_jitter: f32,
    shape: u32,
    seed: u32,
    cap: u32,

    life: f32,
    life_jitter: f32,
    size: f32,
    size_jitter: f32,

    rotation: f32,
    rotation_jitter: f32,
    spin: f32,
    align: u32,

    colour: vec4<f32>,
    end_colour: vec4<f32>,

    wind: vec2<f32>,
    gravity: f32,
    drag: f32,

    turb: f32,
    turb_scale: f32,
    turb_speed: f32,
    eps: f32,

    dt: f32,
    // Seconds on from now the head is drawn at, the tail following it.
    lead: f32,
    _spare1: f32,
    frames: u32,

    candidates: u32,
    path_len: u32,
    path_total: f32,
    tail: f32,

    feather: f32,
    mix: f32,
    mode: u32,
    target_w: f32,

    target_h: f32,
    sprite_w: f32,
    sprite_h: f32,
    wind_z: f32,

    // The third axis. Every one of these is nought on a 2D layer.
    em_z: f32,
    em_depth: f32,
    dir_z: f32,
    spread_z: f32,

    // The composition camera, restricted back onto the layer's own plane:
    // `(m0·v, m1·v, m2·v)` for `v = (x, y, z, 1)` puts the particle at
    // `xy / w` and scales it by `1 / w`. Only read when `project` is set.
    proj0: vec4<f32>,
    proj1: vec4<f32>,
    proj2: vec4<f32>,

    project: u32,
    // **Which field the vertex stage rejects against**, set by the generic
    // points draw: FIELD_NONE for Particulate, whose points were already
    // decided by the compaction, and for every generator whose set is its set;
    // FIELD_ALPHA for Scatter; FIELD_LUMA for Emit from image.
    field_mode: u32,
    // Scatter's Invert row: the points land where the alpha is *not*.
    field_invert: u32,
    // Emit from image's Threshold, 0..1: how bright a pixel must be
    // before it stands any chance at all. Unread in the other two modes.
    field_threshold: f32,

    // The size of the "who stood" target, or 0 for an ordinary draw. When set,
    // point i fills pixel i of that target if the field kept it, so the host
    // can read the answer back.
    probe_w: u32,
    probe_h: u32,

    // How a sprite sits on its point, set by the generic points draw for
    // Clone to points. Each is the amount past the plain square of the point's
    // size, so all nought is that square: the stamp's width and height as
    // multiples of the point's size less 1, the place on it that sits on the
    // point less a half, and how many times the picture's size the stamp is
    // less 1.
    stamp_unit: vec2<f32>,
    stamp_anchor: vec2<f32>,
    stamp_uv: vec2<f32>,
    // Corner radius, px on the stamp of a point whose size is 100.
    stamp_corner: f32,
    // == lumit_core::fx::points::Edge's code, and how far past the frame a
    // particle goes before it acts. The frame is `target_w` × `target_h`.
    edge: u32,
    margin: f32,
    // Always nought: the turbulence lattice never loops. Read from here rather
    // than written as a literal, because FXC folds a literal nought into the
    // lattice's modulus inside the edge walk's loop and refuses to compile it.
    turb_cycle: i32,

    // == lumit_core::fx::points::Drive's codes, for size, opacity and colour,
    // and the speed range a Speed drive reads.
    size_by: u32,
    opacity_by: u32,
    colour_by: u32,
    speed_min: f32,
    speed_max: f32,
    density: u32,
    // How particles combine where they overlap: an index into
    // lumit_core::model::BlendMode::ALL, 0 being Normal.
    blend: u32,
    // The tiles' sizes: how many (tile, particle) pairs they have room for,
    // how many numbers `scan` holds before its block sums, and how many
    // 16 px steps a tile's side is.
    pair_max: u32,
    scan_len: u32,
    tile_scale: u32,
    // Whether `curves` carries Colour over life's red, green, blue and alpha
    // tables after its two.
    ramp: u32,
    pile: u32,

    sprite_time: u32,
    sprite_count: u32,
    sprite_cols: u32,
    sprite_rate: f32,
    part_x: i32,
    part_y: i32,
    part_w: u32,
    part_h: u32,
};

const DRIVE_SPEED: u32 = 1u;
const DRIVE_RANDOM: u32 = 2u;

const EDGE_KILL: u32 = 1u;
const EDGE_WRAP: u32 = 2u;
// == lumit_core::fx::points::EDGE_SAMPLES.
const EDGE_SAMPLES: f32 = 64.0;

// The field-rejection modes, matching `lumit_gpu::fx::FieldTest`.
const FIELD_NONE: u32 = 0u;
const FIELD_ALPHA: u32 = 1u;
const FIELD_LUMA: u32 = 2u;

// Rec.709 luminance weights, the same three numbers `lumit_core::fx::cpu::LUMA`
// holds. Spelled here rather than pulled in from `colour.wgsl`, which this
// module does not include.
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// The mode codes, matching `lumit_core::fx::points::RenderMode::from_code`. An
// unset Sprite arrives as DISC: the host resolves the fallback, so the kernel
// has one less branch and the two paths cannot disagree about when it fires.
const MODE_DISC: u32 = 0u;
const MODE_SPRITE: u32 = 1u;
const MODE_STREAK: u32 = 2u;

// The per-particle dice, matching `points::attr`.
const A_EMIT_U: u32 = 0u;
const A_EMIT_V: u32 = 1u;
const A_DIRECTION: u32 = 2u;
const A_SPEED: u32 = 3u;
const A_LIFE: u32 = 4u;
const A_SIZE: u32 = 5u;
const A_TURB_PHASE: u32 = 6u;
const A_ROTATION: u32 = 7u;
const A_EMIT_W: u32 = 8u;
const A_DIRECTION_Z: u32 = 9u;
const A_RANDOM_SIZE: u32 = 10u;
const A_RANDOM_OPACITY: u32 = 11u;
const A_RANDOM_COLOUR: u32 = 12u;
// == points::attr::DENSITY and DENSITY_TRIES_BASE, and points::DENSITY_TRIES.
const A_DENSITY: u32 = 13u;
const A_DENSITY_TRIES: u32 = 128u;
const DENSITY_TRIES: u32 = 16u;

// Scatter's acceptance die, well clear of the per-particle draws above
// and of the turbulence lattices below.
const A_ACCEPT: u32 = 16u;
const A_SPRITE_FRAME: u32 = 14u;

// The turbulence lattices, matching `points::TURB_CHANNEL_X/Y/Z`.
const TURB_X: u32 = 64u;
const TURB_Y: u32 = 65u;
const TURB_Z: u32 = 66u;

const CURVE_TABLE: u32 = 257u;
const SCAN_BLOCK: u32 = 256u;

@group(0) @binding(0) var<uniform> p: Params;
// One entry per recorded frame, plus a closing one: `.x` is the birth offset
// the frame starts at, `.y` is `t − that frame's start` in seconds, computed in
// f64 host-side so the ages this kernel works out never lose their small
// difference inside a large clock, and `.zw` is the birth index of the frame's
// first particle, low word then high. The steady flow's frames come first,
// then the bursts'.
@group(0) @binding(1) var<storage, read> frames_buf: array<vec4<u32>>;
// The baked tables, 257 entries each: size, opacity, then any colour ramp.
@group(0) @binding(2) var<storage, read> curves: array<f32>;
// The mask path: `(x, y, arc length, unused)` per vertex.
@group(0) @binding(3) var<storage, read> path: array<vec4<f32>>;
// Aliveness on the way in, the exclusive prefix sum on the way out — one
// buffer, because a rank is what a flag becomes.
@group(0) @binding(4) var<storage, read_write> ranks: array<u32>;
// Each scan block's own total, then its running offset; the last slot holds the
// grand total.
@group(0) @binding(5) var<storage, read_write> block_sums: array<u32>;
@group(0) @binding(6) var<storage, read_write> stream: array<u32>;
// `draw_indirect`'s four words, so the draw never waits on a read-back.
@group(0) @binding(7) var<storage, read_write> args: array<u32>;
// The Density layer's picture births follow, or the input in its place when
// there is none, unread.
@group(0) @binding(8) var density_tex: texture_2d<f32>;

// The stream's regions, in words, for a capacity of `c` particles. Position,
// speed and the draw's tail are three components each.
fn r_pos(c: u32) -> u32 { return 0u; }
fn r_speed(c: u32) -> u32 { return 3u * c; }
fn r_age(c: u32) -> u32 { return 6u * c; }
fn r_life(c: u32) -> u32 { return 7u * c; }
fn r_size(c: u32) -> u32 { return 8u * c; }
fn r_rot(c: u32) -> u32 { return 9u * c; }
fn r_colour(c: u32) -> u32 { return 10u * c; }
fn r_id(c: u32) -> u32 { return 12u * c; }
fn r_tail(c: u32) -> u32 { return 14u * c; }
// Two words a point: how far its size is stretched across and down, stored
// as the amount past 1 so a region nobody wrote reads as unstretched.
fn r_stretch(c: u32) -> u32 { return 17u * c; }

// == lumit_core::fx::points::Projection::apply, given the three rows.
//
// `.xy` is where the camera puts the particle on the layer's plane and `.z` is
// the foreshortening. With `on` clear — a 2D layer — it hands back the same
// bits it was given and a scale of exactly one, which is the bit-exactness
// guarantee: the flat path is not an approximation of itself.
fn pt_project(m0: vec4<f32>, m1: vec4<f32>, m2: vec4<f32>, on: u32, q: vec3<f32>) -> vec3<f32> {
    if (on == 0u) {
        return vec3<f32>(q.x, q.y, 1.0);
    }
    let v = vec4<f32>(q, 1.0);
    let w = dot(m2, v);
    // At or behind the camera's own plane: scale nought, which draws nothing
    // at all rather than flinging the particle across the frame.
    if (w <= 1e-4) {
        return vec3<f32>(q.x, q.y, 0.0);
    }
    let inv = 1.0 / w;
    return vec3<f32>(dot(m0, v) * inv, dot(m1, v) * inv, inv);
}

// == lumit_core::fx::points::draw.
fn pt_die(birth_lo: u32, birth_hi: u32, attr_id: u32) -> f32 {
    return nc_hash01(p.seed, attr_id, bitcast<i32>(birth_lo), bitcast<i32>(birth_hi), 0);
}

// == lumit_core::fx::points::jitter.
fn pt_jitter(base: f32, amount: f32, u: f32) -> f32 {
    return max(base * (1.0 + amount * (2.0 * u - 1.0)), 0.0);
}

// == lumit_core::fx::cpu::curve_at, on one of the two baked tables.
fn pt_curve(x: f32, base: u32) -> f32 {
    let last = f32(CURVE_TABLE - 1u);
    let s = x * last;
    let fi = floor(clamp(s, 0.0, last - 1.0));
    let i = min(u32(max(fi, 0.0)), CURVE_TABLE - 2u);
    let f = s - fi;
    let a = curves[base + i];
    return a + (curves[base + i + 1u] - a) * f;
}

// == lumit_core::fx::points::drag_terms. The guard sits at 0.1 with one more
// series term, not at particulate.md's 1e−4: in f32 `1 − e^(−x)` has lost three
// of its seven digits by there, and the two branches would part company by
// parts in a thousand — visible in a trajectory and far past the ≤ 2 ULP this
// kernel owes the CPU (particulate.md §5). Neither branch divides by the drag.
fn pt_drag_terms(x: f32) -> vec2<f32> {
    if (x < 0.1) {
        let r = 1.0 - x * 0.5 + x * x / 6.0 - x * x * x / 24.0;
        let s = 0.5 - x / 6.0 + x * x / 24.0 - x * x * x / 120.0;
        return vec2<f32>(r, s);
    }
    let r = (1.0 - exp(-x)) / x;
    return vec2<f32>(r, (1.0 - r) / x);
}

struct Motion {
    pos: vec3<f32>,
    vel: vec3<f32>,
};

// == lumit_core::fx::points::integrate. Three axes, one algebra: the depth
// component takes the same drag and wind terms. Gravity stays down.
fn pt_integrate(p0: vec3<f32>, v0: vec3<f32>, age: f32) -> Motion {
    let k = max(p.drag, 0.0);
    let x = k * age;
    let rs = pt_drag_terms(x);
    let decay = exp(-x);
    let g = vec3<f32>(0.0, p.gravity, 0.0);
    let wind = vec3<f32>(p.wind.x, p.wind.y, p.wind_z);
    var m: Motion;
    m.pos = p0 + wind * age + (v0 - wind) * age * rs.x + g * age * age * rs.y;
    m.vel = wind + (v0 - wind) * decay + g * age * rs.x;
    return m;
}

// == lumit_core::fx::points::turbulence. The lattice is sampled at the birth
// point's own x and y as it always was; the third axis is a third channel of
// the same lattice, not a third input coordinate.
fn pt_turbulence(p0: vec3<f32>, phase: f32, age: f32) -> vec3<f32> {
    if (p.turb == 0.0) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let scale = max(p.turb_scale, 1e-3);
    let q = p0.xy / scale + vec2<f32>(phase, phase);
    let z = age * p.turb_speed;
    return vec3<f32>(
        p.turb * nc_value3(p.seed, TURB_X, q.x, q.y, z, p.turb_cycle),
        p.turb * nc_value3(p.seed, TURB_Y, q.x, q.y, z, p.turb_cycle),
        p.turb * nc_value3(p.seed, TURB_Z, q.x, q.y, z, p.turb_cycle),
    );
}

// == lumit_core::mask::MaskPolyline::point_at, over the uploaded polyline.
fn pt_path_at(s_in: f32) -> vec2<f32> {
    let n = p.path_len;
    if (n < 2u) {
        return vec2<f32>(0.0, 0.0);
    }
    let s = clamp(s_in, 0.0, p.path_total);
    // The last index whose arc is <= s, by binary search — the same answer
    // `partition_point` gives, and the same reason: a walk would make placing
    // n particles quadratic in the polyline.
    var lo = 0u;
    var hi = n;
    loop {
        if (lo >= hi) { break; }
        let mid = (lo + hi) / 2u;
        if (path[mid].z <= s) { lo = mid + 1u; } else { hi = mid; }
    }
    var i = 0u;
    if (lo > 0u) { i = lo - 1u; }
    i = min(i, n - 2u);
    let a = path[i];
    let b = path[i + 1u];
    let span = b.z - a.z;
    var t = 0.0;
    if (span > 0.0) { t = clamp((s - a.z) / span, 0.0, 1.0); }
    return a.xy + (b.xy - a.xy) * t;
}

// == lumit_core::fx::points::birth_point. `.w` of the result is 0 when the
// emitter has nothing to emit from — a Mask path row that came to no mask,
// which is the documented no-op; `.xyz` is the birth point's three axes.
//
// `w_die` is the draw through the emitter's Depth, filled uniformly: a
// Point becomes a segment, an Ellipse a cylinder, a Rectangle a box. Line and
// Mask path ignore it and stay on the plane.
// A point on a model's surface, the triangle picked by area: `path` holds
// three corners to a triangle, the first with the area of every triangle up
// to and including it in w.
fn pt_surface(u: f32, v: f32, w_die: f32) -> vec4<f32> {
    let n = p.path_len / 3u;
    let s = u * path[(n - 1u) * 3u].w;
    var lo = 0u;
    var hi = n - 1u;
    loop {
        if (lo >= hi) { break; }
        let mid = (lo + hi) / 2u;
        if (path[mid * 3u].w <= s) { lo = mid + 1u; } else { hi = mid; }
    }
    let a = path[lo * 3u].xyz;
    var b = v;
    var c = w_die;
    // Folded back into the triangle, so every point of it is as likely.
    if (b + c > 1.0) {
        b = 1.0 - b;
        c = 1.0 - c;
    }
    return vec4<f32>(a + (path[lo * 3u + 1u].xyz - a) * b + (path[lo * 3u + 2u].xyz - a) * c, 1.0);
}

fn pt_birth_point(u: f32, v: f32, w_die: f32) -> vec4<f32> {
    // A Layer emitter on a Model layer gives birth on its surface.
    if (p.shape == 10u) {
        if (p.path_len < 3u) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
        return pt_surface(u, v, w_die);
    }
    if (p.shape == 4u) {
        if (p.path_len < 2u) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
        // Already an absolute position: the path is where the user drew it, so
        // the emitter's own place and turn do not move it.
        return vec4<f32>(pt_path_at(u * p.path_total), p.em_z, 1.0);
    }
    if (p.shape == 9u) {
        // A Layer emitter fills the frame, as the mask path does already placed,
        // and with no picture to read gives birth to nothing.
        if (p.density == 0u) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
        return vec4<f32>(u * p.target_w, v * p.target_h, p.em_z, 1.0);
    }
    let a = radians(p.em_angle);
    let s = sin(a);
    let c = cos(a);
    var local = vec2<f32>(0.0, 0.0);
    var depth = (w_die - 0.5) * p.em_depth;
    if (p.shape == 5u || p.shape == 6u) {
        // The two outline shapes. The host flattened the emitter's own
        // outline into the very buffer a mask path uses, in the emitter's local
        // frame, so the walk is the same walk and the turn and the placement
        // below are the ones the filled shape already gets.
        local = pt_path_at(u * p.path_total);
    } else if (p.shape == 1u) {
        local = vec2<f32>((u - 0.5) * p.em_wh.x, 0.0);
        depth = 0.0;
    } else if (p.shape == 2u) {
        // √u for the radius, or the middle of the disc would be crowded.
        let r = sqrt(max(u, 0.0));
        let ang = v * 6.28318530717958647692;
        local = vec2<f32>(0.5 * p.em_wh.x * r * cos(ang), 0.5 * p.em_wh.y * r * sin(ang));
    } else if (p.shape == 3u || p.shape == 7u) {
        local = vec2<f32>((u - 0.5) * p.em_wh.x, (v - 0.5) * p.em_wh.y);
    } else if (p.shape == 8u) {
        // == the CPU's ball: the cube root for the radius, an even height.
        let r = 0.5 * p.em_wh.x * pow(max(u, 0.0), 1.0 / 3.0);
        let up = 1.0 - 2.0 * v;
        let round = sqrt(max(1.0 - up * up, 0.0));
        let ang = w_die * 6.28318530717958647692;
        local = vec2<f32>(r * round * cos(ang), r * round * sin(ang));
        depth = r * up;
    }
    return vec4<f32>(
        p.em_pos.x + local.x * c - local.y * s,
        p.em_pos.y + local.x * s + local.y * c,
        p.em_z + depth,
        1.0,
    );
}

struct Candidate {
    birth_lo: u32,
    birth_hi: u32,
    age: f32,
    life: f32,
};

// == lumit_core::fx::points::BURST_ID's bit, in a birth index's high word.
const BURST_HI: u32 = 0x40000000u;

// Which birth this candidate is, and how old it is now.
//
// Which frame owed candidate `c` — and so its birth index and when it was born
// inside that frame — is a search over the running birth counts. Handing the
// counts over rather than a birth time per candidate is what keeps the
// per-frame upload the size of the window instead of the size of the particle
// set.
fn pt_candidate(c: u32) -> Candidate {
    var out: Candidate;
    out.birth_lo = 0u;
    out.birth_hi = 0u;
    out.age = -1.0;
    out.life = 0.0;
    // The last frame whose start is <= c.
    var lo = 0u;
    var hi = p.frames;
    loop {
        if (lo >= hi) { break; }
        let mid = (lo + hi) / 2u;
        if (frames_buf[mid].x <= c) { lo = mid + 1u; } else { hi = mid; }
    }
    if (lo == 0u) {
        return out;
    }
    let i = lo - 1u;
    let start = frames_buf[i].x;
    let n = frames_buf[i + 1u].x - start;
    if (n == 0u) {
        return out;
    }
    let j = c - start;
    let base = frames_buf[i].zw;
    out.birth_lo = base.x + j;
    out.birth_hi = base.y;
    if (out.birth_lo < base.x) {
        out.birth_hi = out.birth_hi + 1u;
    }
    // `t − frame start`, from the host's own f64 arithmetic, minus where in the
    // frame this birth fell: births are spread evenly inside the frame that
    // owed them, so a rate of one a frame does not stack them on the boundary.
    // A burst is all born on the frame's start.
    let frame_rel = bitcast<f32>(frames_buf[i].y);
    if ((base.y & BURST_HI) != 0u) {
        out.age = frame_rel;
    } else {
        out.age = frame_rel - (f32(j) + 0.5) * p.dt / f32(n);
    }
    out.life = pt_jitter(p.life, p.life_jitter, pt_die(out.birth_lo, out.birth_hi, A_LIFE));
    return out;
}

fn pt_is_alive(c: Candidate) -> bool {
    return c.age >= 0.0 && c.life > 0.0 && c.age < c.life;
}

// Where a particle is born, how it leaves, and its turbulence phase. `ok` is
// false when the emitter has nothing to emit from.
struct Launch {
    p0: vec3<f32>,
    v0: vec3<f32>,
    phase: f32,
    ok: bool,
};

// == lumit_core::fx::points::Density::at.
fn pt_density_at(q: vec2<f32>) -> f32 {
    let f = floor(q);
    let size = vec2<f32>(textureDimensions(density_tex));
    if (f.x < 0.0 || f.y < 0.0 || f.x >= size.x || f.y >= size.y) {
        return 0.0;
    }
    let c = textureLoad(density_tex, vec2<i32>(f), 0);
    return clamp(dot(c.rgb, LUMA), 0.0, 1.0);
}

fn pt_launch(lo: u32, hi: u32) -> Launch {
    var l: Launch;
    var b0 = pt_birth_point(
        pt_die(lo, hi, A_EMIT_U),
        pt_die(lo, hi, A_EMIT_V),
        pt_die(lo, hi, A_EMIT_W),
    );
    if (p.density != 0u && b0.w != 0.0) {
        // == the CPU's tries: kept where the picture outvotes a die, the
        // first try at the place it would have had anyway.
        var kept = pt_die(lo, hi, A_DENSITY) < pt_density_at(b0.xy);
        for (var k = 1u; k < DENSITY_TRIES; k = k + 1u) {
            if (kept) {
                break;
            }
            let die = A_DENSITY_TRIES + 4u * k;
            let q = pt_birth_point(
                pt_die(lo, hi, die),
                pt_die(lo, hi, die + 1u),
                pt_die(lo, hi, die + 2u),
            );
            if (q.w != 0.0 && pt_die(lo, hi, die + 3u) < pt_density_at(q.xy)) {
                kept = true;
                b0 = q;
            }
        }
        if (!kept) {
            b0.w = 0.0;
        }
    }
    l.ok = b0.w != 0.0;
    l.p0 = b0.xyz;
    let dir = radians(p.dir) + (pt_die(lo, hi, A_DIRECTION) - 0.5) * radians(p.spread);
    let dir_z = radians(p.dir_z) + (pt_die(lo, hi, A_DIRECTION_Z) - 0.5) * radians(p.spread_z);
    let speed = pt_jitter(p.speed, p.speed_jitter, pt_die(lo, hi, A_SPEED));
    // The elevation tilts the launch out of the plane; at nought its cosine is
    // exactly one and the two in-plane components are the bits they always were.
    let cz = cos(dir_z);
    l.v0 = vec3<f32>(speed * cos(dir) * cz, speed * sin(dir) * cz, speed * sin(dir_z));
    l.phase = pt_die(lo, hi, A_TURB_PHASE) * 1000.0;
    return l;
}

// The frame and its margin, `[left, top, right, bottom]`.
fn pt_bounds() -> vec4<f32> {
    return vec4<f32>(-p.margin, -p.margin, p.target_w + p.margin, p.target_h + p.margin);
}

// == the CPU's `drive` closure: what runs one of the over-life changes.
fn pt_drive(by: u32, u: f32, speed: f32, lo: u32, hi: u32, die: u32) -> f32 {
    if (by == DRIVE_SPEED) {
        // == lumit_core::fx::points::drive_speed.
        let span = p.speed_max - p.speed_min;
        if (span > 0.0) {
            return clamp((speed - p.speed_min) / span, 0.0, 1.0);
        }
        return select(0.0, 1.0, speed >= p.speed_min);
    }
    if (by == DRIVE_RANDOM) {
        return pt_die(lo, hi, die);
    }
    return u;
}

// == lumit_core::fx::points::has_left.
fn pt_has_left(b: vec4<f32>, l: Launch, life: f32, age: f32) -> bool {
    let g = vec2<f32>(0.0, abs(p.gravity));
    let reach = (abs(p.wind) + abs(l.v0.xy - p.wind)) * age + 0.5 * g * age * age
        + vec2<f32>(p.turb, p.turb);
    if (l.p0.x - reach.x > b.x && l.p0.x + reach.x < b.z
        && l.p0.y - reach.y > b.y && l.p0.y + reach.y < b.w) {
        return false;
    }
    let step = max(p.dt, life / EDGE_SAMPLES);
    var k = 1.0;
    loop {
        if (k * step > age) { break; }
        let a = k * step;
        let q = pt_integrate(l.p0, l.v0, a).pos + pt_turbulence(l.p0, l.phase, a);
        if (q.x < b.x || q.x > b.z || q.y < b.y || q.y > b.w) {
            return true;
        }
        k = k + 1.0;
    }
    return false;
}

// == lumit_core::fx::points::wrapped.
fn pt_wrapped(b: vec4<f32>, q: vec3<f32>) -> vec3<f32> {
    let span = b.zw - b.xy;
    return vec3<f32>(q.xy - span * floor((q.xy - b.xy) / span), q.z);
}

@compute @workgroup_size(64)
fn pt_alive(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = gid.x;
    if (c >= p.candidates) {
        return;
    }
    let cand = pt_candidate(c);
    var live = 0u;
    if (pt_is_alive(cand)) {
        // A Mask path emitter with nothing to walk emits nothing at all.
        if (p.shape != 4u || p.path_len >= 2u) {
            live = 1u;
            // Unborn where a Density layer is dark, and killed the first
            // time it left the frame.
            if (p.edge == EDGE_KILL || p.density != 0u) {
                let l = pt_launch(cand.birth_lo, cand.birth_hi);
                if (!l.ok
                    || (p.edge == EDGE_KILL && pt_has_left(pt_bounds(), l, cand.life, cand.age))) {
                    live = 0u;
                }
            }
        }
    }
    ranks[c] = live;
}

var<workgroup> scan_tile: array<u32, SCAN_BLOCK>;

@compute @workgroup_size(SCAN_BLOCK)
fn pt_scan(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let c = gid.x;
    var v = 0u;
    if (c < p.candidates) {
        v = ranks[c];
    }
    scan_tile[lid.x] = v;
    workgroupBarrier();
    // Hillis–Steele inclusive scan: fixed trip count, no data-dependent
    // branching, so every lane walks the same steps in the same order.
    for (var off = 1u; off < SCAN_BLOCK; off = off * 2u) {
        var add = 0u;
        if (lid.x >= off) {
            add = scan_tile[lid.x - off];
        }
        workgroupBarrier();
        scan_tile[lid.x] = scan_tile[lid.x] + add;
        workgroupBarrier();
    }
    let inclusive = scan_tile[lid.x];
    if (c < p.candidates) {
        ranks[c] = inclusive - v;
    }
    if (lid.x == SCAN_BLOCK - 1u) {
        block_sums[wid.x] = inclusive;
    }
}

@compute @workgroup_size(1)
fn pt_blocks() {
    let blocks = (p.candidates + SCAN_BLOCK - 1u) / SCAN_BLOCK;
    var total = 0u;
    for (var b = 0u; b < blocks; b = b + 1u) {
        let n = block_sums[b];
        block_sums[b] = total;
        total = total + n;
    }
    block_sums[blocks] = total;
    // The instanced draw's arguments: six vertices, one instance per drawn
    // particle. Written here so the draw never waits on a read-back, which is
    // what would turn one frame's work into two.
    pt_piles(min(total, p.cap));
}

fn pt_piles(shown: u32) {
    args[0] = 6u;
    args[1] = shown;
    args[2] = 0u;
    args[3] = 0u;
    let ends = arrayLength(&args) / 4u;
    for (var i = 1u; i < ends; i = i + 1u) {
        let first = min((i - 1u) * p.pile, shown);
        args[i * 4u] = 6u;
        args[i * 4u + 1u] = min(shown - first, p.pile);
        args[i * 4u + 2u] = 0u;
        args[i * 4u + 3u] = first;
    }
}

// One particle into slot `dst` of the stream: `look` is the birth whose dice it
// looks like, and `scale` multiplies its size.
fn pt_write(
    dst: u32,
    id: vec2<u32>,
    look: vec2<u32>,
    age: f32,
    life: f32,
    speed_out: vec3<f32>,
    head: vec3<f32>,
    tail: vec3<f32>,
    scale: f32,
) {
    let lo = look.x;
    let hi = look.y;
    let u = clamp(age / life, 0.0, 1.0);
    let fast = length(speed_out);
    let size = scale * pt_jitter(p.size, p.size_jitter, pt_die(lo, hi, A_SIZE))
        * pt_curve(pt_drive(p.size_by, u, fast, lo, hi, A_RANDOM_SIZE), 0u);
    var alpha = p.colour.a
        * pt_curve(pt_drive(p.opacity_by, u, fast, lo, hi, A_RANDOM_OPACITY), CURVE_TABLE);
    // Premultiplied, and the blend to End colour is in working space.
    // == lumit_core::fx::points::colour::tint.
    let toward = pt_drive(p.colour_by, u, fast, lo, hi, A_RANDOM_COLOUR);
    var tint = p.colour.rgb + (p.end_colour.rgb - p.colour.rgb) * toward;
    if (p.ramp != 0u) {
        alpha = alpha * pt_curve(toward, 5u * CURVE_TABLE);
        tint = vec3<f32>(
            pt_curve(toward, 2u * CURVE_TABLE),
            pt_curve(toward, 3u * CURVE_TABLE),
            pt_curve(toward, 4u * CURVE_TABLE),
        );
    }
    let colour = vec4<f32>(tint * alpha, alpha);

    var rot = radians(p.rotation);
    if (p.align != 0u) {
        // In the layer's plane: a rotation is one angle in the picture the
        // sprite is stamped into, which has no depth axis to turn about.
        rot = atan2(speed_out.y, select(speed_out.x, 1.0, all(speed_out.xy == vec2<f32>(0.0)))) + rot;
    }
    // The per-particle rotation spread, from the seed hash like every
    // other die, so two sprites born together do not point the same way.
    rot = rot + (pt_die(lo, hi, A_ROTATION) - 0.5) * radians(p.rotation_jitter)
        + radians(p.spin) * age;

    let cap = p.cap;
    stream[r_pos(cap) + dst * 3u] = bitcast<u32>(head.x);
    stream[r_pos(cap) + dst * 3u + 1u] = bitcast<u32>(head.y);
    stream[r_pos(cap) + dst * 3u + 2u] = bitcast<u32>(head.z);
    stream[r_speed(cap) + dst * 3u] = bitcast<u32>(speed_out.x);
    stream[r_speed(cap) + dst * 3u + 1u] = bitcast<u32>(speed_out.y);
    stream[r_speed(cap) + dst * 3u + 2u] = bitcast<u32>(speed_out.z);
    stream[r_age(cap) + dst] = bitcast<u32>(age);
    stream[r_life(cap) + dst] = bitcast<u32>(life);
    stream[r_size(cap) + dst] = bitcast<u32>(size);
    stream[r_rot(cap) + dst] = bitcast<u32>(rot);
    stream[r_colour(cap) + dst * 2u] = pack2x16float(colour.rg);
    stream[r_colour(cap) + dst * 2u + 1u] = pack2x16float(colour.ba);
    stream[r_id(cap) + dst * 2u] = id.x;
    stream[r_id(cap) + dst * 2u + 1u] = id.y;
    stream[r_tail(cap) + dst * 3u] = bitcast<u32>(tail.x);
    stream[r_tail(cap) + dst * 3u + 1u] = bitcast<u32>(tail.y);
    stream[r_tail(cap) + dst * 3u + 2u] = bitcast<u32>(tail.z);
}

@compute @workgroup_size(64)
fn pt_scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = gid.x;
    if (c >= p.candidates) {
        return;
    }
    let cand = pt_candidate(c);
    if (!pt_is_alive(cand)) {
        return;
    }
    let blocks = (p.candidates + SCAN_BLOCK - 1u) / SCAN_BLOCK;
    let rank = ranks[c] + block_sums[c / SCAN_BLOCK];
    let total = block_sums[blocks];
    // **The cap rule**: over budget the newest `cap` by birth
    // index survive, and the same rule again at half the cap is the degradation
    // rung. Old particles vanishing early under overload is visible,
    // deterministic and the same from any scrub direction.
    if (total > p.cap && rank < total - p.cap) {
        return;
    }
    var dst = rank;
    if (total > p.cap) {
        dst = rank - (total - p.cap);
    }

    let lo = cand.birth_lo;
    let hi = cand.birth_hi;
    let age = cand.age;
    let life = cand.life;
    let l = pt_launch(lo, hi);
    if (!l.ok) {
        return;
    }
    if (p.edge == EDGE_KILL && pt_has_left(pt_bounds(), l, life, age)) {
        return;
    }
    let p0 = l.p0;
    let v0 = l.v0;
    let m = pt_integrate(p0, v0, age);
    let phase = l.phase;
    let d = pt_turbulence(p0, phase, age);
    let d_next = pt_turbulence(p0, phase, age + p.eps);
    let d_prev = pt_turbulence(p0, phase, age - p.eps);
    let speed_out = m.vel + (d_next - d_prev) / (2.0 * p.eps);

    var head = m.pos + d;
    if (p.lead != 0.0) {
        let on = max(age + p.lead, 0.0);
        head = pt_integrate(p0, v0, on).pos + pt_turbulence(p0, phase, on);
    }
    var tail = head;
    if (p.tail > 0.0) {
        // Where it was a Streak length ago — the same closed form at an earlier
        // age, never a remembered position.
        let back = max(age + p.lead - p.tail, 0.0);
        let mb = pt_integrate(p0, v0, back);
        tail = mb.pos + pt_turbulence(p0, phase, back);
    }
    if (p.edge == EDGE_WRAP) {
        // Back into the frame, the tail moved with the head so a streak
        // crossing the edge is not drawn across the whole picture.
        let w = pt_wrapped(pt_bounds(), head);
        if (p.tail > 0.0) {
            tail = vec3<f32>(tail.xy + (w.xy - head.xy), tail.z);
        } else {
            tail = w;
        }
        head = w;
    }

    pt_write(dst, vec2<u32>(lo, hi), vec2<u32>(lo, hi), age, life, speed_out, head, tail, 1.0);
}

@group(1) @binding(0) var<uniform> dp: Params;
@group(1) @binding(1) var<storage, read> dstream: array<u32>;
@group(1) @binding(2) var sprite: texture_2d<f32>;
// The picture the points were thrown at, for the alpha test above.
// Particulate binds its own input here and never reads it.
@group(1) @binding(3) var field_src: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) head: vec2<f32>,
    @location(1) @interpolate(flat) tail: vec2<f32>,
    @location(2) @interpolate(flat) colour: vec4<f32>,
    @location(3) @interpolate(flat) geom: vec4<f32>, // radius, edge, size, rotation
    @location(4) @interpolate(flat) stretch: vec2<f32>,
    @location(5) @interpolate(flat) cell: u32,
};

// One particle as it is drawn: where, how big, which colour, and the quad that
// holds it, `centre` ± `ax` × `half.x` ± its perpendicular × `half.y`.
struct Geo {
    head: vec2<f32>,
    tail: vec2<f32>,
    colour: vec4<f32>,
    geom: vec4<f32>, // radius, edge, size, rotation
    stretch: vec2<f32>,
    centre: vec2<f32>,
    ax: vec2<f32>,
    half: vec2<f32>,
};

// Particle `ii`'s head and tail through the composition's camera, each with
// how much it foreshortens.
struct Seen {
    head: vec3<f32>,
    tail: vec3<f32>,
};

fn pt_seen(ii: u32) -> Seen {
    let cap = dp.cap;
    let head3 = vec3<f32>(
        bitcast<f32>(dstream[r_pos(cap) + ii * 3u]),
        bitcast<f32>(dstream[r_pos(cap) + ii * 3u + 1u]),
        bitcast<f32>(dstream[r_pos(cap) + ii * 3u + 2u]),
    );
    let tail3 = vec3<f32>(
        bitcast<f32>(dstream[r_tail(cap) + ii * 3u]),
        bitcast<f32>(dstream[r_tail(cap) + ii * 3u + 1u]),
        bitcast<f32>(dstream[r_tail(cap) + ii * 3u + 2u]),
    );
    // Through the composition's camera: where it is seen, and how much
    // it foreshortens. The tail takes the same camera, so a streak that runs
    // towards the lens really does run towards the lens. Flat on a 2D layer, in
    // which case these are the same bits the stream holds.
    var out: Seen;
    out.head = pt_project(dp.proj0, dp.proj1, dp.proj2, dp.project, head3);
    out.tail = pt_project(dp.proj0, dp.proj1, dp.proj2, dp.project, tail3);
    return out;
}

fn pt_geo(ii: u32, head: vec2<f32>, tail: vec2<f32>, size: f32) -> Geo {
    let cap = dp.cap;
    let rot = bitcast<f32>(dstream[r_rot(cap) + ii]);
    let rg = unpack2x16float(dstream[r_colour(cap) + ii * 2u]);
    let ba = unpack2x16float(dstream[r_colour(cap) + ii * 2u + 1u]);
    let radius = size * 0.5;
    let edge = max(dp.feather * radius, 0.5);
    let stretch = vec2<f32>(
        1.0 + bitcast<f32>(dstream[r_stretch(cap) + ii * 2u]),
        1.0 + bitcast<f32>(dstream[r_stretch(cap) + ii * 2u + 1u]),
    );
    var centre = head;
    var ax = vec2<f32>(1.0, 0.0);
    var half_long = radius;
    var half_wide = radius;
    if (dp.mode == MODE_SPRITE) {
        // A square of the particle's own size, turned by its rotation; the
        // corners reach √2 of the half-side, and the fragment discards what
        // falls outside the sprite's own 0..1 square.
        ax = vec2<f32>(cos(rot), sin(rot));
        let unit = vec2<f32>(1.0, 1.0) + dp.stamp_unit;
        half_long = radius * stretch.x * unit.x;
        half_wide = radius * stretch.y * unit.y;
        // Moved so the stamp's anchor is what sits on the point, and what it
        // turns about.
        centre = head
            - ax * (dp.stamp_anchor.x * 2.0 * half_long)
            - vec2<f32>(-ax.y, ax.x) * (dp.stamp_anchor.y * 2.0 * half_wide);
    } else {
        let seg = head - tail;
        let len = length(seg);
        if (len > 1e-6) {
            ax = seg / len;
        } else if (stretch.x != 1.0 || stretch.y != 1.0) {
            // A stretched dot is an ellipse in the point's own turned frame.
            ax = vec2<f32>(cos(rot), sin(rot));
            half_long = radius * stretch.x;
            half_wide = radius * stretch.y;
        }
        centre = (head + tail) * 0.5;
        half_long = len * 0.5 + half_long;
    }
    var g: Geo;
    g.head = head;
    g.tail = tail;
    // The host Mix, folded into the source's coverage. For a premultiplied
    // `over` that is the dissolve exactly, so no second pass runs.
    let most = vec4<f32>(65504.0);
    g.colour = clamp(vec4<f32>(rg.x, rg.y, ba.x, ba.y), -most, most) * dp.mix;
    g.geom = vec4<f32>(radius, edge, size, rot);
    g.stretch = stretch;
    g.centre = centre;
    g.ax = ax;
    g.half = vec2<f32>(half_long, half_wide);
    return g;
}

fn pt_cell(ii: u32) -> u32 {
    let n = dp.sprite_count;
    if (dp.mode != MODE_SPRITE || n <= 1u) {
        return 0u;
    }
    let cap = dp.cap;
    let age = bitcast<f32>(dstream[r_age(cap) + ii]);
    let life = bitcast<f32>(dstream[r_life(cap) + ii]);
    let id = dstream[r_id(cap) + ii * 2u] ^ dstream[r_id(cap) + ii * 2u + 1u];
    let r = nc_hash01(dp.seed, A_SPRITE_FRAME, bitcast<i32>(id), 0, 0);
    var u = 0.0;
    switch dp.sprite_time {
        case 1u: { u = age * dp.sprite_rate; }
        case 2u: { u = fract(age * dp.sprite_rate); }
        case 3u: { u = select(0.0, age / life, life > 0.0); }
        case 4u: { u = r; }
        case 5u: { u = fract(r + age * dp.sprite_rate); }
        default: { return 0u; }
    }
    return min(u32(clamp(u, 0.0, 1.0) * f32(n) + 1e-4), n - 1u);
}

// One instanced quad per live particle: a capsule's bounding box for a disc or
// a streak, the sprite's own turned square for a sprite. Six vertices, two
// triangles, no vertex buffer — everything is read out of the stream by index,
// which is what makes the draw one call whatever the particle count.
@vertex
fn pt_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VsOut {
    let cap = dp.cap;
    let seen = pt_seen(ii);
    let head = seen.head.xy;
    let tail = seen.tail.xy;
    var size = bitcast<f32>(dstream[r_size(cap) + ii]) * seen.head.z;
    if (dp.field_mode != FIELD_NONE) {
        // **Rejection over the raster**: the point stands where
        // the field under it outvotes its own die. A refused point is given no
        // size, which draws nothing at all — a disc of no radius covers no
        // pixel — rather than being compacted away, because the picture is the
        // only thing this pass makes.
        let id = dstream[r_id(cap) + ii * 2u];
        let px = vec2<i32>(
            clamp(i32(floor(head.x)), 0, i32(dp.target_w) - 1),
            clamp(i32(floor(head.y)), 0, i32(dp.target_h) - 1),
        );
        let texel = textureLoad(field_src, px, 0);
        var a = texel.a;
        if (dp.field_mode == FIELD_LUMA) {
            // **Brightness, unpremultiplied and then thresholded**.
            // The picture is premultiplied, so a half-covered white pixel
            // carries half the light of a covered one and would read as grey —
            // the honest reading of "how bright is what is *there*" divides the
            // coverage back out. Threshold is then the floor and full white the
            // ceiling, so the field is a proper 0..1 chance again.
            let rgb = select(texel.rgb / texel.a, vec3<f32>(0.0), texel.a <= 0.0);
            a = clamp(
                (dot(rgb, LUMA) - dp.field_threshold) / max(1.0 - dp.field_threshold, 1e-3),
                0.0,
                1.0,
            );
        } else if (dp.field_invert != 0u) {
            a = 1.0 - a;
        }
        if (a <= nc_hash01(dp.seed, A_ACCEPT, bitcast<i32>(id), 0, 0)) {
            size = 0.0;
        }
    }
    if (size <= 0.0 && dp.probe_w == 0u) {
        var none: VsOut;
        none.clip = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        return none;
    }
    let g = pt_geo(ii, head, tail, size);

    // The two triangles' corners in the quad's own frame, −1..1 each way.
    var corner = vec2<f32>(-1.0, -1.0);
    if (vi == 1u || vi == 4u) { corner = vec2<f32>(1.0, -1.0); }
    if (vi == 2u || vi == 3u) { corner = vec2<f32>(-1.0, 1.0); }
    if (vi == 5u) { corner = vec2<f32>(1.0, 1.0); }

    let ay = vec2<f32>(-g.ax.y, g.ax.x);
    // A pixel of slack all round: coverage is measured at pixel centres, and a
    // quad that stops exactly on the edge would clip the ramp that softens it.
    var reach = corner * g.half;
    let shown = vec2<f32>(1.0, 1.0) + dp.stamp_uv;
    if (dp.mode == MODE_SPRITE && dp.part_w != 0u && all(shown > vec2<f32>(0.0)) && all(g.half > vec2<f32>(0.0))) {
        let whole = vec2<f32>(dp.sprite_w, dp.sprite_h);
        let low = vec2<f32>(f32(dp.part_x) - 1.0, f32(dp.part_y) - 1.0) / whole;
        let high = low + vec2<f32>(f32(dp.part_w) + 2.0, f32(dp.part_h) + 2.0) / whole;
        let side = select(low, high, corner > vec2<f32>(0.0));
        reach = clamp((side - vec2<f32>(0.5, 0.5)) / shown * 2.0, vec2<f32>(-1.0), vec2<f32>(1.0)) * g.half;
    }
    let px = g.centre + g.ax * (reach.x + corner.x) + ay * (reach.y + corner.y);

    var out: VsOut;
    out.clip = vec4<f32>(
        px.x / dp.target_w * 2.0 - 1.0,
        1.0 - px.y / dp.target_h * 2.0,
        0.0,
        1.0,
    );
    out.head = head;
    out.tail = tail;
    out.colour = g.colour;
    out.geom = g.geom;
    out.stretch = g.stretch;
    out.cell = pt_cell(ii);
    if (dp.probe_w != 0u) {
        // One whole pixel per point, by index, white if the point stood.
        let cell = vec2<f32>(f32(ii % dp.probe_w), f32(ii / dp.probe_w));
        let at = cell + corner * 0.5 + vec2<f32>(0.5, 0.5);
        out.clip = vec4<f32>(
            at.x / f32(dp.probe_w) * 2.0 - 1.0,
            1.0 - at.y / f32(dp.probe_h) * 2.0,
            0.0,
            1.0,
        );
        out.head = cell + vec2<f32>(0.5, 0.5);
        out.tail = out.head;
        out.colour = vec4<f32>(select(0.0, 1.0, size > 0.0));
        if (dp.field_mode == FIELD_NONE) {
            // No test to answer, so the pixel carries the field's own colour
            // under the point.
            let at_px = vec2<i32>(
                clamp(i32(floor(head.x)), 0, i32(dp.target_w) - 1),
                clamp(i32(floor(head.y)), 0, i32(dp.target_h) - 1),
            );
            out.colour = textureLoad(field_src, at_px, 0);
        }
        out.geom = vec4<f32>(8.0, 1.0, 1.0, 0.0);
        out.stretch = vec2<f32>(1.0, 1.0);
    }
    return out;
}

// == lumit_core::fx::points::seg_distance.
fn pt_seg_distance(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let e = b - a;
    let len2 = dot(e, e);
    var t = 0.0;
    if (len2 > 0.0) {
        t = clamp(dot(q - a, e) / len2, 0.0, 1.0);
    }
    return length(q - a - e * t);
}

// == lumit_core::fx::points::sprite_tap. Four loads and three lerps rather than
// a sampler call: a hardware sampler's filtering precision is the driver's
// business, and this is compared against the CPU's own arithmetic.
fn pt_texel(at: vec2<i32>) -> vec4<f32> {
    let q = at - vec2<i32>(dp.part_x, dp.part_y);
    if (dp.part_w != 0u && (q.x < 0 || q.y < 0 || q.x >= i32(dp.part_w) || q.y >= i32(dp.part_h))) {
        return vec4<f32>(0.0);
    }
    return textureLoad(sprite, q, 0);
}

fn pt_sprite_tap(u: f32, v: f32, cell: u32) -> vec4<f32> {
    let last = vec2<f32>(max(dp.sprite_w - 1.0, 0.0), max(dp.sprite_h - 1.0, 0.0));
    let xy = clamp(vec2<f32>(u * dp.sprite_w - 0.5, v * dp.sprite_h - 0.5), vec2<f32>(0.0), last);
    let base = floor(xy);
    let f = xy - base;
    let i0 = vec2<i32>(base);
    let i1 = vec2<i32>(min(base + vec2<f32>(1.0), last));
    let cols = max(dp.sprite_cols, 1u);
    let o = vec2<i32>(i32(cell % cols) * i32(dp.sprite_w), i32(cell / cols) * i32(dp.sprite_h));
    let a = pt_texel(vec2<i32>(i0.x, i0.y) + o);
    let b = pt_texel(vec2<i32>(i1.x, i0.y) + o);
    let c = pt_texel(vec2<i32>(i0.x, i1.y) + o);
    let d = pt_texel(vec2<i32>(i1.x, i1.y) + o);
    let top = a + (b - a) * f.x;
    let bot = c + (d - c) * f.x;
    return top + (bot - top) * f.y;
}

@fragment
fn pt_fs(v: VsOut) -> @location(0) vec4<f32> {
    // `@builtin(position)` with no multisampling is the pixel's own centre,
    // which is exactly where the CPU reference measures coverage.
    return pt_cover(v.clip.xy, v);
}

// What one particle, as the vertex stage hands it on, lays on the pixel whose
// centre is `q`, premultiplied. `v.clip` is not read.
fn pt_cover(q: vec2<f32>, v: VsOut) -> vec4<f32> {
    let radius = v.geom.x;
    if (dp.mode == MODE_SPRITE) {
        let size = v.geom.z;
        let rot = v.geom.w;
        let dxy = q - v.head;
        let s = sin(rot);
        let c = cos(rot);
        let local = vec2<f32>(dxy.x * c + dxy.y * s, -dxy.x * s + dxy.y * c);
        let unit = vec2<f32>(1.0, 1.0) + dp.stamp_unit;
        let uv = local / (size * v.stretch * unit) + vec2<f32>(0.5, 0.5) + dp.stamp_anchor;
        // Outside the sprite's own square contributes nothing — and nothing,
        // under a premultiplied `over`, is a transparent black fragment. No
        // `discard`: the blend already leaves the picture untouched, and a
        // discarded fragment and a zero one are the same pixel.
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
        // Rounded corners, measured on the stamp of a point whose size is 100
        // so they turn and scale with it.
        var cover = 1.0;
        if (dp.stamp_corner > 0.0) {
            let b = 50.0 * unit;
            let r = min(dp.stamp_corner, min(b.x, b.y));
            let d = abs(uv - vec2<f32>(0.5, 0.5)) * 100.0 * unit - (b - vec2<f32>(r, r));
            if (d.x > 0.0 && d.y > 0.0) {
                // Half a pixel of ramp, as a disc's edge has.
                let px = size * min(v.stretch.x, v.stretch.y) / 100.0;
                cover = clamp((r - length(d)) * px + 0.5, 0.0, 1.0);
            }
        }
        // More or less of the picture across the stamp. Past the picture's
        // own edge the stamp is empty.
        let at = uv + (uv - vec2<f32>(0.5, 0.5)) * dp.stamp_uv;
        if (at.x < 0.0 || at.x > 1.0 || at.y < 0.0 || at.y > 1.0) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
        // Both are premultiplied, so the tint is the plain product.
        return pt_sprite_tap(at.x, at.y, v.cell) * v.colour * cover;
    }
    if (v.stretch.x != 1.0 || v.stretch.y != 1.0) {
        // The ellipse of a stretched dot, measured in its own turned frame.
        let rot = v.geom.w;
        let dxy = q - v.head;
        let s = sin(rot);
        let c = cos(rot);
        let local = vec2<f32>(dxy.x * c + dxy.y * s, -dxy.x * s + dxy.y * c) / v.stretch;
        let oval = (radius - length(local)) * min(v.stretch.x, v.stretch.y) / v.geom.y;
        return v.colour * clamp(oval, 0.0, 1.0);
    }
    let far = pt_seg_distance(q, v.tail, v.head);
    var cov = clamp((radius - far) / v.geom.y, 0.0, 1.0);
    // == lumit_core::fx::points::capsule_cover. A capsule under 2 px wide is
    // measured as the share of the pixel its width fills, so a 1 px line lying
    // between two pixel rows puts half its light in each and does not vanish.
    // A dot, and anything 2 px wide or more, keeps the soft edge above.
    if (radius < 1.0 && (v.tail.x != v.head.x || v.tail.y != v.head.y)) {
        let boxed = min(clamp(radius + 0.5 - far, 0.0, 1.0), 2.0 * radius);
        let blend = clamp(2.0 * radius - 1.0, 0.0, 1.0);
        cov = boxed + (cov - boxed) * blend;
    }
    return v.colour * cov;
}

// ---------------------------------------------------------- Particle blend
//
// Particles that combine by any mode but Normal meet each other on a layer of
// their own, which then goes over the picture as one. Add is the card's own
// blending, into a clear texture. Every other mode needs the colour already
// there, which the card's blending cannot read, so it is worked out here
// instead, a tile of the frame at a time:
//
//  1. `pt_prep`: each drawn particle as the vertex stage would hand it on,
//     and how many tiles its quad reaches.
//  2. a prefix sum over those counts, so each particle knows where its own
//     run of (tile, particle) pairs goes.
//  3. `pt_emit`: the pairs, in birth order.
//  4. two passes of a stable radix sort on the tile, eight bits each, so each
//     tile's particles end up side by side and still in birth order.
//  5. `pt_ranges`: where each tile's run starts and ends.
//  6. `pt_tile`: a workgroup a tile, laying its particles on each pixel one
//     after another by the W3C formula.
//
// No atomics anywhere: every slot is a function of the birth order, so the
// picture is the same however the card schedules it. Past `pair_max` pairs
// the oldest particles are left off this layer, the cap rule again.

// The indirect draw's arguments; word 1 is how many particles are drawn.
@group(2) @binding(0) var<storage, read> targs: array<u32>;
// Five rows a particle: head and tail, colour, geom, stretch, and the quad's
// box as `(left, top, right, bottom)`.
@group(2) @binding(1) var<storage, read_write> prep: array<vec4<f32>>;
@group(2) @binding(2) var tile_out: texture_storage_2d<rgba16float, write>;
// (tile, particle) pairs, sorted from one into the other and back.
@group(2) @binding(3) var<storage, read_write> pairs_src: array<vec2<u32>>;
@group(2) @binding(4) var<storage, read_write> pairs_dst: array<vec2<u32>>;
// A few words of counts, then the numbers being summed, then their block
// sums. Once the sort is done the numbers' place holds each tile's run.
@group(2) @binding(5) var<storage, read_write> scan: array<u32>;
// Either layer, read by the pass that lays it over the picture.
@group(2) @binding(6) var layer_tex: texture_2d<f32>;
// What the tiles start from: the copies already laid by an earlier run of
// Clone to points, or one clear pixel when there is none.
@group(2) @binding(7) var tile_base: texture_2d<f32>;

const PREP: u32 = 5u;
const TILE: u32 = 16u;
const LANES: u32 = 256u;
const CTL_DRAWN: u32 = 0u;
const CTL_PAIRS: u32 = 1u;
const CTL_BLOCKS: u32 = 2u;
const CTL_LEN: u32 = 3u;
const CTL_TOTAL: u32 = 4u;
const DATA: u32 = 16u;
// A pair left off: sorted to the end, and no tile's.
const NO_TILE: u32 = 0xffffu;

// == lumit_core::fx::points::blend_over: `s` laid on `b`, both
// premultiplied, by layer blend mode `mode`.
fn pt_blend_over(mode: u32, b: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    let cb = select(vec3<f32>(0.0), b.rgb / b.a, b.a > 0.0);
    let cs = select(vec3<f32>(0.0), s.rgb / s.a, s.a > 0.0);
    let mixed = blend_pixel(mode, vec4<f32>(cb, 1.0), vec4<f32>(cs, 1.0)).rgb;
    return vec4<f32>(
        s.rgb * (1.0 - b.a) + b.rgb * (1.0 - s.a) + s.a * b.a * mixed,
        s.a + b.a - s.a * b.a,
    );
}

fn pt_tile_px() -> u32 {
    return TILE * dp.tile_scale;
}

fn pt_tiles() -> vec2<u32> {
    let size = vec2<u32>(u32(dp.target_w), u32(dp.target_h));
    return (size + vec2<u32>(pt_tile_px() - 1u)) / pt_tile_px();
}

// The tiles a box reaches, `(x0, y0, x1, y1)` inclusive, or `x1 < x0` for
// none.
fn pt_rect(b: vec4<f32>) -> vec4<i32> {
    let n = vec2<i32>(pt_tiles());
    let tp = f32(pt_tile_px());
    if (b.z < b.x || b.z < 0.0 || b.w < 0.0 || b.x >= dp.target_w || b.y >= dp.target_h) {
        return vec4<i32>(0, 0, -1, -1);
    }
    let lo = clamp(vec2<i32>(floor(b.xy / tp)), vec2<i32>(0), n - 1);
    let hi = clamp(vec2<i32>(floor(b.zw / tp)), vec2<i32>(0), n - 1);
    return vec4<i32>(lo, hi);
}

fn pt_sums_at() -> u32 {
    return DATA + dp.scan_len;
}

@compute @workgroup_size(64)
fn pt_prep(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    let drawn = min(targs[1], dp.cap);
    if (i >= drawn) {
        return;
    }
    if (i == 0u) {
        scan[CTL_DRAWN] = drawn;
        scan[CTL_LEN] = drawn;
    }
    let seen = pt_seen(i);
    let size = bitcast<f32>(dstream[r_size(dp.cap) + i]) * seen.head.z;
    let g = pt_geo(i, seen.head.xy, seen.tail.xy, size);
    let ay = vec2<f32>(-g.ax.y, g.ax.x);
    let reach = abs(g.ax) * (g.half.x + 1.0) + abs(ay) * (g.half.y + 1.0);
    var bbox = vec4<f32>(g.centre - reach, g.centre + reach);
    // == the CPU's skip: no size or no colour lays nothing anywhere.
    if (g.geom.x <= 0.0 || g.colour.a <= 0.0) {
        bbox = vec4<f32>(1.0, 1.0, 0.0, 0.0);
    }
    let at = i * PREP;
    prep[at] = vec4<f32>(g.head, g.tail);
    prep[at + 1u] = g.colour;
    prep[at + 2u] = g.geom;
    prep[at + 3u] = vec4<f32>(g.stretch, f32(pt_cell(i)), 0.0);
    prep[at + 4u] = bbox;
    let r = pt_rect(bbox);
    var n = 0u;
    if (r.z >= r.x) {
        n = u32((r.z - r.x + 1) * (r.w - r.y + 1));
    }
    scan[DATA + i] = n;
}

var<workgroup> lanes: array<u32, LANES>;
var<workgroup> lanes_uniform: u32;

// The prefix sum, in three steps: each block of 256 on its own, the blocks'
// totals one after another, then each block's offset added back.
@compute @workgroup_size(256)
fn pt_scan_block(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let len = scan[CTL_LEN];
    let i = gid.x;
    var v = 0u;
    if (i < len) {
        v = scan[DATA + i];
    }
    lanes[li] = v;
    workgroupBarrier();
    for (var off = 1u; off < LANES; off = off * 2u) {
        var add = 0u;
        if (li >= off) {
            add = lanes[li - off];
        }
        workgroupBarrier();
        lanes[li] = lanes[li] + add;
        workgroupBarrier();
    }
    if (i < len) {
        scan[DATA + i] = lanes[li] - v;
    }
    if (li == LANES - 1u) {
        scan[pt_sums_at() + wid.x] = lanes[li];
    }
}

@compute @workgroup_size(1)
fn pt_scan_sums() {
    let blocks = (scan[CTL_LEN] + LANES - 1u) / LANES;
    var total = 0u;
    for (var b = 0u; b < blocks; b = b + 1u) {
        let n = scan[pt_sums_at() + b];
        scan[pt_sums_at() + b] = total;
        total = total + n;
    }
    scan[CTL_TOTAL] = total;
}

@compute @workgroup_size(256)
fn pt_scan_add(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i < scan[CTL_LEN]) {
        scan[DATA + i] = scan[DATA + i] + scan[pt_sums_at() + i / LANES];
    }
}

// Each particle's pairs, in birth order and then row by row across its tiles.
// Past `pair_max` the oldest whole particles are left off, their places
// marked as no tile's.
@compute @workgroup_size(64)
fn pt_emit(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= scan[CTL_DRAWN]) {
        return;
    }
    let total = scan[CTL_TOTAL];
    let kept = min(total, dp.pair_max);
    let skip = total - kept;
    if (i == 0u) {
        let blocks = (kept + LANES - 1u) / LANES;
        scan[CTL_PAIRS] = kept;
        scan[CTL_BLOCKS] = blocks;
        scan[CTL_LEN] = blocks * LANES;
    }
    let first = scan[DATA + i];
    let r = pt_rect(prep[i * PREP + 4u]);
    if (r.z < r.x) {
        return;
    }
    let whole = first >= skip;
    var k = first;
    for (var y = r.y; y <= r.w; y = y + 1) {
        for (var x = r.x; x <= r.z; x = x + 1) {
            if (k >= skip) {
                var pair = vec2<u32>(NO_TILE, i);
                if (whole) {
                    pair.x = u32(y) * pt_tiles().x + u32(x);
                }
                pairs_src[k - skip] = pair;
            }
            k = k + 1u;
        }
    }
}

// One radix pass, eight bits of the tile at `shift`: how many of each digit
// every block of 256 pairs holds, then where each pair goes, stable within its
// block because a lane counts only the lanes before it.
fn pt_digit(i: u32, shift: u32) -> u32 {
    if (i >= scan[CTL_PAIRS]) {
        return LANES;
    }
    return (pairs_src[i].x >> shift) & 0xffu;
}

fn pt_hist(li: u32, block: u32, shift: u32) {
    if (li == 0u) {
        lanes_uniform = scan[CTL_BLOCKS];
    }
    let blocks = workgroupUniformLoad(&lanes_uniform);
    if (block >= blocks) {
        return;
    }
    lanes[li] = pt_digit(block * LANES + li, shift);
    workgroupBarrier();
    var n = 0u;
    for (var j = 0u; j < LANES; j = j + 1u) {
        if (lanes[j] == li) {
            n = n + 1u;
        }
    }
    scan[DATA + li * blocks + block] = n;
}

fn pt_place(li: u32, block: u32, shift: u32) {
    if (li == 0u) {
        lanes_uniform = scan[CTL_BLOCKS];
    }
    let blocks = workgroupUniformLoad(&lanes_uniform);
    if (block >= blocks) {
        return;
    }
    let i = block * LANES + li;
    let digit = pt_digit(i, shift);
    lanes[li] = digit;
    workgroupBarrier();
    if (digit == LANES) {
        return;
    }
    var rank = 0u;
    for (var j = 0u; j < li; j = j + 1u) {
        if (lanes[j] == digit) {
            rank = rank + 1u;
        }
    }
    pairs_dst[scan[DATA + digit * blocks + block] + rank] = pairs_src[i];
}

@compute @workgroup_size(256)
fn pt_hist_lo(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>) {
    pt_hist(li, wid.x, 0u);
}

@compute @workgroup_size(256)
fn pt_hist_hi(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>) {
    pt_hist(li, wid.x, 8u);
}

@compute @workgroup_size(256)
fn pt_place_lo(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>) {
    pt_place(li, wid.x, 0u);
}

@compute @workgroup_size(256)
fn pt_place_hi(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>) {
    pt_place(li, wid.x, 8u);
}

// Each tile's run of the sorted pairs, `[start, end)`, nought for none.
@compute @workgroup_size(256)
fn pt_ranges_clear(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = pt_tiles();
    if (gid.x < n.x * n.y) {
        scan[DATA + gid.x * 2u] = 0u;
        scan[DATA + gid.x * 2u + 1u] = 0u;
    }
}

@compute @workgroup_size(256)
fn pt_ranges(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    let pairs = scan[CTL_PAIRS];
    if (i >= pairs) {
        return;
    }
    let t = pairs_src[i].x;
    if (t == NO_TILE) {
        return;
    }
    if (i == 0u || pairs_src[i - 1u].x != t) {
        scan[DATA + t * 2u] = i;
    }
    if (i + 1u == pairs || pairs_src[i + 1u].x != t) {
        scan[DATA + t * 2u + 1u] = i + 1u;
    }
}

// A workgroup a tile, and each lane its share of the tile's pixels: the
// tile's particles laid on one after another, in birth order.
@compute @workgroup_size(16, 16)
fn pt_tile(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let n = pt_tiles();
    let t = wid.y * n.x + wid.x;
    let start = scan[DATA + t * 2u];
    let end = scan[DATA + t * 2u + 1u];
    let m = dp.tile_scale;
    for (var sy = 0u; sy < m; sy = sy + 1u) {
        for (var sx = 0u; sx < m; sx = sx + 1u) {
            let px = wid.xy * pt_tile_px() + (lid.xy * m + vec2<u32>(sx, sy));
            if (px.x >= u32(dp.target_w) || px.y >= u32(dp.target_h)) {
                continue;
            }
            let q = vec2<f32>(px) + vec2<f32>(0.5, 0.5);
            var acc = vec4<f32>(0.0);
            let base = textureDimensions(tile_base);
            if (px.x < base.x && px.y < base.y) {
                acc = textureLoad(tile_base, vec2<i32>(px), 0);
            }
            for (var k = start; k < end; k = k + 1u) {
                let at = pairs_src[k].y * PREP;
                var v: VsOut;
                let ends = prep[at];
                v.head = ends.xy;
                v.tail = ends.zw;
                v.colour = prep[at + 1u];
                v.geom = prep[at + 2u];
                v.stretch = prep[at + 3u].xy;
                v.cell = u32(prep[at + 3u].z);
                let s = pt_cover(q, v);
                if (s.a > 0.0 || s.r > 0.0 || s.g > 0.0 || s.b > 0.0) {
                    acc = pt_blend_over(dp.blend, acc, s);
                }
            }
            textureStore(tile_out, vec2<i32>(px), acc);
        }
    }
}

@vertex
fn pt_full_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// The particles' layer, premultiplied, for the card to lay over the picture.
@fragment
fn pt_finish(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(layer_tex, vec2<i32>(pos.xy), 0);
}
