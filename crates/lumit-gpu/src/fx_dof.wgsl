// Depth-of-field lens blur (docs/08-EFFECTS.md §3.22). A variable-radius
// "scatter-as-gather" blur: each output pixel's circle-of-confusion radius comes
// from how far its depth is from the focus plane, and it averages an aperture of
// that radius from the source. Mirrors the CPU reference
// (`lumit_core::fx::cpu::dof`; §1.6: the CPU is the oracle): the same CoC maths,
// the same share of every tap, the same edge policy. Only the order of the sums
// differs, as `dof` adds whole rows at once.
//
// **In plain terms.** Open a hole the size of the blur around each pixel and
// average what you can see through it. Two things make that read as a lens
// rather than as a smudge, and both are off by default:
//
//   * the hole is a **polygon** — a real iris has blades, and a defocused
//     highlight is a picture of the hole, which is why bokeh balls are hexagons
//     on some lenses and circles on others;
//   * the average is a **power mean** — a flat average dissolves a small bright
//     thing into its dark surroundings, and raising each tap to a power first is
//     what lets it survive and bloom into a ball instead.
//
// A tap counts by how much of its pixel the aperture covers. In or out would
// step the edges of the discs, and make the blur jump in at 1 px.
//
// The per-pixel depth is read from the channel the effect names (docs/impl/
// layer-input.md §3, `channel_of` — Red by default, the channel it always read).
// In production the depth is the referenced depth layer rendered alone in the
// working format (rgba16float); in the §1.6 oracle it is an exact R32Float map,
// whose red is the same red. Convention: 0 = near, 1 = far, though the effect is
// symmetric about Focus so either reading of the pass works. `depth` is the same
// size as the source, so the load at `xy` is that pixel's depth. Binding 0 is
// the source (the taps sample it), binding 1 the unprocessed original read back
// for the host Mix, binding 2 the depth field — the shared three-sampled-input
// shape it borrows from Motion blur. Any float texture binds (the layout is a
// non-filterable float sample, `textureLoad` not a sampler).

// The most aperture blades the polygon test carries. Mirrors
// `lumit_core::fx::MAX_BLADES` and `lumit_gpu::fx::MAX_BLADES`, pinned by a test
// there.
const MAX_BLADES: u32 = 8u;

