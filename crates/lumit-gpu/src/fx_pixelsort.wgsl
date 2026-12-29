// Pixel sort (docs/08-EFFECTS.md §3.99): runs of pixels picked out by a
// threshold, each one sorted along its own line. Mirrors
// lumit_core::fx::cpu::pixel_sort op-for-op (§1.6: the CPU is the oracle); the
// line offsets come from fx_noise_core.wgsl, which is prepended to this file at
// compile time and is the one WGSL twin of lumit_core::fx::maths::lattice_hash.
//
// **Three passes.** The first works out each pixel's sort key once and packs
// four neighbours along the line into one texel. The second takes the line 64
// keys at a time, finds the runs in each block, and puts every run in order.
// The third has one invocation a pixel, and it works out where its own pixel
// goes. Its place in its own block is already known. Where its run reaches the
// block's edge it counts how many of the next block's run belong in front of
// it, three reads a block, until the run ends. That count is its rank, its
// rank is its place in the span, and it writes itself there.
//
// The obvious kernel is the other way round: load the whole span into workgroup
// memory and run a sorting network over it. It is not what ships, because the
// arrays it needs are four bytes a slot and the HLSL compiler's time grows much
// faster than they do. Measured on a software rasteriser, which is what a
// machine with no graphics card falls back to: 2 kB of workgroup memory took
// 95 ms to compile, 6 kB took twelve seconds, and 12 kB - what a span of a
// thousand actually needs - never finished at all. A kernel that cannot be
// compiled without a graphics card is a kernel that cannot be tested. The
// blocks of 64 here take a little over two kilobytes.
//
// **The spans are kept apart by the walk, not by a sort key.** A pixel stops
// the moment it meets one outside the band, so it can never see past its own
// run, and a pixel that is in no run walks nowhere and cannot move at all. Ties
// fall back to the position, which makes the order total and its answer the
// same on both paths.
//
// Nothing here grades a colour. The whole texel travels, alpha with it, so
// Mix 0 is the bit-exact identity and Mix 100 is a rearrangement of pixels that
// were already in the frame.

struct Params {
    min_v: f32,                 // the bottom of the band that sorts, 0..1
    max_v: f32,                 // the top of it, 0..1
    mix_amt: f32,               // 0..1, blended against the unprocessed input
    matte_on: f32,              // 1 = the matte says where the spans may form
    sort_by: u32,               // 0 R, 1 G, 2 B, 3 Luminance, 4 Hue, 5 Saturation
    span_mode: u32,             // 0 Sort, 1 Stretch, 2 Mirror
    stride: u32,                // the piece of line no span may cross, pixels
    offset_scale: f32,
    seed: u32,                  // which offsets the pieces take on each line
    vertical: u32,              // 1 = spans run down columns
    reverse: u32,               // 1 = every span ordered the other way round
    phase: u32,
    first_line: i32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var keys: texture_2d<u32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

// The Matte (docs/08 §2.6), read only under `matte_on` - bound to `src` when
// there is none, since a texture binding cannot be left empty.
@group(0) @binding(4) var matte: texture_2d<f32>;
@group(0) @binding(5) var keys_out: texture_storage_2d<rgba32uint, write>;
@group(0) @binding(6) var blocks: texture_2d<u32>;

// The value's share of a sort key == cpu::PIXEL_SORT_LEVELS.
const PS_LEVELS: u32 = 0x003fffffu;
const PS_IN: u32 = 0x80000000u;

const PS_BLOCK: i32 = 64;
const PS_BLOCK_TEXELS: i32 = 21;

fn top_bit(bits: u32) -> u32 {
    return 31u - countLeadingZeros(bits);
}

fn ps_unpremult(c: vec4<f32>) -> vec3<f32> {
    if (c.a > 0.0) {
        return c.rgb / c.a;
    }
    return vec3<f32>(0.0);
}

// The HSV hue in degrees 0..360 (== cpu::hsv_hue), spelled as §3.33's kernel
// spells it.
fn ps_hue(u: vec3<f32>, v: f32, c: f32) -> f32 {
    if (c <= 0.0) {
        return 0.0;
    }
    var sixth: f32;
    if (v == u.r) {
        sixth = (u.g - u.b) / c;
    } else if (v == u.g) {
        sixth = (u.b - u.r) / c + 2.0;
    } else {
        sixth = (u.r - u.g) / c + 4.0;
    }
    let h = sixth * 60.0;
    if (h < 0.0) {
        return h + 360.0;
    }
    return h;
}

// The 0..1 value one pixel sorts by (== cpu::pixel_sort_value). `u` is straight
// colour, and a value above 1 reads as 1 so an HDR highlight sits at the top of
// the band rather than outside every band.
fn ps_value(u: vec3<f32>) -> f32 {
    var v: f32;
    if (p.sort_by == 0u) {
        v = u.r;
    } else if (p.sort_by == 1u) {
        v = u.g;
    } else if (p.sort_by == 2u) {
        v = u.b;
    } else if (p.sort_by == 3u) {
        v = u.r * 0.2126 + u.g * 0.7152 + u.b * 0.0722;
    } else if (p.sort_by == 4u) {
        let hi = max(u.r, max(u.g, u.b));
        let lo = min(u.r, min(u.g, u.b));
        v = ps_hue(u, hi, hi - lo) / 360.0;
    } else {
        let hi = max(u.r, max(u.g, u.b));
        let lo = min(u.r, min(u.g, u.b));
        v = 0.0;
        if (hi > 0.0) {
            v = (hi - lo) / hi;
        }
    }
    return clamp(v, 0.0, 1.0);
}

// Truncated, never rounded: WGSL rounds a half to even and Rust rounds it away
// from zero, and one bucket of disagreement is a swapped pixel rather than a
// last-bit difference.
fn ps_quant(v: f32) -> u32 {
    return u32(v * f32(PS_LEVELS));
}

// This pixel's matte answer: a hard half, because a span is a yes or a no and
// there is no half a pixel to give a grey matte. The Channel pick and Invert
// already happened, once, at the seam (fx_matte_prepare.wgsl).
fn ps_matte_ok(xy: vec2<i32>) -> bool {
    if (p.matte_on == 0.0) {
        return true;
    }
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0) >= 0.5;
}

