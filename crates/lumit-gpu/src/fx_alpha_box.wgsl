struct Params {
    stage: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

const NONE: i32 = 1000000;
const BLOCK: i32 = 16;

fn joined(t: vec4<f32>) -> vec2<i32> {
    let v = vec4<i32>(t);
    return vec2<i32>(v.x * 1024 + v.y, v.z * 1024 + v.w);
}

fn split(v: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(vec4<i32>(v.x / 1024, v.x % 1024, v.y / 1024, v.y % 1024));
}

@compute @workgroup_size(8, 8)
fn alpha_box(@builtin(global_invocation_id) gid: vec3<u32>) {
    let out = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= out.x || xy.y >= out.y) {
        return;
    }
    let size = vec2<i32>(textureDimensions(src));
    let first = p.stage == 0u;
    let cells = select(vec2<i32>(size.x / 2, size.y), size, first);
    let begin = vec2<i32>(xy.x / 2, xy.y) * BLOCK;
    let to = min(begin + vec2<i32>(BLOCK), cells);
    var lo = vec2<i32>(NONE);
    var hi = vec2<i32>(-1);
    for (var y = begin.y; y < to.y; y = y + 1) {
        for (var x = begin.x; x < to.x; x = x + 1) {
            if (first) {
                if (textureLoad(src, vec2<i32>(x, y), 0).a > 0.001953125) {
                    lo = min(lo, vec2<i32>(x, y));
                    hi = max(hi, vec2<i32>(x + 1, y + 1));
                }
            } else {
                let near = textureLoad(src, vec2<i32>(x * 2, y), 0);
                if (near.x >= 0.0) {
                    lo = min(lo, joined(near));
                    hi = max(hi, joined(textureLoad(src, vec2<i32>(x * 2 + 1, y), 0)));
                }
            }
        }
    }
    var kept = vec4<f32>(-1.0);
    if (hi.x >= 0) {
        kept = split(select(lo, hi, xy.x % 2 == 1));
    }
    textureStore(dst, xy, kept);
}
