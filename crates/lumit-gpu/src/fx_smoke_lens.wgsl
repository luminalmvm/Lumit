struct Lens {
    seen: vec4<f32>,
    grid: vec4<f32>,
};

@group(0) @binding(0) var<uniform> l: Lens;
@group(0) @binding(1) var light: texture_2d<f32>;
@group(0) @binding(2) var middle: texture_2d<f32>;
@group(0) @binding(3) var depth: texture_2d<f32>;
@group(0) @binding(4) var soft_out: texture_storage_2d<rgba16float, write>;

const TAPS: i32 = 64;
const LOOKS: i32 = 16;
const TURN: f32 = 2.3999632;

fn wide(t: f32) -> f32 {
    if (t <= 0.0) {
        return 0.0;
    }
    return min(l.seen.x * abs(t - l.seen.y) / t, l.seen.z);
}

fn scene(at: vec2<i32>) -> f32 {
    let full = vec2<i32>(textureDimensions(depth));
    let q = min(at * i32(l.grid.x) + vec2<i32>(i32(l.grid.y)), full - vec2<i32>(1));
    let stops = textureLoad(depth, q, 0).rg;
    return select(max(stops.r, stops.g), stops.r, l.grid.z > 0.5) + l.seen.w;
}

fn spoke(k: i32, n: i32, turn: f32) -> vec2<f32> {
    let a = f32(k) * TURN + turn;
    return vec2<f32>(cos(a), sin(a)) * sqrt((f32(k) + 0.5) / f32(n));
}

@compute @workgroup_size(8, 8)
fn smoke_lens(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(soft_out));
    let at = vec2<i32>(gid.xy);
    if (any(at >= size)) {
        return;
    }
    let own = textureLoad(light, at, 0);
    let t = textureLoad(middle, at, 0).r;
    let mine = wide(t);
    let stop = scene(at);
    let turn = (f32((gid.x ^ gid.y) & 1u) * 2.0 + f32(gid.y & 1u)) * 0.6;
    var reach = mine;
    for (var k = 0; k < LOOKS; k = k + 1) {
        let by = spoke(k, LOOKS, turn) * l.seen.z;
        let there = textureLoad(middle, clamp(at + vec2<i32>(round(by)), vec2<i32>(0), size - vec2<i32>(1)), 0).r;
        if (there < stop) {
            reach = max(reach, min(wide(there), length(by) * 1.6));
        }
    }
    if (reach < 0.5) {
        textureStore(soft_out, at, own);
        return;
    }
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < TAPS; k = k + 1) {
        let by = spoke(k, TAPS, turn) * reach;
        let q = clamp(at + vec2<i32>(round(by)), vec2<i32>(0), size - vec2<i32>(1));
        let there = textureLoad(middle, q, 0).r;
        let far = length(by);
        let spread = select(wide(there), mine, there <= 0.0);
        let open = there < stop && (t <= 0.0 || scene(q) > t);
        let share = select(0.0, clamp(spread - far + 0.5, 0.0, 1.0), open);
        sum = sum + mix(own, textureLoad(light, q, 0), share);
    }
    textureStore(soft_out, at, sum / f32(TAPS));
}