// Where a pixel of this line is. The whole of what Direction changes is this
// one swap.
fn ps_xy(line: i32, pos: i32) -> vec2<i32> {
    if (p.vertical != 0u) {
        return vec2<i32>(line, pos);
    }
    return vec2<i32>(pos, line);
}

fn ps_key(xy: vec2<i32>) -> u32 {
    let v = ps_value(ps_unpremult(textureLoad(src, xy, 0)));
    var q = ps_quant(v);
    if (p.reverse != 0u) {
        // Reverse flips the value and nothing else, so a span turns round
        // without the comparison below knowing anything about it.
        q = PS_LEVELS - q;
    }
    if (v >= p.min_v && v <= p.max_v && ps_matte_ok(xy)) {
        q |= PS_IN;
    }
    return q;
}

@compute @workgroup_size(8, 8)
fn pixel_sort_keys(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (any(xy >= vec2<i32>(textureDimensions(keys_out)))) {
        return;
    }
    let along = ps_xy(0, 1);
    var four = vec4<u32>(0u);
    for (var i = 0; i < 4; i++) {
        let at = xy + along * (3 * xy + i);
        if (all(at < size)) {
            four[i] = ps_key(at);
        }
    }
    textureStore(keys_out, xy, four);
}

// A block's 64 keys, run by run. The low 24 bits are the value under which run
// it is: the one at the block's near end, one inside, or the one at its far end.
const PS_FAR: u32 = 0x00800000u;
const PS_INNER: u32 = 0x00400000u;
const PS_ORDER: u32 = 0x00ffffffu;

var<workgroup> ps_loose: array<vec4<u32>, 64>;
var<workgroup> ps_flags: array<u32, 64>;
var<workgroup> ps_ranked: array<u32, 256>;
var<workgroup> ps_starts: array<vec4<u32>, 4>;

fn ps_offset(line: i32) -> i32 {
    let own = nc_lattice_hash(p.seed, 0u, line - p.first_line, 0, 0) % p.stride;
    return i32((u32(f32(own) * clamp(p.offset_scale, 0.0, 1.0)) + p.phase) % p.stride);
}

// The last run to start at or before `at`, and the last pixel before the next one.
fn ps_run_start(starts: vec2<u32>, at: u32) -> u32 {
    if (at < 32u) {
        return top_bit(starts.x & ((2u << at) - 1u));
    }
    let high = starts.y & ((2u << (at - 32u)) - 1u);
    return select(top_bit(starts.x), 32u + top_bit(high), high != 0u);
}

fn ps_run_end(starts: vec2<u32>, at: u32) -> u32 {
    if (at < 32u) {
        let low = starts.x & ~((2u << at) - 1u);
        if (low != 0u) {
            return firstTrailingBit(low) - 1u;
        }
        return select(63u, 31u + firstTrailingBit(starts.y), starts.y != 0u);
    }
    let high = starts.y & ~((2u << (at - 32u)) - 1u);
    return select(63u, 31u + firstTrailingBit(high), high != 0u);
}

