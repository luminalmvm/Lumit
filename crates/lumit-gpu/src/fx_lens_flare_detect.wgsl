// Lens flare Matte-mode source detection (docs/08 §3.27, docs/impl/
// lens-flare.md §6): find the brightest sources in the matte layer's
// rendered picture and turn them into the frame's flare lights. Mirrors
// lumit_core::fx::lens_flare::detect_lights op-for-op — the CPU function is
// the oracle — and is deterministic by construction: the tile reduction
// merges fixed-order partials, and the top-K pass runs on a single thread.
//
//   detect_tiles — one workgroup per DETECT_TILE-sided cell: each thread
//                  scans a strided share of the cell's pixels for the
//                  brightest (Rec. 709 luma; ties to the lowest linear
//                  index), thread 0 merges the partials in thread order.
//   detect_count — one thread a cell: how much light the cell stands for,
//                  averaged over every place the cells could sit
//                  (lumit_core `tile_counts`).
//   detect_pick  — one thread: lit cells whose lit pixels touch across
//                  the edge between them, corners included, join into
//                  patches; each patch's flux is summed, and the
//                  top-MAX_SOURCES patches by flux (ties to the lower first
//                  cell) become the lights, area and all; dead slots zeroed.
//   detect_gather, detect_shape — the map of each light's own shape, for the
//                  effects that flare it cell by cell.

// What one tile knows about the light inside it — the WGSL twin of
// lumit_core's `TileStat`. Earlier this was the brightest pixel
// alone, which is what made flares JUMP on footage: which pixel is brightest
// inside a practical changes frame to frame with sensor noise, so the light's
// position hopped about inside a source that had not moved.
struct Tile {
    // Still how anchors are ranked and gated, so a small bright source is
    // still found.
    luma: f32,
    index: u32,
    // Sum of gates, and of colour x gate: their ratio is the mean colour of
    // the light in this tile, which one sparkle cannot define.
    wsum: f32,
    csum_r: f32,
    csum_g: f32,
    csum_b: f32,
    // Sum of luma x gate and its first moments: the tile's flux and where in
    // the tile that flux sits.
    fsum: f32,
    fx: f32,
    fy: f32,
    // The pick pass's own: the cell this one joins (itself for a patch's
    // first cell), and, on a patch's first cell, the whole patch's sums.
    parent: u32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    cen_x: f32,
    cen_y: f32,
    cen_w: f32,
    spr_x: f32,
    spr_y: f32,
    // Which pixels along the tile's edges are lit, one bit a pixel: the left
    // column low and the right high, then the top row and the bottom.
    edge_lr: u32,
    edge_tb: u32,
    lo_x: f32,
    lo_y: f32,
    hi_x: f32,
    hi_y: f32,
    fxx: f32,
    fxy: f32,
    fyy: f32,
    count: f32,
    slot: u32,
    all_r: f32,
    all_g: f32,
    all_b: f32,
};

