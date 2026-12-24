// The lens flare's splat deposit and resolve.
//
// # Why this is a compute pass and not the blender
//
// Every ray's flux is deposited over a small footprint, and a bright pixel
// takes contributions from thousands of them. Until this pass, that summing
// was done by the raster blender, additively, straight into the flare buffer —
// which is `WORKING_FORMAT`, `Rgba16Float`. Adding a small increment to a large
// fp16 running sum loses anything below half an ULP of the sum, and that is a
// *systematic* loss rather than jitter that cancels: the brighter the pixel,
// the more of each further contribution disappears. Measured against the f32
// CPU reference the middle of the frame came out 4.5% dim, growing with the
// number of contributions per pixel.
//
// So the sum is accumulated at far higher precision, in a storage buffer, and
// written to the fp16 texture once at the end — one rounding instead of
// thousands. The texture stays fp16: a single stored value has precision to
// spare, and it was only ever the accumulation that was short.
//
// # Why the sum is fixed point, and not f32
//
// WGSL has no float atomics. The obvious substitute is a compare-and-swap loop
// over the f32's bit pattern, and it is exact per add — but the *order* of the
// adds is whatever the threads race to, and float addition is not associative,
// so the same document renders two different pictures. The bit-stability
// rule exists precisely to stop that, and CI caught it: "an area source must
// be bit-stable too".
//
// Integer addition IS associative and commutative, so `atomicAdd` on a u32
// gives a sum that does not depend on the order at all. The accumulator is
// therefore fixed point: every deposit is rounded up or down by a fixed chance,
// so faint ones aren't lost, and added exactly. That is **unbiased**, where
// the fp16 blender's was a systematic truncation of everything under half an
// ULP of a large running sum — so this is better precision where it mattered,
// as well as reproducible, which the float version was not.
//
// Radiance is never negative (a deposit is `peak * k`, both non-negative), so
// the sign bit is spare range rather than a missing case.
//
// `Rgba32Float` blending would have been the other way to get f32 sums, and it
// needs `FLOAT32_BLENDABLE` — not universally available, so it would either
// raise the hardware floor or make the picture differ by machine, which is the
// same determinism problem from the other end.
//
// `deposit` runs one workgroup per eight by eight patch of rays. Neighbouring
// rays land beside each other, so a patch sums into its own small tile first
// and adds each pixel of it to the shared buffer once. The integers are the
// same ones either way, so which path a patch takes cannot change the sum.
// Its footprint arithmetic is lumit_core's `ray_axes` and `splat_ray`.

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
    cells_x: u32,
    cells_y: u32,
    shear: vec4<f32>,
};

struct Dims {
    // The flare buffer's width and height in pixels, how many lights the
    // frame has, and how many pyramid levels the accumulator holds. No
    // level table: FXC cannot dynamically index a uniform array without
    // unrolling every loop that touches it (it refused), and none is needed —
    // level l is `ceil(raster / 2^l)` on both axes, which `level_dim` computes
    // below, exactly as the Rust twin sizes the buffer (iterated ceil-halving
    // and the closed form agree).
    head: vec4<u32>,
    // [combos, first combo, first light, ray stride] and
    // [bands, windows a light, lights, stride to a ray's second record].
    batch: vec4<u32>,
    table: vec4<u32>,
};

fn level_dim(n: u32, level: u32) -> u32 {
    return (n + (1u << level) - 1u) >> level;
}

// Pixel offset of level `level` in the accumulator: the sizes of every
// level before it. At most eleven iterations of plain arithmetic.
fn level_offset(level: u32) -> u32 {
    var off = 0u;
    for (var k = 0u; k < level; k = k + 1u) {
        off = off + level_dim(dims.head.x, k) * level_dim(dims.head.y, k);
    }
    return off;
}

@group(0) @binding(0) var<storage, read> rays: array<Ray>;
// The fixed-point accumulator, three channels per pixel, laid out
// `(y * w + x) * 3 + channel`.
@group(0) @binding(1) var<storage, read_write> accum: array<atomic<u32>>;
@group(0) @binding(2) var<uniform> dims: Dims;
@group(0) @binding(3) var out_tex: texture_storage_2d<rgba16float, write>;
@group(0) @binding(4) var<storage, read> accum_in: array<u32>;
@group(0) @binding(5) var<storage, read> windows: array<Window>;
@group(0) @binding(6) var<storage, read> lights: array<Light>;

