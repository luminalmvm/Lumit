@group(0) @binding(6) var out0: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var out1: texture_storage_2d<rgba16float, write>;
@group(0) @binding(9) var out2: texture_storage_2d<rgba16float, write>;

fn stored(squares: vec4<f32>) -> vec4<f32> {
    return min(squares * SQUARES_FIT_HALF_FLOAT, vec4<f32>(60000.0));
}

@compute @workgroup_size(8, 8)
fn squares_of_bands(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.dims.x || g.y >= p.dims.y) {
        return;
    }
    let q = vec2<i32>(g.xy);
    let a = textureLoad(in0, q, 0);
    let b = textureLoad(in1, q, 0);
    let c = textureLoad(in2, q, 0);
    let d = textureLoad(in3, q, 0);
    let e = textureLoad(in4, q, 0);
    let y = vec4<f32>(a.x, b.x, c.x, d.x) - vec4<f32>(b.x, c.x, d.x, e.x);
    let cb = vec4<f32>(a.y, b.y, c.y, d.y) - vec4<f32>(b.y, c.y, d.y, e.y);
    let cr = vec4<f32>(a.z, b.z, c.z, d.z) - vec4<f32>(b.z, c.z, d.z, e.z);
    textureStore(out0, q, stored(y * y));
    textureStore(out1, q, stored(cb * cb));
    textureStore(out2, q, stored(cr * cr));
}

@compute @workgroup_size(8, 8)
fn squares_of_neighbours(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.dims.x || g.y >= p.dims.y) {
        return;
    }
    let q = vec2<i32>(g.xy);
    let c = textureLoad(in0, q, 0);
    let one = c - textureLoad(in1, q, 0);
    let two = c - textureLoad(in2, q, 0);
    let three = c - textureLoad(in3, q, 0);
    let four = c - textureLoad(in4, q, 0);
    let y = vec4<f32>(one.x, two.x, three.x, four.x);
    let cb = vec4<f32>(one.y, two.y, three.y, four.y);
    let cr = vec4<f32>(one.z, two.z, three.z, four.z);
    textureStore(out0, q, stored(y * y));
    textureStore(out1, q, stored(cb * cb + cr * cr));
}
