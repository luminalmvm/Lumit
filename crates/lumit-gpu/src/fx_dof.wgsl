// Depth-of-field lens blur (docs/08-EFFECTS.md §3.22). A variable-radius
// "scatter-as-gather" blur: each output pixel's circle-of-confusion radius comes
// from how far its depth is from the focus plane, and it averages an aperture of
// that radius from the source. Mirrors the CPU reference tap-for-tap
// (`lumit_core::fx::cpu::dof`; §1.6: the CPU is the oracle) — the same CoC
// maths, the same integer taps, the same edge policy. `dof_taps` adds them in
// the same order too; `dof` adds whole rows at once.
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
// **Neutral means bit-identical, and that is done by branching**.
// Roundness 1 takes the plain `r² ≤ coc²` circle test, Concentration 0 and
// Remove edge leak 0 take the unweighted accumulation, Exposure 0 takes the
// unsplit one. None of these multiplies by one and hopes: `Σ(c·w)/Σw` is not an
// identity in IEEE 754 even when every `w` is 1, `min(c,t) + max(c−t,0)` is not
// reliably `c`, and scaling both sides of a comparison by `apothem2` can flip a
// boundary tap. At their defaults the three branches leave exactly the
// box-weighted disc average this kernel has always computed, which is what let
// the aperture fold into the shipped effect rather than arrive beside it.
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
    weighted: u32,       // 1 = the tap-weighted path (host decides once)
    tonal: u32,          // 1 = the split-at-threshold power mean
    circle: u32,         // 1 = the plain r² <= coc² test (Roundness 1, no squeeze)
    zebra: u32,          // 1 = stripes over what is in focus
    // The seventeen floats and eleven u32s above come to 28 words, a whole
    // number of 16-byte rows (Zebra took the old pad word), so the
    // array below lands 16-byte aligned
    // under both WGSL's rules and `repr(C)`'s. That is **load-bearing**: an
    // `array<vec4<f32>, N>` is 16-byte aligned in WGSL, so adding one scalar
    // above without restoring the count to a multiple of four moves the shader's
    // idea of this offset and not the host's, and every normal is then read from
    // the wrong place (measured at 17 920 fp16 ULP when it happened).
    // One normal per vec4 (only .xy read); a uniform array's element stride is
    // 16 bytes whatever the element type, so packing would save nothing.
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

// The tap's deformed r² when it is inside the aperture, else -1.
//
// **Roundness 1 with no Deform is the plain circle, and takes the plain test.**
// That is the back-compatibility guarantee, not an optimisation: the polygon
// form multiplies both sides of the comparison by `apothem2`, and scaling both
// sides of a floating-point comparison by the same positive constant can change
// its answer on a boundary tap.
//
// Below that: **Roundness reaches below zero.** Positive bows the blades outward
// toward the circle; negative is a star — at a vertex the tap has m = k·r, so
// the two terms cancel to r ≤ coc whatever the coefficient (the vertices stay
// exactly on the circle), while at an edge midpoint m = r, so a negative
// coefficient pulls the midpoint in. No new maths, no branch. **Deform squeezes
// one axis only:** the multipliers are always ≥ 1 and exactly one is > 1, so
// multiplying the tap offset before the inside test can only shrink the aperture
// on that axis. The region therefore stays INSCRIBED in the circle at every
// setting, which is what keeps `ceil(radius)` a correct bound on the taps and
// the effect's declared ROI honest.
fn aperture_r2(dxi: i32, dyi: i32, coc2: f32) -> f32 {
    if (p.circle != 0u) {
        let r2 = f32(dxi * dxi + dyi * dyi);
        return select(-1.0, r2, r2 <= coc2);
    }
    let ax = f32(dxi) * p.aspect_x;
    let ay = f32(dyi) * p.aspect_y;
    let r2 = ax * ax + ay * ay;
    var m = 0.0;
    for (var k = 0u; k < MAX_BLADES; k++) {
        if (k >= p.blade_count) {
            break;
        }
        let n = p.blade_normals[k];
        m = max(m, ax * n.x + ay * n.y);
    }
    let c = p.roundness;
    let inside = (1.0 - c) * m * m + c * p.apothem2 * r2 <= p.apothem2 * coc2;
    return select(-1.0, r2, inside);
}