// Fixed-point steps in one unit of radiance. Spelled in the Rust twin too and
// pinned against this text by test.
//
// **Sized from what the buffer actually holds, not from a guess.** Measured on
// the bundled default, the flare buffer peaks at 0.042 and its median lit pixel
// is 0.0028. A coarser level's splats are wider, so its steps are finer.
// The first choice was 2^18, whose ceiling of 16384 was four hundred thousand
// times the peak: range spent on headroom no frame will ever use, paid for in
// resolution exactly where the picture is dark and banding shows. 2^24 keeps
// a ceiling of 256 — still six thousand times the measured peak, and a
// thousand times it at four-fold intensity — while the quantum falls to 6e-8,
// which is a fifty-thousandth of the median lit pixel.
//
// **Above the ceiling the sum wraps**, not saturates: `atomicAdd` has no
// saturating form, and detecting the overflow would need a compare-and-swap,
// which is the order dependence this design exists to avoid. A test measures
// the reference's brightest pixel against the ceiling so the margin is watched
// rather than assumed.
const ACCUM_SCALE: f32 = 16777216.0;
// The clamp on ONE deposit, which is a different job: it keeps an infinity out
// of the cast, whose result would otherwise be an arbitrary integer.
const ACCUM_MAX: f32 = 4294967040.0;

// The quadratic B-spline in units of one grid step — lumit_core's `bspline_q`.
// A partition of unity like the tent, but C1: no crease where one cell meets
// the next, which is the artefact the earlier tent still left on screen.
fn bspline_q(t: f32) -> f32 {
    let a = abs(t);
    if (a <= 0.5) {
        return 0.75 - a * a;
    }
    let e = 1.5 - a;
    return 0.5 * e * e;
}

// Widest kernel span, px, a splat deposits at full resolution —
// past this it moves to a coarser pyramid level while it stays at least
// DEPOSIT_THIN_PX across there, and past DEPOSIT_SPAN_MAX_PX whatever its
// width. The twins of lumit_core's constants, pinned by test.
const DEPOSIT_SPAN_PX: f32 = 8.0;
const DEPOSIT_THIN_PX: f32 = 4.0;
const DEPOSIT_SPAN_MAX_PX: f32 = 24.0;
const DEPOSIT_FADE_PX: f32 = 4.0;

// Shortest half-axis a splat's footprint may have, px — the anti-alias
// floor. Must equal lumit_core's `MIN_SPLAT_AXIS_PX` (pinned by test).
const MIN_SPLAT_AXIS_PX: f32 = 0.75;
// Floor on a ray's landed footprint as a fraction of its launch cell — the
// caustic density cap. Must equal lumit_core's `MIN_AREA_FRAC` (same test).
const MIN_AREA_FRAC: f32 = 0.003;

// One axis of the footprint: the LONGER one-sided difference where both
// neighbours live (under an area source the two sides disagree by design,
// and averaging them let a splat collapse between two wide gaps),
// one-sided where only one survives, absent where neither does.
struct Step {
    v: vec2<f32>,
    room: vec2<f32>,
    ok: bool,
};

fn axis_diff(lo: u32, here: u32, hi: u32, lo_ok: bool, hi_ok: bool) -> Step {
    var out: Step;
    let lo_on = lo_ok && near[lo].z >= 0.0;
    let hi_on = hi_ok && near[hi].z >= 0.0;
    let lov = near[here].xy - near[lo].xy;
    let hiv = near[hi].xy - near[here].xy;
    out.ok = lo_on || hi_on;
    if (hi_on && !(lo_on && dot(lov, lov) > dot(hiv, hiv))) {
        out.v = hiv;
        out.room = vec2<f32>(near[hi].w, near_iris[hi]) - vec2<f32>(near[here].w, near_iris[here]);
    } else if (lo_on) {
        out.v = lov;
        out.room = vec2<f32>(near[here].w, near_iris[here]) - vec2<f32>(near[lo].w, near_iris[lo]);
    }
    return out;
}

