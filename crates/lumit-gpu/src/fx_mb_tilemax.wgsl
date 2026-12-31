// Dominant-motion tile reduction for Motion blur
// (docs/impl/optical-flow.md §4.5 item 3). The CPU twin is
// `lumit_core::fx::cpu::motion_blur_tiles`. A workgroup shares out one tile and
// keeps the longest vector, the first of equals in raster order, so ties land on
// the same pixel and the winning vector is a copy rather than an average, which
// makes the two bit-identical rather than close.
//
// The score is confidence-weighted length, not raw length: a badly matched patch
// can produce one wild long vector, and the weighting stops it capturing the tile
// away from a slower vector the measurement actually believes. That matters
// because the blur kernel hands uncertain pixels this vector to borrow.
//
// The weight is floored at SCORE_FLOOR rather than running to zero. A region
// where nothing matched — smoke, a muzzle flash, fast water — would otherwise
// score zero everywhere and read as still, handing a zero direction to exactly
// the pixels that most need a borrowed one.
//
// In: the flow field (rgba32float, .xy motion, .z confidence). Out: one texel
// per tile, `(u, v, score, 0)`, also rgba32float — the vectors must stay exact
// f32 to match an f32 oracle.

const SCORE_FLOOR: f32 = 0.25;

// Scalars, not a vec3 tail: a vec3<i32> aligns to 16 bytes and would silently
// make this struct 32 bytes against the host's 16.
struct Params {
    tile: i32,
    vector_scale: f32,  // px@raster a full Motion vectors channel means
    pad1: i32,
    pad2: i32,
};

@group(0) @binding(0) var flow: texture_2d<f32>;
@group(0) @binding(1) var tiles: texture_storage_2d<rgba32float, write>;
@group(0) @binding(2) var<uniform> p: Params;

// A supplied **Motion vectors** layer read as a flow field (docs/08
// §3.2) — the twin of lumit_core::fx::cpu::motion_vectors_field. Red is
// sideways, green is up-and-down, mid-grey is standing still, and
// `vector_scale` says how many pixels a full channel means. Confidence is 1
// everywhere: a supplied vector is not a measurement that can have failed.
//
// It shares this file's layout (a picture in, an rgba32float field out, one
// uniform) so it needs no seam of its own: `flow` is the vectors layer here
// and `tiles` is the field. Everything downstream — the reduction above, the
// blur itself — then reads one kind of field and knows nothing about where it
// came from.
@compute @workgroup_size(8, 8)
fn mb_vectors(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(tiles));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let m = textureLoad(flow, xy, 0);
    textureStore(tiles, xy, vec4<f32>(
        (m.r - 0.5) * p.vector_scale,
        (m.g - 0.5) * p.vector_scale,
        1.0,
        0.0,
    ));
}

var<workgroup> scores: array<f32, 64>;
var<workgroup> places: array<vec2<i32>, 64>;

@compute @workgroup_size(8, 8)
fn mb_tilemax(
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let size = vec2<i32>(textureDimensions(flow));
    let t = vec2<i32>(tile.xy);
    let share = (p.tile + 7) / 8;
    let from_px = t * p.tile + vec2<i32>(lid.xy) * share;
    let to_px = min(min(from_px + share, (t + 1) * p.tile), size);
    var best = from_px;
    var best_score = -1.0;
    for (var py = from_px.y; py < to_px.y; py++) {
        for (var px = from_px.x; px < to_px.x; px++) {
            let f = textureLoad(flow, vec2<i32>(px, py), 0);
            let trust = SCORE_FLOOR + (1.0 - SCORE_FLOOR) * clamp(f.z, 0.0, 1.0);
            let score = trust * sqrt(f.x * f.x + f.y * f.y);
            if (score > best_score) {
                best_score = score;
                best = vec2<i32>(px, py);
            }
        }
    }
    scores[li] = best_score;
    places[li] = best;
    workgroupBarrier();
    if (li != 0u) {
        return;
    }
    for (var i = 1u; i < 64u; i++) {
        let at = places[i];
        let first = at.y < best.y || (at.y == best.y && at.x < best.x);
        if (scores[i] > best_score || (scores[i] == best_score && first)) {
            best_score = scores[i];
            best = at;
        }
    }
    if (best_score < 0.0) {
        textureStore(tiles, t, vec4<f32>(0.0));
        return;
    }
    textureStore(tiles, t, vec4<f32>(textureLoad(flow, best, 0).xy, best_score, 0.0));
}