@compute @workgroup_size(64)
fn pixel_sort_blocks(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) n: u32) {
    let line = i32(group.y);
    let at = ps_xy(line, i32(group.x) * PS_BLOCK + i32(n));
    var mine = vec4<u32>(0u);
    if (all(at < vec2<i32>(textureDimensions(keys)))) {
        mine = textureLoad(keys, at, 0);
    }
    let first_pos = 4u * (group.x * u32(PS_BLOCK) + n) + u32(ps_offset(line));
    let cuts = (vec4<u32>(first_pos) + vec4<u32>(0u, 1u, 2u, 3u)) % p.stride == vec4<u32>(0u);
    ps_flags[n] = ps_bits(mine >= vec4<u32>(PS_IN)) | (ps_bits(cuts) << 4u);
    workgroupBarrier();
    let block = n & ~15u;
    var on = vec2<u32>(0u);
    var cut = vec2<u32>(1u, 0u);
    for (var i = 0u; i < 8u; i++) {
        let low = ps_flags[block + i];
        let high = ps_flags[block + 8u + i];
        on |= vec2<u32>(low & 15u, high & 15u) << vec2<u32>(4u * i);
        cut |= vec2<u32>(low >> 4u, high >> 4u) << vec2<u32>(4u * i);
    }
    let starts = cut | ~on | ~vec2<u32>(on.x << 1u, (on.y << 1u) | (on.x >> 31u));
    if (n == block) {
        let near = select(0u, ps_run_end(starts, 0u) + 1u, (on.x & 1u) != 0u);
        let far = select(0u, 64u - ps_run_start(starts, 63u), (on.y >> 31u) != 0u);
        ps_starts[block / 16u] = vec4<u32>(starts, near, far);
    }
    let level = mine & vec4<u32>(PS_LEVELS);
    var run: vec4<u32>;
    for (var k = 0u; k < 4u; k++) {
        run[k] = ps_run_start(starts, 4u * (n - block) + k);
    }
    let whole = (run << vec4<u32>(22u)) | level;
    ps_loose[n] = whole;
    workgroupBarrier();
    var rank = vec4<u32>(0u);
    for (var i = block; i < block + 16u; i++) {
        let four = ps_loose[i];
        let under = whole + u32(i < n);
        rank += vec4<u32>(vec4<u32>(four.x) < under) + vec4<u32>(vec4<u32>(four.y) < under)
            + vec4<u32>(vec4<u32>(four.z) < under) + vec4<u32>(vec4<u32>(four.w) < under);
    }
    rank.y += u32(whole.x == whole.y);
    rank.z += u32(whole.x == whole.z) + u32(whole.y == whole.z);
    rank.w += u32(whole.x == whole.w) + u32(whole.y == whole.w) + u32(whole.z == whole.w);
    let own = (rank - run) << vec4<u32>(0u, 8u, 16u, 24u);
    ps_flags[n] = own.x | own.y | own.z | own.w;
    let about = ps_about(starts, on);
    for (var k = 0u; k < 4u; k++) {
        let place = 4u * (n - block) + k;
        let inner = select(PS_INNER, PS_FAR, place >= about.y);
        ps_ranked[4u * block + rank[k]] = level[k] | select(inner, 0u, place < about.x);
    }
    workgroupBarrier();
    for (var i = n; i < 4u * u32(PS_BLOCK_TEXELS); i += 64u) {
        let texel = i % u32(PS_BLOCK_TEXELS);
        let which = i / u32(PS_BLOCK_TEXELS);
        let runs = ps_starts[which];
        var step = 1u;
        var first = (texel - 5u) * 4u;
        var spare: vec4<u32>;
        if (texel == 0u) {
            step = 16u;
            first = 0u;
            spare = vec4<u32>(runs.z, runs.w, 0u, 0u);
        } else if (texel < 5u) {
            step = 4u;
            first = (texel - 1u) * 16u;
            let half = select(runs.x, runs.y, texel > 2u) >> (((texel - 1u) & 1u) * 16u);
            spare = vec4<u32>(half & 255u, (half >> 8u) & 255u, ps_run_start(runs.xy, first), ps_run_end(runs.xy, first + 15u));
        } else {
            spare = (vec4<u32>(ps_flags[16u * which + texel - 5u]) >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u);
        }
        first += 64u * which;
        let out = vec4<u32>(ps_ranked[first], ps_ranked[first + step], ps_ranked[first + 2u * step], ps_ranked[first + 3u * step]);
        textureStore(keys_out, ps_xy(line, i32(4u * group.x) * PS_BLOCK_TEXELS + i32(i)), out | (spare << vec4<u32>(24u)));
    }
}

// Where the block's near run stops and where its far run begins.
fn ps_about(starts: vec2<u32>, on: vec2<u32>) -> vec2<u32> {
    return vec2<u32>(select(0u, ps_run_end(starts, 0u) + 1u, (on.x & 1u) != 0u),
                     select(64u, ps_run_start(starts, 63u), (on.y >> 31u) != 0u));
}

fn ps_block(line: i32, texel: i32) -> vec4<u32> {
    return textureLoad(blocks, ps_xy(line, texel), 0);
}

