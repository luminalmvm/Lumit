struct Params {
    alpha_on: f32,
    mix_amt: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn at(xy: vec2<i32>, last: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(src, clamp(xy, vec2<i32>(0), last), 0);
    return vec4<f32>(select(vec3<f32>(0.0), c.rgb / max(c.a, 1e-30), c.a > 0.0), c.a);
}

fn put(xy: vec2<i32>, last: vec2<i32>, med: vec4<f32>) {
    if (xy.x > last.x || xy.y > last.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let a = select(o.a, med.a, p.alpha_on > 0.5);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + vec4<f32>(med.rgb * a, a) * p.mix_amt);
}

@compute @workgroup_size(8, 8)
fn median_net(@builtin(global_invocation_id) gid: vec3<u32>) {
    let last = vec2<i32>(textureDimensions(src)) - 1;
}
