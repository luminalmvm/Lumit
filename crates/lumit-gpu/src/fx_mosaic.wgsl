// Mosaic (docs/08-EFFECTS.md §3.65): the frame in flat blocks. Mirrors
// lumit_core::fx::cpu::mosaic op-for-op (§1.6: the CPU is the oracle).
//
// EVERY BLOCK BOUNDARY IS AN INTEGER DIVISION, deliberately. A block edge
// decided by floor(x / block_width) in floating point puts a pixel in different
// blocks on the two paths wherever the division comes out exact — a general
// rule about thresholds arriving on coordinates — and integer division has no
// such tie.
//
// The averaged mode is a true mean, taken across and then down so each pixel
// of the frame is read once: mosaic_rows, mosaic_cells, then mosaic_lay.
//
// Premultiplied: averaging premultiplied colour is what compositing means, and
// the alpha is blocked with it. Mix 0 is the bit-exact identity.

struct Params {
    blocks_x: i32,
    blocks_y: i32,
    sharp: f32,      // 1 = the block's centre pixel, 0 = its mean
    mix_amt: f32,    // 0..1, blended against the unprocessed input
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn span_lo(x: i32, len: i32, blocks: i32) -> i32 {
    let i = (x * blocks) / len;
    return (i * len) / blocks;
}

fn span_hi(x: i32, len: i32, blocks: i32) -> i32 {
    let i = (x * blocks) / len;
    return ((i + 1) * len) / blocks;
}

fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let c = clamp(vec2<i32>(x, y), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return textureLoad(src, c, 0);
}

@compute @workgroup_size(8, 8)
fn mosaic(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let bx = clamp(p.blocks_x, 1, 2000);
    let by = clamp(p.blocks_y, 1, 2000);
    let x0 = span_lo(xy.x, size.x, bx);
    let x1 = span_hi(xy.x, size.x, bx);
    let y0 = span_lo(xy.y, size.y, by);
    let y1 = span_hi(xy.y, size.y, by);
    let v = tap(x0 + (x1 - x0) / 2, y0 + (y1 - y0) / 2, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

fn run_of(i: i32, len: i32, blocks: i32) -> vec2<i32> {
    let lo = (i * len) / blocks;
    return vec2<i32>(lo, max(((i + 1) * len) / blocks, lo + 1));
}

@compute @workgroup_size(8, 8)
fn mosaic_rows(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= p.blocks_x || xy.y >= size.y) {
        return;
    }
    let run = run_of(xy.x, size.x, p.blocks_x);
    var acc = vec4<f32>(0.0);
    for (var x = run.x; x < run.y; x = x + 1) {
        acc = acc + textureLoad(src, vec2<i32>(x, xy.y), 0);
    }
    textureStore(dst, xy, acc / f32(run.y - run.x));
}

@compute @workgroup_size(8, 8)
fn mosaic_cells(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= p.blocks_x || xy.y >= p.blocks_y) {
        return;
    }
    let run = run_of(xy.y, size.y, p.blocks_y);
    var acc = vec4<f32>(0.0);
    for (var y = run.x; y < run.y; y = y + 1) {
        acc = acc + textureLoad(src, vec2<i32>(xy.x, y), 0);
    }
    textureStore(dst, xy, acc / f32(run.y - run.x));
}

@compute @workgroup_size(8, 8)
fn mosaic_lay(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let v = textureLoad(orig, xy * vec2<i32>(p.blocks_x, p.blocks_y) / size, 0);
    textureStore(dst, xy, textureLoad(src, xy, 0) * (1.0 - p.mix_amt) + v * p.mix_amt);
}