struct DetectParams {
    w: u32,
    h: u32,
    tiles_x: u32,
    tiles_y: u32,
    threshold: f32,
    softness: f32,
    // 1 = a detected source's own colour tints its flare; 0 = white through
    // the tint alone.
    use_source_colour: u32,
    // 1 = read the matte inverted (1 - rgb), the Matte row's Invert;
    // the twin of `detect_lights`'s `invert`, applied at every load below.
    invert: u32,
    // Scene-linear Light tint, multiplied into every detected light.
    tint_r: f32,
    tint_g: f32,
    tint_b: f32,
    max_lights: u32,
    // Raster pixels per composition pixel.
    scale: f32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(0) @binding(0) var matte_tex: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> tiles: array<Tile>;
@group(0) @binding(2) var<storage, read_write> lights: array<Light>;
@group(0) @binding(3) var<uniform> dp: DetectParams;
@group(0) @binding(4) var<storage, read_write> sums: array<atomic<i32>>;

const DETECT_TILE: u32 = 16u;

// The soft gate (== lens_flare::threshold_gate): one-sided — closed
// at and below the threshold, fully open a softness above it. Declared
// before its first use, which WGSL requires.
// The Matte row's Invert, at the one place the matte is read: the
// flare owns its matte, so it inverts the raw RGBA itself rather than through
// the dispatch seam's grey `matte_prepare` pass.
fn matte_rgb(xy: vec2<i32>) -> vec3<f32> {
    let c = textureLoad(matte_tex, xy, 0).rgb;
    if (dp.invert != 0u) {
        return vec3<f32>(1.0) - c;
    }
    return c;
}

fn gate(luma: f32) -> f32 {
    if (dp.softness <= 0.0) {
        return f32(luma > dp.threshold);
    }
    let t = clamp((luma - dp.threshold) / dp.softness, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

var<workgroup> partial_luma: array<f32, 64>;
var<workgroup> partial_index: array<u32, 64>;
var<workgroup> partial_w: array<f32, 64>;
var<workgroup> partial_c: array<vec3<f32>, 64>;
var<workgroup> partial_f: array<f32, 64>;
var<workgroup> partial_fx: array<f32, 64>;
var<workgroup> partial_fy: array<f32, 64>;
var<workgroup> partial_lr: array<u32, 64>;
var<workgroup> partial_tb: array<u32, 64>;
var<workgroup> partial_box: array<vec4<f32>, 64>;
var<workgroup> partial_m2: array<vec3<f32>, 64>;

@compute @workgroup_size(8, 8)
fn detect_tiles(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let tile_x0 = wg.x * DETECT_TILE;
    let tile_y0 = wg.y * DETECT_TILE;
    var best_luma = -1.0;
    var best_index = 0u;
    var wsum = 0.0;
    var csum = vec3<f32>(0.0);
    var fsum = 0.0;
    var fx = 0.0;
    var fy = 0.0;
    var lr = 0u;
    var tb = 0u;
    var box = vec4<f32>(f32(DETECT_TILE), f32(DETECT_TILE), 0.0, 0.0);
    var m2 = vec3<f32>(0.0);
    // Each thread strides the tile 8 apart in both axes: 4×4 pixels each.
    // Row-major visit order per thread keeps its own tie-break at the
    // lowest linear index; the merge below keeps the global one.
    for (var oy = lid.y; oy < DETECT_TILE; oy = oy + 8u) {
        let y = tile_y0 + oy;
        if (y >= dp.h) {
            continue;
        }
        for (var ox = lid.x; ox < DETECT_TILE; ox = ox + 8u) {
            let x = tile_x0 + ox;
            if (x >= dp.w) {
                continue;
            }
            let c = matte_rgb(vec2<i32>(i32(x), i32(y)));
            let luma = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
            let index = y * dp.w + x;
            if (luma > best_luma || (luma == best_luma && index < best_index)) {
                best_luma = luma;
                best_index = index;
            }
            // Every lit pixel contributes, not just the brightest.
            let g = gate(luma);
            if (g > 0.0) {
                let f = luma * g;
                wsum = wsum + g;
                csum = csum + max(c, vec3<f32>(0.0)) * g;
                fsum = fsum + f;
                fx = fx + f32(x) * f;
                fy = fy + f32(y) * f;
                let o = vec2<f32>(f32(ox), f32(oy));
                box = vec4<f32>(min(box.xy, o + 1.0 - g), max(box.zw, o + g));
                m2 = m2 + vec3<f32>(o.x * o.x, o.x * o.y, o.y * o.y) * f;
                if (ox == 0u) {
                    lr = lr | (1u << oy);
                }
                if (ox == DETECT_TILE - 1u) {
                    lr = lr | (1u << (16u + oy));
                }
                if (oy == 0u) {
                    tb = tb | (1u << ox);
                }
                if (oy == DETECT_TILE - 1u) {
                    tb = tb | (1u << (16u + ox));
                }
            }
        }
    }
    partial_luma[li] = best_luma;
    partial_index[li] = best_index;
    partial_w[li] = wsum;
    partial_c[li] = csum;
    partial_f[li] = fsum;
    partial_fx[li] = fx;
    partial_fy[li] = fy;
    partial_lr[li] = lr;
    partial_tb[li] = tb;
    partial_box[li] = box;
    partial_m2[li] = m2;
    workgroupBarrier();
    if (li == 0u) {
        var luma = -1.0;
        var index = 0u;
        var w_all = 0.0;
        var c_all = vec3<f32>(0.0);
        var f_all = 0.0;
        var fx_all = 0.0;
        var fy_all = 0.0;
        var lr_all = 0u;
        var tb_all = 0u;
        var box_all = vec4<f32>(f32(DETECT_TILE), f32(DETECT_TILE), 0.0, 0.0);
        var m2_all = vec3<f32>(0.0);
        // Thread order, so the sums are the same numbers in the same order
        // every run — the determinism docs/14 requires.
        for (var i = 0u; i < 64u; i = i + 1u) {
            let pl = partial_luma[i];
            let pi = partial_index[i];
            if (pl > luma || (pl == luma && pi < index)) {
                luma = pl;
                index = pi;
            }
            w_all = w_all + partial_w[i];
            c_all = c_all + partial_c[i];
            f_all = f_all + partial_f[i];
            fx_all = fx_all + partial_fx[i];
            fy_all = fy_all + partial_fy[i];
            lr_all = lr_all | partial_lr[i];
            tb_all = tb_all | partial_tb[i];
            let b = partial_box[i];
            box_all = vec4<f32>(min(box_all.xy, b.xy), max(box_all.zw, b.zw));
            m2_all = m2_all + partial_m2[i];
        }
        var t: Tile;
        t.luma = luma;
        t.index = index;
        t.wsum = w_all;
        t.csum_r = c_all.r;
        t.csum_g = c_all.g;
        t.csum_b = c_all.b;
        t.fsum = f_all;
        t.fx = fx_all;
        t.fy = fy_all;
        t.parent = 0u;
        t.acc_r = 0.0;
        t.acc_g = 0.0;
        t.acc_b = 0.0;
        t.cen_x = 0.0;
        t.cen_y = 0.0;
        t.cen_w = 0.0;
        t.spr_x = 0.0;
        t.spr_y = 0.0;
        t.edge_lr = lr_all;
        t.edge_tb = tb_all;
        t.lo_x = box_all.x;
        t.lo_y = box_all.y;
        t.hi_x = box_all.z;
        t.hi_y = box_all.w;
        t.fxx = m2_all.x;
        t.fxy = m2_all.y;
        t.fyy = m2_all.z;
        t.count = 0.0;
        t.slot = 0u;
        t.all_r = 0.0;
        t.all_g = 0.0;
        t.all_b = 0.0;
        tiles[wg.y * dp.tiles_x + wg.x] = t;
    }
}

fn step_to(at: f32, a: vec4<f32>, b: vec4<f32>, on: vec4<bool>, last: f32) -> f32 {
    let m = min(
        select(vec4<f32>(last), a, on & (a > vec4<f32>(at))),
        select(vec4<f32>(last), b, on & (b > vec4<f32>(at))),
    );
    return min(last, min(min(m.x, m.y), min(m.z, m.w)));
}

fn tile_gate(x: i32, y: i32) -> f32 {
    if (x < 0 || y < 0 || x >= i32(dp.tiles_x) || y >= i32(dp.tiles_y)) {
        return 0.0;
    }
    return gate(tiles[u32(y) * dp.tiles_x + u32(x)].luma);
}

fn counted(x: i32, y: i32, me: u32) -> f32 {
    if (x < 0 || y < 0) {
        return 0.0;
    }
    let side = f32(DETECT_TILE);
    let scale = clamp(min(dp.scale, f32(min(dp.w, dp.h)) / 64.0), 1.0 / 64.0, 1.0);
    let reach = (side - 1.0) * scale;
    let last = clamp(
        vec2<f32>(f32(dp.w), f32(dp.h)) - reach - vec2<f32>(f32(x), f32(y)) * side,
        vec2<f32>(0.0),
        vec2<f32>(side),
    );
    let gates = vec4<f32>(
        tile_gate(x, y),
        tile_gate(x + 1, y),
        tile_gate(x, y + 1),
        tile_gate(x + 1, y + 1),
    );
    let on = gates > vec4<f32>(0.0);
    let base = u32(y) * dp.tiles_x + u32(x);
    let most = dp.tiles_x * dp.tiles_y - 1u;
    let a = tiles[base];
    let b = tiles[min(base + 1u, most)];
    let c = tiles[min(base + dp.tiles_x, most)];
    let d = tiles[min(base + dp.tiles_x + 1u, most)];
    let off = vec4<f32>(0.0, side, 0.0, side);
    let from_x = max(off + vec4<f32>(a.lo_x, b.lo_x, c.lo_x, d.lo_x) - reach, vec4<f32>(0.0));
    let upto_x = min(off + vec4<f32>(a.hi_x, b.hi_x, c.hi_x, d.hi_x), vec4<f32>(last.x));
    let from_y = max(off.xxyy + vec4<f32>(a.lo_y, b.lo_y, c.lo_y, d.lo_y) - reach, vec4<f32>(0.0));
    let upto_y = min(off.xxyy + vec4<f32>(a.hi_y, b.hi_y, c.hi_y, d.hi_y), vec4<f32>(last.y));
    let lit = vec4<f32>(a.wsum, b.wsum, c.wsum, d.wsum);
    let mine = vec4<u32>(0u, 1u, 2u, 3u) == vec4<u32>(me);
    var out = 0.0;
    var top = 0.0;
    for (var j = 0u; j < 9u && top < last.y; j = j + 1u) {
        let bottom = step_to(top, from_y, upto_y, on, last.y);
        let my = vec4<f32>(0.5 * (top + bottom));
        let row = on & (my > from_y) & (my < upto_y);
        var left = 0.0;
        for (var i = 0u; i < 9u && left < last.x; i = i + 1u) {
            let right = step_to(left, from_x, upto_x, on, last.x);
            let mx = vec4<f32>(0.5 * (left + right));
            let held = row & (mx > from_x) & (mx < upto_x);
            if (any(held & mine)) {
                let g = select(vec4<f32>(0.0), gates, held);
                let l = select(vec4<f32>(0.0), lit, held);
                let strongest = max(max(g.x, g.y), max(g.z, g.w));
                out = out + (right - left) * (bottom - top) * strongest
                    * dot(l, vec4<f32>(mine)) / dot(l, vec4<f32>(1.0));
            }
            left = right;
        }
        top = bottom;
    }
    return out / (side * scale * side * scale);
}

@compute @workgroup_size(8, 8)
fn detect_count(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= dp.tiles_x || gid.y >= dp.tiles_y) {
        return;
    }
    let at = vec2<i32>(gid.xy);
    if (tile_gate(at.x, at.y) <= 0.0) {
        return;
    }
    tiles[gid.y * dp.tiles_x + gid.x].count = counted(at.x, at.y, 0u)
        + counted(at.x - 1, at.y, 1u)
        + counted(at.x, at.y - 1, 2u)
        + counted(at.x - 1, at.y - 1, 3u);
}

// lumit_core's `cut_fade`: none of a kept light's strength at the cut,
// all of it at half as much again, smoothly between.
fn cut_fade(flux: f32, cut: f32) -> f32 {
    if (cut <= 0.0) {
        return 1.0;
    }
    let t = clamp((flux - cut) / (0.5 * cut), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn lit(t: u32) -> bool {
    let l = tiles[t].luma;
    return l > 0.0 && gate(l) > 0.0;
}

// The first cell of t's patch, halving the path on the way as lumit_core's
// `detect_lights` does, so both sides leave the same table behind.
fn find(t_in: u32) -> u32 {
    var t = t_in;
    loop {
        let p = tiles[t].parent;
        if (p == t) {
            break;
        }
        let gp = tiles[p].parent;
        tiles[t].parent = gp;
        t = gp;
    }
    return t;
}

// Whether a lit edge pixel in `a` touches one of the three facing pixels
// in `b`, both 16-bit edge masks.
fn meets(a: u32, b: u32) -> bool {
    return (a & (b | (b << 1u) | (b >> 1u)) & 0xffffu) != 0u;
}

fn join(a_in: u32, b_in: u32, touching: bool) {
    if (!touching || !lit(b_in)) {
        return;
    }
    let a = find(a_in);
    let b = find(b_in);
    tiles[max(a, b)].parent = min(a, b);
}

@compute @workgroup_size(1)
fn detect_pick(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x != 0u) {
        return;
    }
    let tile_count = dp.tiles_x * dp.tiles_y;
    let tx = dp.tiles_x;
    // Patches: lit cells whose lit pixels touch across the shared edge or
    // corner, joined in reading order against the four neighbours already
    // visited.
    for (var t = 0u; t < tile_count; t = t + 1u) {
        tiles[t].parent = t;
        if (!lit(t)) {
            continue;
        }
        let x = t % tx;
        let y = t / tx;
        let lr = tiles[t].edge_lr;
        let tb = tiles[t].edge_tb;
        if (x > 0u) {
            join(t, t - 1u, meets(lr, tiles[t - 1u].edge_lr >> 16u));
        }
        if (x > 0u && y > 0u) {
            let n = t - tx - 1u;
            join(t, n, (tb & 1u) != 0u && (tiles[n].edge_tb >> 31u) != 0u);
        }
        if (y > 0u) {
            join(t, t - tx, meets(tb, tiles[t - tx].edge_tb >> 16u));
        }
        if (x + 1u < tx && y > 0u) {
            let n = t - tx + 1u;
            join(t, n, ((tb >> 15u) & 1u) != 0u && ((tiles[n].edge_tb >> 16u) & 1u) != 0u);
        }
    }
    // Each patch's light, summed onto its first cell in reading order.
    for (var t = 0u; t < tile_count; t = t + 1u) {
        if (!lit(t)) {
            continue;
        }
        let root = find(t);
        let tl = tiles[t];
        tiles[t].parent = root;
        // The tile's MEAN colour over its lit pixels, not its brightest
        // pixel's: one sparkle among a thousand lit pixels now
        // shifts the colour by a thousandth instead of defining it.
        var src = vec3<f32>(1.0, 1.0, 1.0);
        if (dp.use_source_colour == 1u) {
            if (tl.wsum > 0.0) {
                src = vec3<f32>(tl.csum_r, tl.csum_g, tl.csum_b) / tl.wsum;
                tiles[root].all_r = tiles[root].all_r + tl.csum_r;
                tiles[root].all_g = tiles[root].all_g + tl.csum_g;
                tiles[root].all_b = tiles[root].all_b + tl.csum_b;
            } else {
                let px = tl.index % dp.w;
                let py = tl.index / dp.w;
                let c = matte_rgb(vec2<i32>(i32(px), i32(py)));
                src = max(c, vec3<f32>(0.0));
            }
        }
        tiles[root].acc_r = tiles[root].acc_r + src.r * tl.count;
        tiles[root].acc_g = tiles[root].acc_g + src.g * tl.count;
        tiles[root].acc_b = tiles[root].acc_b + src.b * tl.count;
        let corner = vec2<f32>(f32(t % tx), f32(t / tx)) * f32(DETECT_TILE);
        let box = corner.xyxy + vec4<f32>(tl.lo_x, tl.lo_y, tl.hi_x, tl.hi_y);
        if (root == t) {
            tiles[t].lo_x = box.x;
            tiles[t].lo_y = box.y;
            tiles[t].hi_x = box.z;
            tiles[t].hi_y = box.w;
        } else {
            tiles[root].lo_x = min(tiles[root].lo_x, box.x);
            tiles[root].lo_y = min(tiles[root].lo_y, box.y);
            tiles[root].hi_x = max(tiles[root].hi_x, box.z);
            tiles[root].hi_y = max(tiles[root].hi_y, box.w);
        }
        // The tile's own first moments carry straight over, so no pixel
        // anywhere can move the source's position on its own.
        tiles[root].cen_x = tiles[root].cen_x + tl.fx;
        tiles[root].cen_y = tiles[root].cen_y + tl.fy;
        tiles[root].cen_w = tiles[root].cen_w + tl.fsum;
        if (tl.fsum > 0.0) {
            let mx = tl.fx / tl.fsum;
            let my = tl.fy / tl.fsum;
            tiles[root].spr_x = tiles[root].spr_x + tl.fsum * mx * mx;
            tiles[root].spr_y = tiles[root].spr_y + tl.fsum * my * my;
        }
    }
    // The patches with the most light, brightest first, ties to the lower
    // first cell, in one pass: each patch slides into a running list one
    // longer than the lights kept, whose last entry is then the strongest
    // patch that missed the cut, which every kept light fades against
    // (lumit_core `cut_fade`). `var` (not `let`) for the dynamically indexed
    // arrays: lavapipe's shader compiler crashes on dynamically indexed `let`
    // arrays.
    var top_t: array<u32, 17>;
    var top_f: array<f32, 17>;
    var count = 0u;
    let cap = select(min(dp.max_lights, MAX_SOURCES), MAX_SOURCES, dp.max_lights == 0u);
    for (var t = 0u; t < tile_count; t = t + 1u) {
        if (tiles[t].parent != t || !lit(t)) {
            continue;
        }
        let flux = tiles[t].cen_w;
        if (count == cap + 1u && !(flux > top_f[cap])) {
            continue;
        }
        // Strictly brighter moves ahead, so an equal patch found later stays
        // behind the one found first.
        var at = min(count, cap);
        loop {
            if (at == 0u || !(flux > top_f[at - 1u])) {
                break;
            }
            if (at < cap + 1u) {
                top_t[at] = top_t[at - 1u];
                top_f[at] = top_f[at - 1u];
            }
            at = at - 1u;
        }
        top_t[at] = t;
        top_f[at] = flux;
        count = min(count + 1u, cap + 1u);
    }
    let picked_count = min(count, cap);
    var cut = 0.0;
    if (count > cap) {
        cut = top_f[cap];
    }

    // Zero every slot first: the trace dispatches all MAX_SOURCES of them and
    // a dead slot must carry no weight.
    for (var k = 0u; k < MAX_SOURCES; k = k + 1u) {
        var dead: Light;
        dead.pos_x = 0.0;
        dead.pos_y = 0.0;
        dead.r = 0.0;
        dead.g = 0.0;
        dead.b = 0.0;
        dead.ext_x = 0.0;
        dead.ext_y = 0.0;
        dead.fade = 0.0;
        lights[k] = dead;
        if (arrayLength(&lights) > MAX_SOURCES + k) {
            lights[MAX_SOURCES + k] = dead;
        }
    }

    // Each source becomes ONE light carrying its measured half-extent.
    // Earlier this expanded an area source into a grid of up to 5x5
    // point lights and ran the whole ray pipeline once per sample: 25x the
    // rays, and wherever a ghost was smaller than the sample spacing you saw
    // that many separate copies of the aperture. The trace integrates the
    // extent per ray now, so a bar-shaped practical draws one bar-shaped ghost
    // at a point source's cost.
    for (var k = 0u; k < picked_count; k = k + 1u) {
        // Where the light IS, is the centre of its light — not
        // whichever pixel happened to be brightest this frame. On footage
        // that pixel wanders with sensor noise and specular sparkle, and the
        // whole flare jittered with it.
        let src = tiles[top_t[k]];
        var px = f32(src.index % dp.w);
        var py = f32(src.index / dp.w);
        var ex = 0.0;
        var ey = 0.0;
        if (src.cen_w > 0.0) {
            px = src.cen_x / src.cen_w;
            py = src.cen_y / src.cen_w;
            // Half-extent as the standard deviation of the flux about that
            // centre: zero for a point, the real width for a practical.
            ex = sqrt(max(src.spr_x / src.cen_w - px * px, 0.0)) / f32(dp.w);
            ey = sqrt(max(src.spr_y / src.cen_w - py * py, 0.0)) / f32(dp.h);
        }
        var out: Light;
        out.pos_x = (px + 0.5) / f32(dp.w);
        out.pos_y = (py + 0.5) / f32(dp.h);
        let fade = cut_fade(src.cen_w, cut);
        out.r = src.acc_r * fade * dp.tint_r;
        out.g = src.acc_g * fade * dp.tint_g;
        out.b = src.acc_b * fade * dp.tint_b;
        out.ext_x = ex;
        out.ext_y = ey;
        out.fade = 0.0;
        lights[k] = out;
        tiles[top_t[k]].slot = k + 1u;
        if (arrayLength(&lights) > MAX_SOURCES + k) {
            var shape: Light;
            shape.pos_x = 0.5 * (src.lo_x + src.hi_x) / f32(dp.w);
            shape.pos_y = 0.5 * (src.lo_y + src.hi_y) / f32(dp.h);
            shape.r = SHAPE_SPARE * max(0.5 * (src.hi_x - src.lo_x), 0.5) / f32(dp.w);
            shape.g = SHAPE_SPARE * max(0.5 * (src.hi_y - src.lo_y), 0.5) / f32(dp.h);
            shape.b = f32(k);
            lights[MAX_SOURCES + k] = shape;
        }
    }
}

const SUMS: u32 = 9u;
const SUM_SCALE: f32 = 268435456.0;
const SHAPE_SPARE: f32 = 8.0 / 7.0;

struct Part {
    rgb: vec3<f32>,
    flux: f32,
    first: vec2<f32>,
    second: vec3<f32>,
};

fn add_sum(at: u32, v: f32) {
    let q = i32(round(v * SUM_SCALE));
    if (q != 0) {
        atomicAdd(&sums[at], q);
    }
}

fn add_cell(at: u32, p: Part, share: f32) {
    if (share <= 0.0) {
        return;
    }
    let i = at * SUMS;
    add_sum(i, p.rgb.x * share);
    add_sum(i + 1u, p.rgb.y * share);
    add_sum(i + 2u, p.rgb.z * share);
    add_sum(i + 3u, p.flux * share);
    add_sum(i + 4u, p.first.x * share);
    add_sum(i + 5u, p.first.y * share);
    add_sum(i + 6u, p.second.x * share);
    add_sum(i + 7u, p.second.y * share);
    add_sum(i + 8u, p.second.z * share);
}

fn give(k: u32, mid: vec2<f32>, half: vec2<f32>, corner: vec2<f32>, p: Part, whole: vec4<f32>) {
    if (p.flux <= 0.0) {
        return;
    }
    let base = (corner + 0.5 - mid) / half;
    let mean = p.first / p.flux / half;
    let at = base + mean;
    var q: Part;
    q.flux = p.flux / whole.w;
    q.rgb = select(vec3<f32>(q.flux), p.rgb / max(whole.xyz, vec3<f32>(1e-30)), whole.xyz > vec3<f32>(0.0));
    q.first = q.flux * at;
    let own = p.second / p.flux / vec3<f32>(half.x * half.x, half.x * half.y, half.y * half.y)
        - vec3<f32>(mean.x * mean.x, mean.x * mean.y, mean.y * mean.y);
    q.second = q.flux * (own + vec3<f32>(at.x * at.x, at.x * at.y, at.y * at.y));
    let t = (at + 1.0) * 0.5 * f32(SHAPE_SIDE);
    let i = vec2<i32>(clamp(floor(t), vec2<f32>(0.0), vec2<f32>(f32(SHAPE_SIDE - 1u))));
    let d = clamp(t - vec2<f32>(i) - 0.5, vec2<f32>(-0.5), vec2<f32>(0.5));
    let lo = 0.5 * (0.5 - d) * (0.5 - d);
    let on = 0.75 - d * d;
    let hi = 0.5 * (0.5 + d) * (0.5 + d);
    for (var y = -1; y <= 1; y = y + 1) {
        let wy = select(select(hi.y, on.y, y == 0), lo.y, y < 0);
        for (var x = -1; x <= 1; x = x + 1) {
            let wx = select(select(hi.x, on.x, x == 0), lo.x, x < 0);
            let c = vec2<u32>(clamp(i + vec2<i32>(x, y), vec2<i32>(0), vec2<i32>(i32(SHAPE_SIDE) - 1)));
            add_cell(k * SHAPE_CELLS + c.y * SHAPE_ROW + c.x, q, wx * wy);
        }
    }
}

@compute @workgroup_size(8, 8)
fn detect_gather(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let t = wg.y * dp.tiles_x + wg.x;
    if (!lit(t)) {
        return;
    }
    let root = tiles[t].parent;
    let patch_of = tiles[root];
    if (patch_of.slot == 0u) {
        return;
    }
    let k = patch_of.slot - 1u;
    let lo = vec2<f32>(patch_of.lo_x, patch_of.lo_y);
    let hi = vec2<f32>(patch_of.hi_x, patch_of.hi_y);
    let mid = 0.5 * (lo + hi);
    let half = SHAPE_SPARE * max(0.5 * (hi - lo), vec2<f32>(0.5));
    let whole = vec4<f32>(patch_of.all_r, patch_of.all_g, patch_of.all_b, patch_of.cen_w);
    let cell = 2.0 * min(half.x, half.y) / f32(SHAPE_SIDE);
    let tile_px = wg.xy * DETECT_TILE;
    if (cell >= f32(DETECT_TILE)) {
        if (li != 0u) {
            return;
        }
        let own = tiles[t];
        var p: Part;
        p.rgb = vec3<f32>(own.csum_r, own.csum_g, own.csum_b);
        p.flux = own.fsum;
        p.first = vec2<f32>(own.fx, own.fy) - vec2<f32>(tile_px) * own.fsum;
        p.second = vec3<f32>(own.fxx, own.fxy, own.fyy);
        give(k, mid, half, vec2<f32>(tile_px), p, whole);
        return;
    }
    var block = 1u;
    if (cell >= 8.0) {
        block = 8u;
    } else if (cell >= 4.0) {
        block = 4u;
    } else if (cell >= 2.0) {
        block = 2u;
    }
    let across = DETECT_TILE / block;
    for (var n = li; n < across * across; n = n + 64u) {
        let corner = tile_px + vec2<u32>(n % across, n / across) * block;
        var p = Part();
        for (var m = 0u; m < block * block; m = m + 1u) {
            let o = vec2<u32>(m % block, m / block);
            let at = corner + o;
            if (at.x >= dp.w || at.y >= dp.h) {
                continue;
            }
            let c = matte_rgb(vec2<i32>(at));
            let luma = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
            let g = gate(luma);
            if (g > 0.0) {
                let f = luma * g;
                let q = vec2<f32>(o);
                p.rgb = p.rgb + max(c, vec3<f32>(0.0)) * g;
                p.flux = p.flux + f;
                p.first = p.first + q * f;
                p.second = p.second + vec3<f32>(q.x * q.x, q.x * q.y, q.y * q.y) * f;
            }
        }
        give(k, mid, half, vec2<f32>(corner), p, whole);
    }
}

fn sum_at(at: u32) -> f32 {
    return bitcast<f32>(atomicLoad(&sums[at]));
}

fn halve(line: u32, step: u32, n: u32, k: u32) {
    let fine = line + (2u * SHAPE_SIDE - 4u * n) * step;
    let to = (line + (2u * SHAPE_SIDE - 2u * n + k) * step) * SUMS;
    let a = (fine + (max(2u * k, 1u) - 1u) * step) * SUMS;
    let b = (fine + 2u * k * step) * SUMS;
    let c = b + step * SUMS;
    let d = (fine + min(2u * k + 2u, 2u * n - 1u) * step) * SUMS;
    for (var s = 0u; s < SUMS; s = s + 1u) {
        let v = 0.25 * (sum_at(a + s) + sum_at(d + s)) + 0.75 * (sum_at(b + s) + sum_at(c + s));
        atomicStore(&sums[to + s], bitcast<i32>(v));
    }
}

fn spread_of(xx_in: f32, xy_in: f32, yy_in: f32) -> vec3<f32> {
    let xx = max(xx_in, 0.0);
    let yy = max(yy_in, 0.0);
    let most = sqrt(xx * yy);
    let xy = clamp(xy_in, -most, most);
    let s = sqrt(max(xx * yy - xy * xy, 0.0));
    let t = sqrt(xx + yy + 2.0 * s);
    if (t < 1e-9) {
        return vec3<f32>(0.0);
    }
    return vec3<f32>(xx + s, xy, yy + s) / t;
}

@compute @workgroup_size(64)
fn detect_shape(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let map = wg.x * SHAPE_CELLS;
    for (var i = li; i < SHAPE_SIDE * SHAPE_SIDE; i = i + 64u) {
        let at = (map + (i / SHAPE_SIDE) * SHAPE_ROW + i % SHAPE_SIDE) * SUMS;
        for (var s = 0u; s < SUMS; s = s + 1u) {
            let v = f32(atomicLoad(&sums[at + s])) / SUM_SCALE;
            atomicStore(&sums[at + s], bitcast<i32>(v));
        }
    }
    storageBarrier();
    for (var n = SHAPE_SIDE / 2u; n > 0u; n = n / 2u) {
        for (var i = li; i < SHAPE_SIDE * n; i = i + 64u) {
            halve(map + (i / n) * SHAPE_ROW, 1u, n, i % n);
        }
        storageBarrier();
    }
    for (var n = SHAPE_SIDE / 2u; n > 0u; n = n / 2u) {
        for (var i = li; i < SHAPE_ROW * n; i = i + 64u) {
            halve(map + i / n, SHAPE_ROW, n, i % n);
        }
        storageBarrier();
    }
    let all = (map + SHAPE_CELLS - 1u) * SUMS;
    let flux = sum_at(all + 3u);
    let light = wg.x;
    if (!(flux > 0.0)) {
        return;
    }
    let whole = vec3<f32>(sum_at(all), sum_at(all + 1u), sum_at(all + 2u));
    for (var i = li; i < SHAPE_CELLS; i = i + 64u) {
        let at = (map + i) * SUMS;
        let f = sum_at(at + 3u);
        var out = Light();
        if (f > 0.0) {
            let share = f / flux;
            let own = vec3<f32>(sum_at(at), sum_at(at + 1u), sum_at(at + 2u));
            let rgb = select(vec3<f32>(share), own / max(whole, vec3<f32>(1e-30)), whole > vec3<f32>(0.0));
            var mean = vec2<f32>(sum_at(at + 4u), sum_at(at + 5u)) / f;
            let around = vec3<f32>(
                sum_at(at + 6u) / f - mean.x * mean.x,
                sum_at(at + 7u) / f - mean.x * mean.y,
                sum_at(at + 8u) / f - mean.y * mean.y,
            );
            var blur = spread_of(around.x, around.y, around.z);
            let spot = vec2<u32>(i % SHAPE_ROW, i / SHAPE_ROW);
            let finest = spot < vec2<u32>(SHAPE_SIDE);
            if (any(finest)) {
                let width = vec2<f32>(1.0 / f32(SHAPE_SIDE));
                mean = select(mean, (2.0 * vec2<f32>(spot) + 1.0) * width - 1.0, finest);
                let across = select(sqrt(max(around.xz, vec2<f32>(0.0))), width, finest);
                blur = vec3<f32>(across.x, 0.0, across.y);
            }
            out.pos_x = rgb.x;
            out.pos_y = rgb.y;
            out.r = rgb.z;
            out.g = mean.x;
            out.b = mean.y;
            out.ext_x = blur.x;
            out.ext_y = blur.y;
            out.fade = blur.z;
        }
        lights[map_start(light) + i] = out;
        if (i == SHAPE_CELLS - 1u) {
            lights[MAX_SOURCES + light].ext_x = f32(out.ext_x > 0.0 || out.fade > 0.0);
        }
    }
}