struct Params {
    focus: f32,          // in-focus depth in [0,1], when use_focus_point is 0
    range: f32,          // half-width of the sharp band, [0,1]
    near_aperture: f32,  // near-side (d < focus) max CoC radius, raster px
    far_aperture: f32,   // far-side (d >= focus) max CoC radius, raster px
    mix_amt: f32,        // 0..1, blended against the unprocessed input
    apothem2: f32,       // cos²(π/N)
    roundness: f32,      // -1 star … 0 polygon … 1 circle (the default)
    rim: f32,  // -1 centre-weighted … 0 flat … 1 rim-weighted
    aspect_x: f32,       // tap-offset multipliers, both >= 1, one == 1
    aspect_y: f32,
    threshold: f32,      // linear level each tap is split at
    bokeh_power: f32,    // 2^(Exposure/12); 1 = the plain arithmetic mean
    focus_x: f32,        // where to read focus depth, raster px
    focus_y: f32,
    gamma: f32,  // multiplier on the depth distance, before the ramp and in both views
    remove_edge_leak: f32,
    detect_edge_threshold: f32,
    depth_invert: u32,   // 1 = d' = 1 - d before the CoC
    display: u32,        // 0 = Rendered, 1 = Depth map, 2 = Focus map
    blade_count: u32,    // 3..=MAX_BLADES; Roundness 1 is the circle
    depth_bound: u32,
    depth_channel: u32,  // index into lumit_core::fx::CHANNEL_OPTIONS
    use_focus_point: u32,// 1 = focus is the depth under (focus_x, focus_y)
    repeat_edge: u32,    // 1 = clamp the gather to the frame edge
    tonal: u32,          // 1 = the split-at-threshold power mean
    zebra: u32,          // 1 = stripes over what is in focus
    reach_up: f32,       // how far the aperture reaches, as shares of its radius
    reach_down: f32,
    // The nineteen floats and nine u32s above come to 28 words, a whole
    // number of 16-byte rows, so the array below lands 16-byte aligned
    // under both WGSL's rules and `repr(C)`'s. That is **load-bearing**: an
    // `array<vec4<f32>, N>` is 16-byte aligned in WGSL, so adding one scalar
    // above without restoring the count to a multiple of four moves the shader's
    // idea of this offset and not the host's, and every normal is then read from
    // the wrong place (measured at 17 920 fp16 ULP when it happened).
    // .xy is the normal, .z is 1 / x, or 0 for a blade that lies flat.
    blade_normals: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(4) var<uniform> p: Params;

fn channel_of(c: vec4<f32>) -> f32 {
    switch (p.depth_channel) {
        case 1u: { return c.a; }
        case 2u: { return c.r; }
        case 3u: { return c.g; }
        case 4u: { return c.b; }
        // 0 and anything unknown: Rec.709 luminance.
        default: { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; }
    }
}

fn depth_at(xy: vec2<i32>) -> f32 {
    let d = channel_of(textureLoad(depth, xy, 0));
    return select(d, 1.0 - d, p.depth_invert != 0u);
}

// The smoothstep focus falloff s in [0,1]: 0 inside the sharp band
// |depth-focus| <= range, ramping to 1 as the depth distance reaches the far
// extreme, SCALED BY THE PROFILE CONTROL first. Shared by the CoC radius and the
// Focus-map view. Written with explicit min/max/mul/sub — NOT the built-in
// smoothstep, whose exact form is not guaranteed to match the CPU — so the
// oracle reproduces it bit-for-bit.
//
// The Profile scale is what stops focus being all-or-nothing. Without it the
// ramp reaches full blur only at a depth distance of the whole range, and a real
// depth pass puts nearly all its content in a narrow band with one near object
// well outside it — so focusing anywhere leaves the scene almost sharp and that
// object almost fully blurred, with nothing in between. The host computes the
// multiplier (one `exp2`, off the per-pixel path), and its neutral is exactly 1,
// a multiply that is exact, so the historical ramp is preserved to the bit.
fn coc_falloff(d: f32, focus: f32) -> f32 {
    let dist = abs(d - focus);
    let denom = max(1.0 - p.range, 1e-4);
    let e = min(max(((dist - p.range) / denom) * p.gamma, 0.0), 1.0);
    return e * e * (3.0 - 2.0 * e);
}

// The Depth-map view's grey: the depth axis as the ramp reads it — the
// distance from focus scaled by the same Gamma multiplier and put back on the
// axis, so the two diagnostic views show the same axis. == cpu::dof_depth_view,
// branch for branch: the neutral multiplier is exactly 1, but `(d - focus) +
// focus` is not `d`, so Gamma 0 takes the plain depth.
fn depth_view(d: f32, focus: f32) -> f32 {
    if (p.gamma == 1.0) {
        return d;
    }
    return (d - focus) * p.gamma + focus;
}

// Focus is either the number or whatever depth sits under the point — the reason
// Focus distance greys out in the panel. Clamped rather than wrapped: a point
// dragged off the frame focuses on the nearest edge. Read once per pixel by the
// entry point and passed down, so the extra depth sample is not paid twice.
fn focus_depth() -> f32 {
    if (p.depth_bound == 0u || p.use_focus_point == 0u) {
        return p.focus;
    }
    let size = vec2<i32>(textureDimensions(depth));
    let fx = clamp(i32(floor(p.focus_x)), 0, size.x - 1);
    let fy = clamp(i32(floor(p.focus_y)), 0, size.y - 1);
    return depth_at(vec2<i32>(fx, fy));
}

// Circle-of-confusion radius (raster px) for a depth sample: the falloff scaled
// by the per-side aperture. The near side (d < focus) uses `near_aperture`, the
// far side `far_aperture`; at d == focus the falloff is 0, so the aperture
// select never introduces a discontinuity and the §1.6 oracle holds.
fn coc_radius(d: f32, focus: f32) -> f32 {
    let s = coc_falloff(d, focus);
    let ap = select(p.far_aperture, p.near_aperture, d < focus);
    return ap * s;
}

// The coc² that puts the aperture's edge on the tap. == cpu::aperture_r2.
//
// **Roundness reaches below zero.** Positive bows the blades outward toward the
// circle; negative is a star: at a vertex the tap has m = k·r, so the two terms
// cancel to r ≤ coc whatever the coefficient (the vertices stay exactly on the
// circle), while at an edge midpoint m = r, so a negative coefficient pulls the
// midpoint in. **Deform squeezes one axis only:** the multipliers are always ≥ 1
// and exactly one is > 1, so multiplying the tap offset first can only shrink
// the aperture on that axis. The region therefore stays INSCRIBED in the circle
// at every setting, which is what keeps `ceil(radius)` a correct bound on the
// taps and the effect's declared ROI honest.
fn aperture_r2(at: vec2<f32>) -> f32 {
    let a = at * vec2<f32>(p.aspect_x, p.aspect_y);
    var m = 0.0;
    for (var k = 0u; k < min(p.blade_count, MAX_BLADES); k++) {
        m = max(m, dot(a, p.blade_normals[k].xy));
    }
    return (1.0 - p.roundness) * m * m / p.apothem2 + p.roundness * dot(a, a);
}

// The focus zebra: diagonal bands of white and mid-grey over pixels that blur
// less than a pixel, on top of whatever is drawn there. Premultiplied, so a band
// keeps the pixel's own coverage and a transparent pixel gets none.
fn zebra(xy: vec2<i32>, c: vec4<f32>, coc: f32) -> vec4<f32> {
    if (p.zebra == 0u || coc >= 0.5) {
        return c;
    }
    let band = ((xy.x + xy.y) / 6) % 4;
    if (band == 0) {
        return vec4<f32>(c.a, c.a, c.a, c.a);
    }
    if (band == 2) {
        return vec4<f32>(0.18 * c.a, 0.18 * c.a, 0.18 * c.a, c.a);
    }
    return c;
}

// `dof` is compiled once for each kind of aperture and average, as a branch
// it never takes still slows it. == the order in dof.rs.
const CIRCLE: u32 = 0u;
const STRAIGHT: u32 = 1u;
const ANY: u32 = 3u;
override SHAPE: u32 = ANY;
override RIM: bool = true;
override TONAL: bool = true;

fn is_circle() -> bool {
    return SHAPE == CIRCLE || (SHAPE == ANY && p.roundness >= 1.0);
}

fn has_straight_blades() -> bool {
    return SHAPE == STRAIGHT || (SHAPE == ANY && p.roundness == 0.0);
}

const SIDE: i32 = 16;
const HALF: i32 = 8;
// How many texels the bank holds: with the two words beside it, 16 KB.
const BANK: i32 = 1020;
const NONE: vec4<f32> = vec4<f32>(0.0);

var<workgroup> reach: atomic<u32>;
var<workgroup> tile_reach: u32;
// Rows of the picture around the tile. Each is summed outward from the tile's
// middle, below zero to the left, so a span over the middle only ever adds.
var<workgroup> bank: array<vec4<f32>, BANK>;

fn source(at: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    if (p.repeat_edge != 0u) {
        return textureLoad(src, clamp(at, vec2<i32>(0), size - 1), 0);
    }
    // Transparent keeps its weight, so a gather running off the frame darkens
    // toward the edge, as the blur family does.
    if (any(at < vec2<i32>(0)) || any(at >= size)) {
        return NONE;
    }
    return textureLoad(src, at, 0);
}

fn raised(c: vec4<f32>) -> vec4<f32> {
    let excess = min(max(c - vec4<f32>(p.threshold), NONE), vec4<f32>(1e5));
    return select(NONE, pow(excess, vec4<f32>(p.bokeh_power)), excess > NONE);
}

// Where a line across the aperture, v below its centre, starts and ends. The
// same place twice when it misses. == cpu::dof_line, not for a star.
fn line(v: f32, coc2: f32) -> vec2<f32> {
    let c = p.roundness;
    let y = v * p.aspect_y;
    if (is_circle()) {
        let h = sqrt(max(coc2 - y * y, 0.0)) / p.aspect_x;
        return vec2<f32>(-h, h);
    }
    let edge2 = p.apothem2 * coc2;
    var low = -sqrt(coc2);
    var high = -low;
    if (has_straight_blades()) {
        // Straight blades need no root. One that lies flat bounds no line that
        // the aperture reaches.
        let edge = sqrt(edge2);
        for (var k = 0u; k < min(p.blade_count, MAX_BLADES); k++) {
            let n = p.blade_normals[k];
            let at = (edge - n.y * y) * n.z;
            high = select(high, min(high, at), n.z > 0.0);
            low = select(low, max(low, at), n.z < 0.0);
        }
        return vec2<f32>(low, max(low, high)) / p.aspect_x;
    }
    for (var k = 0u; k < min(p.blade_count, MAX_BLADES); k++) {
        let n = p.blade_normals[k];
        let e = n.y * y;
        // The blade's edge meets the line twice, but only the side it faces
        // counts, unless the whole line is on that side.
        let one_side = c * y * y < coc2 * n.x * n.x;
        if (!one_side && e <= 0.0) {
            continue;
        }
        let qa = (1.0 - c) * n.x * n.x + c * p.apothem2;
        let qb = (1.0 - c) * n.x * e;
        let qc = (1.0 - c) * e * e + c * p.apothem2 * y * y - edge2;
        let disc = qb * qb - qa * qc;
        if (qa < 1e-9 || disc < 0.0) {
            if (qc > 0.0) {
                return vec2<f32>(0.0);
            }
            continue;
        }
        let root = sqrt(disc);
        if (!one_side || n.x > 0.0) {
            high = min(high, (root - qb) / qa);
        }
        if (!one_side || n.x < 0.0) {
            low = max(low, (-root - qb) / qa);
        }
    }
    return vec2<f32>(low, max(low, high)) / p.aspect_x;
}

fn touched(radius: f32) -> i32 {
    return max(i32(ceil(radius - 0.5)), 0);
}

// Which line across the aperture stands for a row, and its share of the row. A
// row is one line across its middle, or two where the edge may lie flat, within
// as much of the row as the aperture reaches.
fn lines_in(dy: f32, coc: f32) -> i32 {
    let inner = select(0.5 * sqrt(p.apothem2), 0.87, is_circle());
    return select(2, 1, (abs(dy) + 1.0) * p.aspect_y < inner * coc);
}

fn line_at(dy: f32, coc: f32, k: i32, lines: i32) -> vec2<f32> {
    if (lines == 1) {
        return vec2<f32>(dy, 1.0);
    }
    let reach_here = select(p.reach_down, p.reach_up, dy < 0.0);
    let deep = clamp(reach_here * coc + 0.5 - abs(dy), 0.0, 1.0);
    let v = abs(dy) - 0.5 + (0.25 + 0.5 * f32(k)) * deep;
    return vec2<f32>(select(v, -v, dy < 0.0), 0.5 * deep);
}

// Rim brightness: a point dx along a line weighs x + y * dx * dx.
fn rim_of(v: f32, coc2: f32) -> vec2<f32> {
    let y = v * p.aspect_y;
    return vec2<f32>(coc2 + p.rim * (2.0 * y * y - coc2), 2.0 * p.rim * p.aspect_x * p.aspect_x);
}

fn over(rim: vec2<f32>, from_x: f32, to_x: f32) -> f32 {
    return rim.x * (to_x - from_x) + rim.y * (to_x * to_x * to_x - from_x * from_x * from_x) / 3.0;
}

struct Pixel {
    own: vec4<f32>,
    depth: f32,
    coc: f32,
    live: bool,
};

// What a pixel is and how far it blurs. One that does not blur is drawn here.
fn look(xy: vec2<i32>, size: vec2<i32>) -> Pixel {
    var px = Pixel(NONE, 0.0, 0.0, false);
    if (xy.x >= size.x || xy.y >= size.y) {
        return px;
    }
    let d = select(0.0, depth_at(xy), p.depth_bound != 0u);
    let focus = focus_depth();
    // With no depth bound the frame defocuses uniformly at the far-side
    // radius, which is what makes the effect usable as a plain aperture blur.
    let coc = select(p.far_aperture, coc_radius(d, focus), p.depth_bound != 0u);

    // Diagnostic views (both continuous, so the §1.6 oracle covers them;
    // they ignore the gather and Mix and write the view directly). The host
    // forces Rendered when no depth is bound, so these never draw the
    // stand-in texture that occupies the depth slot.
    if (p.display == 1u) {
        // Depth map: the post-invert depth as opaque greyscale — after the
        // channel pick and after Gamma, so it is what the effect is actually
        // reading. == cpu::dof_depth_view.
        let m = depth_view(d, focus);
        textureStore(dst, xy, zebra(xy, vec4<f32>(m, m, m, 1.0), coc));
    } else if (p.display == 2u) {
        let m = 1.0 - coc_falloff(d, focus);
        textureStore(dst, xy, zebra(xy, vec4<f32>(m, m, m, 1.0), coc));
    } else {
        // In focus: the aperture is inside the pixel, so it keeps itself —
        // no gather, no composite, no Mix. Also the only way a sharp pixel
        // stays bit-exact under a weighted gather.
        px = Pixel(textureLoad(orig, xy, 0), d, coc, coc > 0.5);
        if (!px.live) {
            textureStore(dst, xy, zebra(xy, px.own, coc));
        }
    }
    return px;
}

struct Sums {
    low: vec4<f32>,
    high: vec4<f32>,
    n: f32,
};

fn draw(xy: vec2<i32>, px: Pixel, sums: Sums) {
    if (sums.n <= 0.0) {
        textureStore(dst, xy, zebra(xy, px.own, px.coc));
        return;
    }
    var v = sums.low / sums.n;
    if (p.tonal != 0u) {
        let root = pow(max(sums.high, NONE) / sums.n, vec4<f32>(1.0 / p.bokeh_power));
        v += select(NONE, root, sums.high > NONE);
    }
    // The defocused result replaces the original, blended by Mix. There is no
    // composite menu: an effect that wants its balls added over a sharp plate is
    // an adjustment layer with a blend mode, which already exists.
    textureStore(dst, xy, zebra(xy, mix(px.own, v, p.mix_amt), px.coc));
}

// For a star or Remove edge leak, where a row is not one plain sum.
@compute @workgroup_size(8, 8)
fn dof_taps(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    let px = look(xy, size);
    if (px.live) {
        draw(xy, px, by_taps(xy, px, size));
    }
}

fn by_taps(xy: vec2<i32>, px: Pixel, size: vec2<i32>) -> Sums {
    let coc = px.coc;
    let coc2 = coc * coc;
    let ri = touched(coc);
    let star = p.roundness < 0.0;
    var sums = Sums(NONE, NONE, 0.0);
    for (var dy = -ri; dy <= ri; dy++) {
        let y = f32(dy);
        let lines = lines_in(y, coc);
        let first = line_at(y, coc, 0, lines);
        let second = line_at(y, coc, 1, lines);
        var a = vec2<f32>(-coc, coc);
        var b = a;
        if (!star) {
            a = line(first.x, coc2);
            b = line(second.x, coc2);
        }
        for (var dx = i32(ceil(min(a.x, b.x) - 0.5)); dx <= i32(floor(max(a.y, b.y) + 0.5)); dx++) {
            let x = f32(dx);
            var w: f32;
            if (star) {
                w = clamp(coc + 0.5 - sqrt(max(aperture_r2(vec2<f32>(x, y)), 0.0)), 0.0, 1.0);
                if (p.rim != 0.0) {
                    let r = vec2<f32>(x, y) * vec2<f32>(p.aspect_x, p.aspect_y);
                    w *= coc2 + p.rim * (2.0 * min(dot(r, r), coc2) - coc2);
                }
            } else {
                let low = max(vec2<f32>(x - 0.5), vec2<f32>(a.x, b.x));
                let high = max(min(vec2<f32>(x + 0.5), vec2<f32>(a.y, b.y)), low);
                var both = high - low;
                if (p.rim != 0.0) {
                    both = vec2<f32>(over(rim_of(first.x, coc2), low.x, high.x), over(rim_of(second.x, coc2), low.y, high.y));
                }
                w = both.x * first.y + select(both.y * second.y, 0.0, lines == 1);
            }
            if (w <= 0.0) {
                continue;
            }
            let at = xy + vec2<i32>(dx, dy);
            // Edge leak: a tap across a depth discontinuity and in FRONT of this
            // pixel is sharp foreground colour bleeding into a defocused
            // background. Pull it back rather than drop it, so the suppression
            // is continuous in the slider.
            if (p.remove_edge_leak > 0.0 && p.depth_bound != 0u) {
                let on = clamp(at, vec2<i32>(0), size - 1);
                let dt = depth_at(on);
                if ((p.repeat_edge != 0u || all(on == at)) && dt < px.depth
                    && px.depth - dt > p.detect_edge_threshold) {
                    w *= 1.0 - p.remove_edge_leak;
                }
            }
            let c = source(at, size);
            sums.n += w;
            if (p.tonal != 0u) {
                sums.low += min(c, vec4<f32>(p.threshold)) * w;
                sums.high += raised(c) * w;
            } else {
                sums.low += c * w;
            }
        }
    }
    return sums;
}

// The banked row along a line, from x to y pixels from the tile's middle.
fn along(at: i32, u: vec2<f32>) -> vec4<f32> {
    let k = floor(u);
    let f = u - k;
    let i = at + vec2<i32>(k);
    return mix(bank[i.y], bank[i.y + 1], f.y) - mix(bank[i.x], bank[i.x + 1], f.x);
}

// The same with Rim brightness, for a pixel q from the middle. Over a whole
// pixel at dx, dx * dx comes to dx * dx + 1/12.
fn rimmed_to(at: i32, stride: i32, u: f32, q: f32, rim: vec2<f32>) -> vec4<f32> {
    let k = floor(u);
    let i = at + i32(k);
    return bank[i] * (rim.x + rim.y * (q * q + 1.0 / 12.0))
        + (bank[i + 2 * stride] - 2.0 * q * bank[i + stride]) * rim.y
        + (bank[i + 1] - bank[i]) * over(rim, k - q - 0.5, u - q - 0.5);
}

// The raised part of a line to one side of the tile's middle. A root makes much
// of a small error, so where little is left after taking the near end from the
// far end, the line is walked instead.
fn walked(xy: vec2<i32>, ends: vec2<f32>, rim: vec2<f32>, size: vec2<i32>) -> vec4<f32> {
    var s = NONE;
    for (var dx = ceil(ends.x - 0.5); dx <= ends.y + 0.5; dx += 1.0) {
        let low = max(dx - 0.5, ends.x);
        s += raised(source(xy + vec2<i32>(i32(dx), 0), size)) * over(rim, low, max(min(dx + 0.5, ends.y), low));
    }
    return s;
}

@compute @workgroup_size(16, 16)
fn dof(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (li == 0u) {
        atomicStore(&reach, 0u);
    }
    workgroupBarrier();
    let px = look(xy, size);
    if (px.live) {
        atomicMax(&reach, u32(touched(px.coc)));
    }
    workgroupBarrier();
    if (li == 0u) {
        tile_reach = min(atomicLoad(&reach), 1024u);
    }
    let r = i32(workgroupUniformLoad(&tile_reach));
    if (r == 0) {
        return;
    }

    let coc = px.coc;
    let coc2 = coc * coc;
    let above = touched(p.reach_up * coc);
    let below = touched(p.reach_down * coc);
    let moments = select(1, 3, RIM);
    let layers = moments * select(1, 2, TONAL);
    let half_runs = (r + HALF + 4) / 4;
    let side = half_runs * 4;
    let stride = 2 * side + 2;
    let row_len = stride * layers;
    let row_runs = 2 * half_runs * layers;
    let rows = min(SIDE * SIDE / row_runs, BANK / row_len);
    var sums = Sums(NONE, NONE, 0.0);
    // Only the most layers can outgrow the bank.
    if (RIM && TONAL && rows == 0) {
        if (px.live) {
            draw(xy, px, by_taps(xy, px, size));
        }
        return;
    }

    let mid = i32(wid.x) * SIDE + HALF;
    let top = i32(wid.y) * SIDE - r;
    let whole = SIDE + 2 * r;
    let q = f32(xy.x - mid);
    // Each invocation banks one run of four texels.
    let own_row = i32(li) / row_runs;
    let own_layer = i32(li) % row_runs / (2 * half_runs);
    let own_run = i32(li) % (2 * half_runs);
    let own_raised = TONAL && own_layer >= moments;
    let own_moment = own_layer % moments;
    let own_left = own_run < half_runs;
    let runs_in = select(own_run - half_runs, own_run, own_left);
    let way = select(1, -1, own_left);
    let own_mid = own_row * row_len + own_layer * stride + side;
    let own_at = own_mid + way * runs_in * 4;
    for (var first = 0; first < whole; first += rows) {
        let works = own_row < rows && first + own_row < whole;
        if (works) {
            if (own_run == 0) {
                bank[own_mid] = NONE;
            }
            var sum = NONE;
            for (var i = 0; i < 4; i++) {
                let out = runs_in * 4 + i;
                let u = select(out, -1 - out, own_left);
                // One infinite pixel would turn the rest of its row to NaN.
                let at = vec2<i32>(mid + u, top + first + own_row);
                var v = clamp(source(at, size), vec4<f32>(-1e5), vec4<f32>(1e5));
                if (own_raised) {
                    v = raised(v);
                } else if (TONAL) {
                    v = min(v, vec4<f32>(p.threshold));
                }
                if (RIM && own_moment > 0) {
                    v *= select(f32(u * u), f32(u), own_moment == 1);
                }
                sum += v * f32(way);
                bank[own_at + way * (i + 1)] = sum;
            }
        }
        workgroupBarrier();
        var inner = NONE;
        if (works) {
            for (var k = 1; k <= runs_in; k++) {
                inner += bank[own_mid + way * k * 4];
            }
        }
        workgroupBarrier();
        if (works && runs_in > 0) {
            for (var i = 1; i <= 4; i++) {
                bank[own_at + way * i] += inner;
            }
        }
        workgroupBarrier();
        if (px.live) {
            let last = min(rows, xy.y + below + 1 - top - first);
            for (var j = max(0, xy.y - above - top - first); j < last; j++) {
                let sy = top + first + j;
                let dy = f32(sy - xy.y);
                let at = j * row_len + side;
                let high_at = at + moments * stride;
                let lines = lines_in(dy, coc);
                for (var k = 0; k < lines; k++) {
                    let v = line_at(dy, coc, k, lines);
                    let ends = line(v.x, coc2);
                    if (ends.y <= ends.x) {
                        continue;
                    }
                    let u = ends + q + 0.5;
                    var rim = vec2<f32>(1.0, 0.0);
                    var high = NONE;
                    if (!RIM) {
                        sums.n += v.y * (ends.y - ends.x);
                        sums.low += v.y * along(at, u);
                        if (!TONAL) {
                            continue;
                        }
                        high = along(high_at, u);
                    } else {
                        rim = rim_of(v.x, coc2);
                        sums.n += v.y * over(rim, ends.x, ends.y);
                        sums.low += v.y * (rimmed_to(at, stride, u.y, q, rim) - rimmed_to(at, stride, u.x, q, rim));
                        if (!TONAL) {
                            continue;
                        }
                        high = rimmed_to(high_at, stride, u.y, q, rim) - rimmed_to(high_at, stride, u.x, q, rim);
                    }
                    if (u.x > 0.0 || u.y < 0.0) {
                        let near = abs(bank[high_at + i32(floor(select(u.y, u.x, u.x > 0.0)))]);
                        if (any(near * rim.x > high * 1000.0)) {
                            high = walked(vec2<i32>(xy.x, sy), ends, rim, size);
                        }
                    }
                    sums.high += v.y * high;
                }
            }
        }
        workgroupBarrier();
    }
    if (px.live) {
        draw(xy, px, sums);
    }
}