fn ps_under(four: vec4<u32>, me: u32) -> i32 {
    return dot(vec4<i32>((four & vec4<u32>(PS_ORDER)) < vec4<u32>(me)), vec4<i32>(1));
}

fn ps_below(line: i32, block: i32, firsts: vec4<u32>, me: u32) -> i32 {
    let a = ps_under(firsts, me) - 1;
    if (a < 0) {
        return 0;
    }
    let base = block * PS_BLOCK_TEXELS;
    let b = ps_under(ps_block(line, base + 1 + a), me) - 1;
    let c = ps_under(ps_block(line, base + 5 + 4 * a + b), me);
    return 16 * a + 4 * b + c;
}

fn ps_bits(yes: vec4<bool>) -> u32 {
    return dot(vec4<u32>(yes), vec4<u32>(1u, 2u, 4u, 8u));
}

// Lay one pixel down, blended against whatever was already in that place by the
// host-uniform Mix (docs/08 §1.5).
fn ps_put(line: i32, pos: i32, taken: vec4<f32>) {
    let d = ps_xy(line, pos);
    if (p.mix_amt == 1.0) {
        textureStore(dst, d, taken);
        return;
    }
    let was = textureLoad(src, d, 0);
    textureStore(dst, d, taken * p.mix_amt + was * (1.0 - p.mix_amt));
}

@compute @workgroup_size(8, 8)
fn pixel_sort(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var len = size.x;
    var line = xy.y;
    var pos = xy.x;
    if (p.vertical != 0u) {
        len = size.y;
        line = xy.x;
        pos = xy.y;
    }

    // The piece of line this pixel belongs to. The line's own offset is what
    // keeps every line from breaking its spans in the same places and drawing
    // the cap as a column down the frame.
    let stride = i32(p.stride);
    let offset = ps_offset(line);
    let piece = (pos + offset) / stride;
    let lo = max(piece * stride - offset, 0);
    let hi = min(piece * stride - offset + stride - 1, len - 1);

    let here = textureLoad(src, xy, 0);
    let key = textureLoad(keys, ps_xy(line, pos >> 2u), 0)[pos & 3];
    let me = key & PS_LEVELS;
    let on = key >= PS_IN;

    let block = pos / PS_BLOCK;
    let place = pos % PS_BLOCK;
    let base = block * PS_BLOCK_TEXELS;
    var rank = i32(ps_block(line, base + 5 + place / 4)[place & 3] >> 24u);
    let about = ps_block(line, base + 1 + place / 16) >> vec4<u32>(24u);
    let starts = about.x | (about.y << 8u);
    let slot = u32(place & 15);
    let before = starts & ((2u << slot) - 1u);
    let after = starts >> (slot + 1u);
    var s = pos - place + select(i32(about.z), (place & ~15) + i32(top_bit(before)), before != 0u);
    var e = select(pos - place + i32(about.w), pos + i32(firstTrailingBit(after)), after != 0u);

    // Equal values fall back to the position, which is what keeps equal pixels
    // in the order they arrived in, on both paths: one behind counts at `<=`
    // and one ahead at `<`.
    var b = block;
    while (on && s == b * PS_BLOCK && s > lo) {
        b -= 1;
        let firsts = ps_block(line, b * PS_BLOCK_TEXELS);
        let held = i32(firsts.y >> 24u);
        if (held == 0) { break; }
        let kind = select(PS_FAR, 0u, held == PS_BLOCK);
        rank += ps_below(line, b, firsts, (me | kind) + 1u) - PS_BLOCK + held;
        s = (b + 1) * PS_BLOCK - held;
    }
    b = block;
    while (on && e == b * PS_BLOCK + PS_BLOCK - 1 && e < hi) {
        b += 1;
        let firsts = ps_block(line, b * PS_BLOCK_TEXELS);
        let held = i32(firsts.x >> 24u);
        if (held == 0) { break; }
        rank += ps_below(line, b, firsts, me);
        e = b * PS_BLOCK + held - 1;
    }
    let span = e - s + 1;

    // Stretch: the whole span takes the pixel the sort put at its far end, so
    // that one pixel writes and the rest write nothing.
    if (p.span_mode == 1u) {
        if (rank != span - 1) {
            return;
        }
        for (var q = s; q <= e; q = q + 1) {
            ps_put(line, q, here);
        }
        return;
    }

    // Mirror: the sorted run laid out from both ends inward, so the span climbs
    // to its middle and falls back. Every pixel is still used exactly once.
    var dest = s + rank;
    if (p.span_mode == 2u) {
        if ((rank & 1) == 0) {
            dest = s + rank / 2;
        } else {
            dest = s + span - 1 - (rank - 1) / 2;
        }
    }
    ps_put(line, dest, here);
}
