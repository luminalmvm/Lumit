@group(0) @binding(1) var picture_a: texture_2d<f32>;
@group(0) @binding(2) var picture_b: texture_2d<f32>;
@group(0) @binding(6) var out_picture: texture_storage_2d<rgba16float, write>;

fn texel(which: u32, x: u32, y: u32) -> vec4f {
    if (which == 0u) {
        return textureLoad(picture_a, vec2u(x, y), 0);
    }
    return textureLoad(picture_b, vec2u(x, y), 0);
}

fn put(x: u32, y: u32, c: vec4f) {
    textureStore(out_picture, vec2u(x, y), c);
}
