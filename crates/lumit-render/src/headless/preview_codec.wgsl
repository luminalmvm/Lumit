struct Layout {
    width: u32,
    stride: u32,
    pixels: u32,
    blocks: u32,
}

@group(0) @binding(0) var<uniform> layout_info: Layout;
@group(0) @binding(1) var<storage, read_write> image: array<u32>;
@group(0) @binding(2) var<storage, read_write> stream: array<u32>;
@group(0) @binding(3) var<storage, read_write> cursor: atomic<u32>;

var<workgroup> bounds: array<vec4<u32>, 64>;
var<workgroup> words: array<atomic<u32>, 64>;
var<workgroup> block_start: u32;

fn index_of(pixel: u32) -> u32 {
    let row = pixel / layout_info.width;
    return pixel + row * (layout_info.stride - layout_info.width);
}

fn channels(v: u32) -> vec4<u32> {
    return (vec4(v) >> vec4(0u, 8u, 16u, 24u)) & vec4(255u);
}

fn combine(v: vec4<u32>) -> u32 {
    return v.x | (v.y << 8u) | (v.z << 16u) | (v.w << 24u);
}

fn shifts(bits: vec4<u32>) -> vec4<u32> {
    return vec4(0u, bits.x, bits.x + bits.y, bits.x + bits.y + bits.z);
}

@compute @workgroup_size(64)
fn compress(@builtin(workgroup_id) grid: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let block = grid.x + grid.y * 32768u;
    if block >= layout_info.blocks { return; }
    let pixel = min(block * 64u + lane, layout_info.pixels - 1u);
    let rgb = channels(image[index_of(pixel)]);
    let value = (rgb + vec4(128u - rgb.y, 0u, 128u - rgb.y, 0u)) & vec4(255u);
    bounds[lane] = value | ((255u - value) << vec4(16u));
    workgroupBarrier();
    for(var step = 32u; step != 0u; step >>= 1u) {
        if lane < step {
            let a = bounds[lane];
            let b = bounds[lane + step];
            bounds[lane] = (min(a, b) & vec4(0xffff0000u)) | min(a & vec4(255u), b & vec4(255u));
        }
        workgroupBarrier();
    }
    let base = bounds[0] & vec4(255u);
    let range = vec4(255u) - (bounds[0] >> vec4(16u)) - base;
    let bits = vec4(32u) - countLeadingZeros(range);
    let offsets = shifts(bits);
    let size = offsets.w + bits.w;
    if lane == 0u {
        let start = 1u + layout_info.blocks + atomicAdd(&cursor, 2u + size * 2u);
        block_start = start;
        stream[1u + block] = start;
        stream[start] = combine(base);
        stream[start + 1u] = combine(bits);
    }
    let parts = (value - base) << offsets;
    let code = parts.x | parts.y | parts.z | parts.w;
    let bit = lane * size;
    let word = bit >> 5u;
    let shift = bit & 31u;
    atomicOr(&words[word], code << shift);
    if shift + size > 32u {
        atomicOr(&words[word + 1u], code >> (32u - shift));
    }
    workgroupBarrier();
    if lane < size * 2u {
        stream[block_start + 2u + lane] = atomicLoad(&words[lane]);
    }
}

@compute @workgroup_size(64)
fn decompress(@builtin(workgroup_id) grid: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let block = grid.x + grid.y * 32768u;
    let pixel = block * 64u + lane;
    if pixel >= layout_info.pixels { return; }
    let start = stream[1u + block];
    let base = channels(stream[start]);
    let bits = channels(stream[start + 1u]);
    let offsets = shifts(bits);
    let size = offsets.w + bits.w;
    let bit = lane * size;
    let word = start + 2u + (bit >> 5u);
    let shift = bit & 31u;
    var code = 0u;
    if size > 0u {
        code = stream[word] >> shift;
        if shift + size > 32u {
            code |= stream[word + 1u] << (32u - shift);
        }
    }
    let value = base + ((vec4(code) >> offsets) & ((vec4(1u) << bits) - vec4(1u)));
    let rgb = value + vec4(value.y - 128u, 0u, value.y - 128u, 0u);
    image[index_of(pixel)] = combine(rgb & vec4(255u));
}

@compute @workgroup_size(256)
fn transfer(@builtin(workgroup_id) grid: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let index = (grid.x + grid.y * 32768u) * 256u + lane;
    if index < 1u + layout_info.blocks + stream[0] {
        image[index] = stream[index];
    }
}