const HOUSING_FADE: f32 = 0.05;
const HOUSING_SPREAD: f32 = 0.01118;

fn housing(room: f32, wide: f32) -> f32 {
    let t = clamp(0.5 + (room / HOUSING_FADE - 0.5) / wide, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn softened(spread: f32) -> f32 {
    return sqrt(1.0 + spread / (HOUSING_SPREAD * HOUSING_SPREAD));
}

struct Rim {
    room: f32,
    ways: vec4<f32>,
};

// The anti-alias floor on one axis, direction preserved.
fn floor_axis(a: vec2<f32>, fallback: vec2<f32>) -> vec2<f32> {
    let len = sqrt(a.x * a.x + a.y * a.y);
    if (len < 1e-6) {
        return fallback;
    }
    if (len < MIN_SPLAT_AXIS_PX) {
        return a * (MIN_SPLAT_AXIS_PX / len);
    }
    return a;
}

const TILE: u32 = 32u;

struct Splat {
    centre: vec2<f32>,
    a1: vec2<f32>,
    a2: vec2<f32>,
    peak: vec3<f32>,
    level: u32,
    room: f32,
    slope: vec2<f32>,
    wide: f32,
    live: bool,
};

var<workgroup> near: array<vec4<f32>, 100>;
var<workgroup> near_iris: array<f32, 100>;
var<workgroup> tile: array<atomic<u32>, 3072>;
var<workgroup> finest: atomic<u32>;
var<workgroup> box_x0: atomic<i32>;
var<workgroup> box_y0: atomic<i32>;
var<workgroup> box_x1: atomic<i32>;
var<workgroup> box_y1: atomic<i32>;

fn level_of(a1: vec2<f32>, a2: vec2<f32>, det: f32, fade: f32) -> u32 {
    let ext = 3.0 * (abs(a1) + abs(a2));
    var span = 2.0 * max(ext.x, ext.y);
    let thin2 = 36.0 * det * det;
    let long2 = max(dot(a1, a1), dot(a2, a2));
    var floor2 = DEPOSIT_THIN_PX * DEPOSIT_THIN_PX * 4.0 * long2;
    var level = 0u;
    var texels = fade;
    while (level + 1u < dims.head.w
        && (span > DEPOSIT_SPAN_MAX_PX
            || (span > DEPOSIT_SPAN_PX && thin2 >= floor2 && texels >= DEPOSIT_FADE_PX))) {
        span = span * 0.5;
        texels = texels * 0.5;
        floor2 = floor2 * 4.0;
        level = level + 1u;
    }
    return level;
}

fn box_of(s: Splat, level: u32) -> vec4<i32> {
    let k = 1.0 / f32(1u << level);
    let ext = 3.0 * (abs(s.a1) + abs(s.a2)) * k;
    let c = s.centre * k;
    let last = vec2<f32>(
        f32(level_dim(dims.head.x, level)) - 1.0,
        f32(level_dim(dims.head.y, level)) - 1.0,
    );
    let lo = clamp(floor(c - ext), vec2<f32>(0.0), last + vec2<f32>(1.0));
    let hi = clamp(ceil(c + ext), vec2<f32>(-1.0), last);
    return vec4<i32>(vec2<i32>(lo), vec2<i32>(hi));
}

struct Spread {
    a1: vec2<f32>,
    a2: vec2<f32>,
    det: f32,
    grown: f32,
};

fn widened(s: Spread, reach: vec2<f32>) -> Spread {
    let along = vec2<f32>(
        reach.x * s.a2.y - reach.y * s.a2.x,
        reach.y * s.a1.x - reach.x * s.a1.y,
    ) / s.det;
    let grown = sqrt(1.0 + dot(along, along));
    var out: Spread;
    out.a1 = s.a1 + reach * (along.x / (grown + 1.0));
    out.a2 = s.a2 + reach * (along.y / (grown + 1.0));
    out.det = s.det * grown;
    out.grown = grown;
    return out;
}

fn cut(s_in: Splat, s_det: f32, a: Rim, b: Rim, g1: vec2<f32>, g2: vec2<f32>, m: vec4<f32>) -> Splat {
    var s = s_in;
    let pa = housing(a.room, softened(dot(a.ways, a.ways)));
    let pb = housing(b.room, softened(dot(b.ways, b.ways)));
    var rim = b;
    if (pa <= pb) {
        rim = a;
    }
    s.peak = s.peak * max(pa, pb);
    let c = rim.ways.x * g1 + rim.ways.y * g2 + rim.ways.z * m.xy + rim.ways.w * m.zw;
    s.slope = vec2<f32>(c.x * s.a2.y - c.y * s.a2.x, c.y * s.a1.x - c.x * s.a1.y) / s_det;
    s.wide = softened(max(dot(rim.ways, rim.ways) - dot(s.slope, s.slope), 0.0));
    s.room = rim.room;
    let most = 3.0 * (abs(s.slope.x) + abs(s.slope.y));
    s.live = s.room + most + 0.5 * HOUSING_FADE * (s.wide - 1.0) > 0.0;
    return s;
}

fn fade_px(s: Splat, det: f32) -> f32 {
    let most = 3.0 * (abs(s.slope.x) + abs(s.slope.y));
    if (s.wide <= 0.0 || s.room - most >= 0.5 * HOUSING_FADE * (s.wide + 1.0)) {
        return 1e30;
    }
    let across = vec2<f32>(
        s.slope.x * s.a2.y - s.slope.y * s.a1.y,
        s.slope.y * s.a1.x - s.slope.x * s.a2.x,
    );
    return HOUSING_FADE * s.wide * abs(det) / max(length(across), 1e-9);
}

fn footprint(
    lid: vec2<u32>,
    first: vec2<bool>,
    last: vec2<bool>,
    drift: vec2<f32>,
    more: Ray,
    soft: bool,
    colour: vec3<f32>,
    cell_area: f32,
    cap_area: f32,
) -> Splat {
    var s: Splat;
    let at = (lid.y + 1u) * 10u + lid.x + 1u;
    let here = near[at].xy;
    let ax = axis_diff(at - 1u, at, at + 1u, !first.x, !last.x);
    let ay = axis_diff(at - 10u, at, at + 10u, !first.y, !last.y);
    var a1 = vec2<f32>(MIN_SPLAT_AXIS_PX, 0.0);
    var a2 = vec2<f32>(0.0, MIN_SPLAT_AXIS_PX);
    if (ax.ok && ay.ok) {
        a1 = ax.v / 2.0;
        a2 = ay.v / 2.0;
    } else if (ax.ok) {
        let len = max(length(ax.v), 1e-6);
        a1 = ax.v / 2.0;
        a2 = vec2<f32>(-ax.v.y, ax.v.x) / len * MIN_SPLAT_AXIS_PX;
    } else if (ay.ok) {
        let len = max(length(ay.v), 1e-6);
        a1 = vec2<f32>(-ay.v.y, ay.v.x) / len * MIN_SPLAT_AXIS_PX;
        a2 = ay.v / 2.0;
    }
    a1 = floor_axis(a1, vec2<f32>(MIN_SPLAT_AXIS_PX, 0.0));
    a2 = floor_axis(a2, vec2<f32>(0.0, MIN_SPLAT_AXIS_PX));
    var det = a1.x * a2.y - a1.y * a2.x;
    let a1_len = max(length(a1), 1e-6);
    if (abs(det) < MIN_SPLAT_AXIS_PX * a1_len) {
        let n = vec2<f32>(-a1.y, a1.x) / a1_len;
        a2 = a2 + n * (MIN_SPLAT_AXIS_PX * select(-1.0, 1.0, det >= 0.0));
        det = a1.x * a2.y - a1.y * a2.x;
    }
    var spread: Spread;
    spread.a1 = a1;
    spread.a2 = a2;
    spread.det = det;
    spread = widened(spread, drift * 0.5);
    let least = MIN_AREA_FRAC * cap_area * spread.grown;
    let smear = vec4<f32>(more.pos_x, more.pos_y, more.weight, more.room);
    if (soft) {
        spread = widened(spread, smear.xy);
        spread = widened(spread, smear.zw);
    }
    s.centre = here;
    s.a1 = spread.a1;
    s.a2 = spread.a2;
    s.live = true;
    let divisor = max(max(abs(spread.det), 1e-6), least);
    s.peak = colour * (near[at].z * cell_area / (4.0 * divisor));
    if (soft) {
        var a: Rim;
        a.room = near[at].w;
        a.ways = vec4<f32>(ax.room.x / 2.0, ay.room.x / 2.0, more.r, more.g);
        var b: Rim;
        b.room = near_iris[at];
        b.ways = vec4<f32>(ax.room.y / 2.0, ay.room.y / 2.0, more.b, more.iris);
        s = cut(s, spread.det, a, b, a1, a2, smear);
    }
    s.level = level_of(s.a1, s.a2, spread.det, fade_px(s, spread.det));
    return s;
}

fn drift_of(at: u32, combo: u32, here: vec2<f32>) -> vec2<f32> {
    let bands = dims.table.x;
    let band = (dims.batch.y + combo) % bands;
    var lo = vec3<f32>(0.0);
    var hi = vec3<f32>(0.0);
    if (band > 0u && combo > 0u) {
        let r = rays[at - dims.batch.w];
        lo = vec3<f32>(r.pos_x, r.pos_y, select(0.0, 1.0, r.weight >= 0.0));
    }
    if (band + 1u < bands && combo + 1u < dims.batch.x) {
        let r = rays[at + dims.batch.w];
        hi = vec3<f32>(r.pos_x, r.pos_y, select(0.0, 1.0, r.weight >= 0.0));
    }
    return ((hi.xy - here) * hi.z + (here - lo.xy) * lo.z) / max(lo.z + hi.z, 1.0);
}

fn brightest() -> f32 {
    var m = 1.0;
    for (var i = 0u; i < dims.head.z; i = i + 1u) {
        m = max(m, max(lights[i].r, max(lights[i].g, lights[i].b)));
    }
    return m;
}

fn level_scale(level: u32) -> f32 {
    return ACCUM_SCALE * f32(1u << level);
}

fn scatter(n: u32) -> u32 {
    let s = n * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn fixed_of(v: vec3<f32>, scale: f32, chance: u32) -> vec3<u32> {
    let lit = select(vec3<f32>(0.0), v, v > vec3<f32>(0.0)) * scale;
    let up = f32(chance >> 8u) / 16777216.0;
    return vec3<u32>(min(floor(lit + up), vec3<f32>(ACCUM_MAX)));
}

fn add_shared(at: u32, v: vec3<u32>) {
    if (v.x > 0u) {
        atomicAdd(&accum[at], v.x);
    }
    if (v.y > 0u) {
        atomicAdd(&accum[at + 1u], v.y);
    }
    if (v.z > 0u) {
        atomicAdd(&accum[at + 2u], v.z);
    }
}

@compute @workgroup_size(8, 8)
fn deposit(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let window = (dims.batch.z + wg.z) * dims.table.y + (dims.batch.y + wg.y) / dims.table.x;
    let win = windows[window];
    let tiles = (win.side + 7u) / 8u;
    let runs = wg.y < dims.batch.x && wg.z < dims.table.z && wg.x < tiles * tiles;
    let base = (wg.z * dims.batch.x + wg.y) * dims.batch.w;
    let corner = vec2<i32>(vec2<u32>(wg.x % max(tiles, 1u), wg.x / max(tiles, 1u)) * 8u);
    if (runs) {
        for (var k = li; k < 100u; k = k + 64u) {
            let at = corner + vec2<i32>(i32(k % 10u), i32(k / 10u)) - vec2<i32>(1);
            var r = vec4<f32>(0.0, 0.0, -1.0, 0.0);
            var iris = 0.0;
            if (all(at >= vec2<i32>(0)) && all(at < vec2<i32>(i32(win.side)))) {
                let ray = rays[base + u32(at.y) * win.side + u32(at.x)];
                r = vec4<f32>(ray.pos_x, ray.pos_y, ray.weight, ray.room);
                iris = ray.iris;
            }
            near[k] = r;
            near_iris[k] = iris;
        }
    }
    if (li == 0u) {
        atomicStore(&finest, 99u);
        atomicStore(&box_x0, 65535);
        atomicStore(&box_y0, 65535);
        atomicStore(&box_x1, -1);
        atomicStore(&box_y1, -1);
    }
    workgroupBarrier();
    var s: Splat;
    var live = false;
    if (runs && near[(lid.y + 1u) * 10u + lid.x + 1u].z > 0.0) {
        let me = vec2<u32>(corner) + lid.xy;
        let at = base + me.y * win.side + me.x;
        let ray = rays[at];
        let light = lights[dims.batch.z + wg.z];
        let shape = shape_of(dims.batch.z + wg.z);
        let cells = max(vec2<u32>(win.cells_x, win.cells_y), vec2<u32>(1u));
        let run = max(vec2<u32>(win.side) / cells, vec2<u32>(1u));
        var colour = vec3<f32>(ray.r, ray.g, ray.b) * vec3<f32>(light.r, light.g, light.b);
        var more: Ray;
        if (shape.soft) {
            colour = colour * cell_of(shape, cells, me / run).rgb;
            let bands = dims.table.x;
            let first = dims.batch.y / bands;
            let ghosts = (dims.batch.y + dims.batch.x - 1u) / bands - first + 1u;
            let ghost = (dims.batch.y + wg.y) / bands - first;
            more = rays[dims.table.w + (wg.z * ghosts + ghost) * dims.batch.w
                + me.y * win.side + me.x];
        }
        s = footprint(
            lid.xy,
            me % run == vec2<u32>(0u),
            (me + 1u) % run == vec2<u32>(0u),
            drift_of(at, wg.y, vec2<f32>(ray.pos_x, ray.pos_y)),
            more,
            shape.soft,
            colour,
            win.cell_area_px,
            win.cell_area_px * min(f32(run.x * run.y) / 256.0, 1.0) / f32(cells.x * cells.y),
        );
        s.peak = s.peak / brightest();
        let b = box_of(s, 0u);
        live = s.live && b.x <= b.z && b.y <= b.w;
        if (live) {
            atomicMin(&finest, s.level);
        }
    }
    workgroupBarrier();
    let level = min(atomicLoad(&finest), dims.head.w - 1u);
    if (live) {
        let b = box_of(s, level);
        atomicMin(&box_x0, b.x);
        atomicMin(&box_y0, b.y);
        atomicMax(&box_x1, b.z);
        atomicMax(&box_y1, b.w);
    }
    workgroupBarrier();
    let x0 = atomicLoad(&box_x0);
    let y0 = atomicLoad(&box_y0);
    let bw = atomicLoad(&box_x1) - x0 + 1;
    let bh = atomicLoad(&box_y1) - y0 + 1;
    let any_live = bw > 0 && bh > 0;
    let local = any_live && bw <= i32(TILE) && bh <= i32(TILE);
    let words = select(0u, u32(max(bw, 0) * max(bh, 0)) * 3u, local);
    for (var k = li; k < words; k = k + 64u) {
        atomicStore(&tile[k], 0u);
    }
    workgroupBarrier();
    if (live) {
        let used = select(s.level, level, local);
        let scale = 1.0 / f32(1u << used);
        let b = box_of(s, used);
        let c = s.centre * scale;
        let a1 = s.a1 * scale;
        let a2 = s.a2 * scale;
        let inv_det = 1.0 / (a1.x * a2.y - a1.y * a2.x);
        let lw = level_dim(dims.head.x, used);
        let off = level_offset(used) * 3u;
        let steps = level_scale(used);
        let me = vec2<u32>(corner) + lid.xy;
        let own = scatter(base + me.y * win.side + me.x + dims.batch.y * 1048583u);
        for (var y = b.y; y <= b.w; y = y + 1) {
            for (var x = b.x; x <= b.z; x = x + 1) {
                let d = vec2<f32>(f32(x) + 0.5, f32(y) + 0.5) - c;
                let u = (d.x * a2.y - d.y * a2.x) * inv_det;
                let v = (d.y * a1.x - d.x * a1.y) * inv_det;
                if (abs(u) >= 3.0 || abs(v) >= 3.0) {
                    continue;
                }
                var k = bspline_q(u * 0.5) * bspline_q(v * 0.5);
                if (s.wide > 0.0) {
                    k = k * housing(s.room + s.slope.x * u + s.slope.y * v, s.wide);
                }
                let chance = own + u32(x) * 3242174889u + u32(y) * 2447445413u;
                let q = fixed_of(s.peak * k, steps, chance);
                if (local) {
                    let at = u32((y - y0) * bw + x - x0) * 3u;
                    atomicAdd(&tile[at], q.x);
                    atomicAdd(&tile[at + 1u], q.y);
                    atomicAdd(&tile[at + 2u], q.z);
                } else {
                    add_shared(off + (u32(y) * lw + u32(x)) * 3u, q);
                }
            }
        }
    }
    workgroupBarrier();
    if (local) {
        let lw = level_dim(dims.head.x, level);
        let off = level_offset(level) * 3u;
        let count = u32(bw * bh);
        for (var k = li; k < count; k = k + 64u) {
            let x = u32(x0) + k % u32(bw);
            let y = u32(y0) + k / u32(bw);
            add_shared(
                off + (y * lw + x) * 3u,
                vec3<u32>(
                    atomicLoad(&tile[k * 3u]),
                    atomicLoad(&tile[k * 3u + 1u]),
                    atomicLoad(&tile[k * 3u + 2u]),
                ),
            );
        }
    }
}

// One fixed-point texel of one level, as f32 density — all three channels
// at once, because FXC cannot index a local vector as an l-value and would
// otherwise try (and refuse) to unroll every loop around one.
fn level_tap(level: u32, off: u32, lw: u32, x: u32, y: u32) -> vec3<f32> {
    let idx = off + (y * lw + x) * 3u;
    return vec3<f32>(
        f32(accum_in[idx]),
        f32(accum_in[idx + 1u]),
        f32(accum_in[idx + 2u]),
    ) / level_scale(level);
}

// Write the finished sum into the flare texture: every level bilinearly
// upsampled and summed (level 0's tap is the identity, so a frame whose
// splats all fit level 0 reads exactly as it did before the pyramid),
// back to floating point, the one place the value meets fp16, and the alpha
// the combine reads is the luma of what landed.
@compute @workgroup_size(8, 8)
fn resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= dims.head.x || gid.y >= dims.head.y) {
        return;
    }
    var rgb = vec3<f32>(0.0);
    // The running offset walks the levels in step with the loop, so no
    // level recomputes the sizes of everything before it.
    var off_px = 0u;
    for (var level = 0u; level < dims.head.w; level = level + 1u) {
        let lw = level_dim(dims.head.x, level);
        let lh = level_dim(dims.head.y, level);
        let off = off_px * 3u;
        off_px = off_px + lw * lh;
        let s2l = f32(1u << level);
        let pos_x = max((f32(gid.x) + 0.5) / s2l - 0.5, 0.0);
        let pos_y = max((f32(gid.y) + 0.5) / s2l - 0.5, 0.0);
        let x0 = min(u32(pos_x), lw - 1u);
        let y0 = min(u32(pos_y), lh - 1u);
        let x1 = min(x0 + 1u, lw - 1u);
        let y1 = min(y0 + 1u, lh - 1u);
        let fx = clamp(pos_x - f32(x0), 0.0, 1.0);
        let fy = clamp(pos_y - f32(y0), 0.0, 1.0);
        let t00 = level_tap(level, off, lw, x0, y0);
        let t10 = level_tap(level, off, lw, x1, y0);
        let t01 = level_tap(level, off, lw, x0, y1);
        let t11 = level_tap(level, off, lw, x1, y1);
        let top = t00 + (t10 - t00) * fx;
        let bot = t01 + (t11 - t01) * fx;
        rgb = rgb + top + (bot - top) * fy;
    }
    rgb = rgb * brightest();
    let luma = 0.2126 * rgb.x + 0.7152 * rgb.y + 0.0722 * rgb.z;
    textureStore(out_tex, vec2<i32>(gid.xy), vec4<f32>(rgb, luma));
}