// One tap's radial weight (Concentration). Multiplicative in coc2 so there is no
// division and no guard at coc = 0; the weights are only used as a ratio, so the
// common factor cancels in the mean.
fn tap_weight(r2: f32, coc2: f32) -> f32 {
    return max(coc2 + p.rim * (2.0 * r2 - coc2), 0.0);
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

struct Pixel {
    own: vec4<f32>,
    depth: f32,
    coc: f32,
    live: bool,
};

// What a pixel is and how far it blurs. One that does not blur is drawn here.
fn look(xy: vec2<i32>, size: vec2<i32>) -> Pixel {
    var px = Pixel(vec4<f32>(0.0), 0.0, 0.0, false);
    if (xy.x >= size.x || xy.y >= size.y) {
        return px;
    }

    let d = select(0.0, depth_at(xy), p.depth_bound != 0u);
    let focus = focus_depth();
    // With no depth bound the frame defocuses uniformly at the far-side radius,
    // which is what makes the effect usable as a plain aperture blur.
    let coc = select(p.far_aperture, coc_radius(d, focus), p.depth_bound != 0u);

    // Diagnostic views (both continuous, so the §1.6 oracle covers them; they
    // ignore the gather and Mix and write the view directly). The host forces
    // Rendered when no depth is bound, so these never draw the stand-in texture
    // that occupies the depth slot.
    if (p.display == 1u) {
        // Depth map: the post-invert depth as opaque greyscale — after the
        // channel pick and after Gamma, so it is what the effect is actually
        // reading. == cpu::dof_depth_view.
        let m = depth_view(d, focus);
        textureStore(dst, xy, zebra(xy, vec4<f32>(m, m, m, 1.0), coc));
        return px;
    }
    if (p.display == 2u) {
        let m = 1.0 - coc_falloff(d, focus);
        textureStore(dst, xy, zebra(xy, vec4<f32>(m, m, m, 1.0), coc));
        return px;
    }

    let o = textureLoad(orig, xy, 0);

    // In focus: the aperture is a point, so the pixel keeps itself — no gather,
    // no composite, no Mix. Also the only way a sharp pixel stays bit-exact
    // under a weighted gather (a single weighted tap computes (c·w)/w).
    if (coc <= 0.0) {
        textureStore(dst, xy, zebra(xy, o, coc));
        return px;
    }
    px = Pixel(o, d, coc, true);
    return px;
}

fn draw(xy: vec2<i32>, px: Pixel, v: vec4<f32>) {
    // The defocused result replaces the original, blended by Mix. There is no
    // composite menu: an effect that wants its balls added over a sharp plate is
    // an adjustment layer with a blend mode, which already exists.
    textureStore(dst, xy, zebra(xy, mix(px.own, v, p.mix_amt), px.coc));
}

fn by_taps(xy: vec2<i32>, px: Pixel, size: vec2<i32>) {
    let o = px.own;
    let d = px.depth;
    let coc = px.coc;
    let coc2 = coc * coc;
    // Integer aperture radius: every tap whose deformed squared distance is
    // inside the region is included. The centre (r²=0 <= coc²>=0) is always in,
    // so the running weight is never zero.
    let ri = i32(ceil(coc));
    let t = vec4<f32>(p.threshold);
    let weighted = p.weighted != 0u;
    let tonal = p.tonal != 0u;

    // **Pass one: the brightest excess in the aperture, per channel**, M. The
    // power of a dark tap can be below the smallest f32, which leaves black holes
    // and speckle. Factoring M out first is an exact identity:
    //     (Σ w·c^p / Σw)^(1/p)  =  M · (Σ w·(c/M)^p / Σw)^(1/p)
    // The brightest tap then contributes exactly 1, so nothing underflows and no
    // floor is needed. An untonal gather skips this second walk.
    var peak = vec4<f32>(0.0);
    if (tonal) {
        for (var dy = -ri; dy <= ri; dy++) {
            for (var dx = -ri; dx <= ri; dx++) {
                if (aperture_r2(dx, dy, coc2) < 0.0) {
                    continue;
                }
                let ox = xy.x + dx;
                let oy = xy.y + dy;
                var sx = ox;
                var sy = oy;
                if (p.repeat_edge != 0u) {
                    sx = clamp(ox, 0, size.x - 1);
                    sy = clamp(oy, 0, size.y - 1);
                } else if (ox < 0 || oy < 0 || ox >= size.x || oy >= size.y) {
                    continue;
                }
                let c = textureLoad(src, vec2<i32>(sx, sy), 0);
                peak = max(peak, max(c - t, vec4<f32>(0.0)));
            }
        }
    }

    var acc_lo = vec4<f32>(0.0);
    var acc_hi = vec4<f32>(0.0);
    var n = 0.0;

    for (var dy = -ri; dy <= ri; dy++) {
        for (var dx = -ri; dx <= ri; dx++) {
            let r2 = aperture_r2(dx, dy, coc2);
            if (r2 < 0.0) {
                continue;
            }
            var w = select(1.0, tap_weight(r2, coc2), weighted);

            let ox = xy.x + dx;
            let oy = xy.y + dy;
            var sx = ox;
            var sy = oy;
            if (p.repeat_edge != 0u) {
                sx = clamp(ox, 0, size.x - 1);
                sy = clamp(oy, 0, size.y - 1);
            } else if (ox < 0 || oy < 0 || ox >= size.x || oy >= size.y) {
                // Transparent contributes nothing AND keeps its weight, so a
                // gather running off the frame darkens toward the edge rather
                // than brightening — the reading the blur family already gives.
                n += w;
                continue;
            }

            // Edge leak: a tap across a depth discontinuity and in FRONT of this
            // pixel is sharp foreground colour bleeding into a defocused
            // background. Pull it back rather than drop it, so the suppression
            // is continuous in the slider.
            if (weighted && p.remove_edge_leak > 0.0 && p.depth_bound != 0u) {
                let dt = depth_at(vec2<i32>(sx, sy));
                if (abs(dt - d) > p.detect_edge_threshold && dt < d) {
                    w *= 1.0 - p.remove_edge_leak;
                }
            }

            let c = textureLoad(src, vec2<i32>(sx, sy), 0);
            if (tonal) {
                acc_lo += min(c, t) * w;
                // Normalised by the brightest excess, so the ratio is in [0, 1]
                // and its power cannot underflow (see pass one). A zero peak
                // means nothing in the aperture is above the threshold; the
                // excess term is then zero and the plain average is the whole
                // answer.
                let excess = max(c - t, vec4<f32>(0.0));
                let ratio = select(
                    vec4<f32>(0.0),
                    excess / max(peak, vec4<f32>(1e-30)),
                    peak > vec4<f32>(0.0),
                );
                acc_hi += pow(ratio, vec4<f32>(p.bokeh_power)) * w;
            } else {
                // The historical accumulation, unchanged: one sum, no split,
                // and with w a literal 1 on the unweighted path the multiply
                // is exact.
                acc_lo += c * w;
            }
            n += w;
        }
    }
    if (n <= 0.0) {
        textureStore(dst, xy, zebra(xy, o, coc));
        return;
    }

    // M · (mean of the normalised powers)^(1/p) — the identity pass one factored
    // out, put back together. No floor: the brightest tap contributes exactly 1
    // to the sum, so the mean is at least its share of the weight.
    var rooted = vec4<f32>(0.0);
    if (tonal) {
        rooted = select(
            vec4<f32>(0.0),
            peak * pow(acc_hi / n, vec4<f32>(1.0 / p.bokeh_power)),
            peak > vec4<f32>(0.0),
        );
    }
    let v = acc_lo / n + rooted;
    draw(xy, px, v);
}

// For apertures of 8 px or less, a star, or Remove edge leak.
@compute @workgroup_size(8, 8)
fn dof_taps(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    let px = look(xy, size);
    if (px.live) {
        by_taps(xy, px, size);
    }
}

const SIDE: i32 = 16;
const HALF: i32 = 8;
// Runs of four texels the bank holds, one to an invocation.
const RUNS: u32 = 240u;

var<workgroup> reach: atomic<u32>;
var<workgroup> tile_reach: u32;
// Rows of the picture around the tile, summed outward from its middle column.
var<workgroup> bank: array<vec4<f32>, 960>;

fn source(at: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    if (p.repeat_edge != 0u) {
        return textureLoad(src, clamp(at, vec2<i32>(0), size - 1), 0);
    }
    if (any(at < vec2<i32>(0)) || any(at >= size)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(src, at, 0);
}

fn raised(c: vec4<f32>) -> vec4<f32> {
    let excess = min(max(c - vec4<f32>(p.threshold), vec4<f32>(0.0)), vec4<f32>(1e5));
    return select(vec4<f32>(0.0), pow(excess, vec4<f32>(p.bokeh_power)), excess > vec4<f32>(0.0));
}

// The first and last tap of a row of the aperture, exactly those aperture_r2
// lets in. Empty when the last is before the first.
fn row_taps(dy: i32, coc2: f32) -> vec2<i32> {
    if (p.circle != 0u) {
        let q = coc2 - f32(dy * dy);
        if (q < 0.0) {
            return vec2<i32>(0, -1);
        }
        var h = floor(sqrt(q));
        h += select(0.0, 1.0, (h + 1.0) * (h + 1.0) <= q);
        h -= select(0.0, 1.0, h * h > q);
        return vec2<i32>(-i32(h), i32(h));
    }
    let c = p.roundness;
    let y = f32(dy) * p.aspect_y;
    let edge2 = p.apothem2 * coc2;
    let r = sqrt(coc2) + 1.0;
    var low = -r;
    var high = r;
    for (var k = 0u; k < min(p.blade_count, MAX_BLADES); k++) {
        let n = p.blade_normals[k];
        let e = n.y * y;
        let qa = (1.0 - c) * n.x * n.x + c * p.apothem2;
        let qb = (1.0 - c) * n.x * e;
        let qc = (1.0 - c) * e * e + c * p.apothem2 * y * y - edge2;
        let one_side = c * y * y < coc2 * n.x * n.x;
        if (!one_side && e <= 0.0) {
            continue;
        }
        let disc = qb * qb - qa * qc;
        if (qa <= 0.0 || disc < 0.0) {
            if (qc > 0.0) {
                return vec2<i32>(0, -1);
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
    low /= p.aspect_x;
    high /= p.aspect_x;
    // Close to a whole tap the test itself decides.
    var ends = vec2<i32>(i32(ceil(low)), i32(floor(high)));
    let near = vec2<f32>(round(low), round(high));
    if (abs(low - near.x) < 0.01) {
        ends.x = i32(near.x) + select(1, 0, aperture_r2(i32(near.x), dy, coc2) >= 0.0);
    }
    if (abs(high - near.y) < 0.01) {
        ends.y = i32(near.y) - select(1, 0, aperture_r2(i32(near.y), dy, coc2) >= 0.0);
    }
    return ends;
}

// Columns a to b of a banked row, counted from the tile's middle.
fn span(row: u32, side: i32, a: i32, b: i32) -> vec4<f32> {
    var s = vec4<f32>(0.0);
    if (a < 0) {
        s += bank[row + u32(-1 - a)];
        if (b < -1) {
            s -= bank[row + u32(-2 - b)];
        }
    }
    if (b >= 0) {
        s += bank[row + u32(side + b)];
        if (a > 0) {
            s -= bank[row + u32(side + a - 1)];
        }
    }
    return s;
}

fn squares(k: i32) -> i32 {
    return k * (k + 1) * (2 * k + 1) / 6;
}

// The taps of by_taps, a whole row of them at a time.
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
    let tonal = p.tonal != 0u;
    let leak = p.remove_edge_leak > 0.0 && p.depth_bound != 0u;

    let px = look(xy, size);
    let coc = px.coc;
    let live = px.live;
    if (live) {
        atomicMax(&reach, u32(ceil(coc)));
    }
    workgroupBarrier();
    if (li == 0u) {
        tile_reach = min(atomicLoad(&reach), 1024u);
    }
    let r = i32(workgroupUniformLoad(&tile_reach));
    if (r == 0) {
        return;
    }

    let coc2 = coc * coc;
    let ri = i32(ceil(coc));
    let t = vec4<f32>(p.threshold);
    var acc_lo = vec4<f32>(0.0);
    var acc_hi = vec4<f32>(0.0);
    var n = 0.0;

    let moments = select(1u, 3u, p.rim != 0.0);
    let layers = moments * select(1u, 2u, tonal);
    let half_runs = u32(r + HALF + 3) / 4u;
    let side = i32(half_runs) * 4;
    let row_runs = 2u * half_runs * layers;
    let rows = i32(RUNS / row_runs);
    if (rows > 0 && !leak && (p.circle != 0u || p.roundness >= 0.0)) {
        let mid = i32(wid.x) * SIDE + HALF;
        let top = i32(wid.y) * SIDE - r;
        let whole = SIDE + 2 * r;
        let layer_len = u32(2 * side);
        let row_len = layer_len * layers;
        let own_row = i32(li / row_runs);
        let own_layer = (li % row_runs) / (2u * half_runs);
        let own_run = (li % row_runs) % (2u * half_runs);
        let own_at = u32(own_row) * row_len + own_layer * layer_len + own_run * 4u;
        let own_left = own_run < half_runs;
        let runs_in = select(own_run - half_runs, own_run, own_left);
        for (var first = 0; first < whole; first += rows) {
            let works = own_row < rows && first + own_row < whole;
            if (works) {
                var sum = vec4<f32>(0.0);
                for (var i = 0; i < 4; i++) {
                    let out = i32(runs_in) * 4 + i;
                    let u = select(out, -1 - out, own_left);
                    // One infinite pixel would turn the rest of its row to NaN.
                    let at = vec2<i32>(mid + u, top + first + own_row);
                    let c = clamp(source(at, size), vec4<f32>(-1e5), vec4<f32>(1e5));
                    var v = c;
                    if (own_layer >= moments) {
                        v = raised(c);
                    } else if (tonal) {
                        v = min(c, t);
                    }
                    let m = own_layer % moments;
                    v *= select(select(f32(u * u), f32(u), m == 1u), 1.0, m == 0u);
                    sum += v;
                    bank[own_at + u32(i)] = sum;
                }
            }
            workgroupBarrier();
            var inner = vec4<f32>(0.0);
            if (works) {
                for (var q = 1u; q <= runs_in; q++) {
                    inner += bank[own_at + 3u - q * 4u];
                }
            }
            workgroupBarrier();
            if (works && runs_in > 0u) {
                for (var i = 0u; i < 4u; i++) {
                    bank[own_at + i] += inner;
                }
            }
            workgroupBarrier();
            if (live) {
                for (var row = 0; row < rows; row++) {
                    let sy = top + first + row;
                    let dy = sy - xy.y;
                    if (abs(dy) > ri) {
                        continue;
                    }
                    let ends = row_taps(dy, coc2);
                    if (ends.y < ends.x) {
                        continue;
                    }
                    let q = xy.x - mid;
                    let a = q + ends.x;
                    let b = q + ends.y;
                    let at = u32(row) * row_len;
                    var count = f32(ends.y - ends.x + 1);
                    var flat_w = 1.0;
                    var bend = 0.0;
                    if (moments == 3u) {
                        // tap_weight as flat_w + bend * dx * dx, never below zero.
                        let y = f32(dy) * p.aspect_y;
                        flat_w = coc2 + p.rim * (2.0 * y * y - coc2);
                        bend = 2.0 * p.rim * p.aspect_x * p.aspect_x;
                        count = flat_w * count + bend * f32(squares(ends.y) - squares(ends.x - 1));
                    }
                    n += count;
                    if (moments == 3u && ri <= 4) {
                        // So little weight that a sum's rounding would show.
                        for (var dx = ends.x; dx <= ends.y; dx++) {
                            let w = flat_w + bend * f32(dx * dx);
                            let c = clamp(source(vec2<i32>(xy.x + dx, sy), size), vec4<f32>(-1e5), vec4<f32>(1e5));
                            acc_lo += select(c, min(c, t), tonal) * w;
                            if (tonal) {
                                acc_hi += raised(c) * w;
                            }
                        }
                        continue;
                    }
                    var s = span(at, side, a, b) * flat_w;
                    if (moments == 3u) {
                        let fq = f32(q);
                        s = s + bend * (span(at + 2u * layer_len, side, a, b)
                            - 2.0 * fq * span(at + layer_len, side, a, b)
                            + fq * fq * span(at, side, a, b));
                    }
                    acc_lo += s;
                    if (!tonal) {
                        continue;
                    }
                    if (a > 0 || b < -1) {
                        // A root makes much of a small error, so nothing is
                        // taken away here: a short row is walked.
                        for (var dx = ends.x; dx <= ends.y; dx++) {
                            let w = flat_w + bend * f32(dx * dx);
                            acc_hi += raised(source(vec2<i32>(xy.x + dx, sy), size)) * w;
                        }
                        continue;
                    }
                    let hi_at = at + moments * layer_len;
                    var h = span(hi_at, side, a, b) * flat_w;
                    if (moments == 3u) {
                        let fq = f32(q);
                        h = h + bend * (span(hi_at + 2u * layer_len, side, a, b)
                            - 2.0 * fq * span(hi_at + layer_len, side, a, b)
                            + fq * fq * span(hi_at, side, a, b));
                    }
                    acc_hi += h;
                }
            }
            workgroupBarrier();
        }
    } else {
        if (live) {
            by_taps(xy, px, size);
        }
        return;
    }
    if (!live) {
        return;
    }
    if (n <= 0.0) {
        textureStore(dst, xy, zebra(xy, px.own, coc));
        return;
    }

    var rooted = vec4<f32>(0.0);
    if (tonal) {
        rooted = select(
            vec4<f32>(0.0),
            pow(max(acc_hi, vec4<f32>(0.0)) / n, vec4<f32>(1.0 / p.bokeh_power)),
            acc_hi > vec4<f32>(0.0),
        );
    }
    let v = acc_lo / n + rooted;
    draw(xy, px, v);
}
