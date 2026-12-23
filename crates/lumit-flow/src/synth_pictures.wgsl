@group(0) @binding(1) var frame_a: texture_2d<f32>;
@group(0) @binding(2) var frame_b: texture_2d<f32>;
@group(0) @binding(7) var out_px: texture_storage_2d<rgba16float, write>;

const WHITE: f32 = 1.0;

fn texel(which: u32, x: u32, y: u32) -> vec4f {
    if (which == 0u) {
        return textureLoad(frame_a, vec2u(x, y), 0);
    }
    return textureLoad(frame_b, vec2u(x, y), 0);
}

fn put(x: u32, y: u32, c: vec4f) {
    textureStore(out_px, vec2u(x, y), c);
}
