@group(0) @binding(1) var<storage, read> frame_a: array<vec2u>;
@group(0) @binding(2) var<storage, read> frame_b: array<vec2u>;
@group(0) @binding(7) var<storage, read_write> out_px: array<vec2u>;

const WHITE: f32 = 65535.0;

fn unpack(p: vec2u) -> vec4f {
    return vec4f(vec4u(p.x & 0xffffu, p.x >> 16u, p.y & 0xffffu, p.y >> 16u));
}

fn pack(c: vec4f) -> vec2u {
    let q = vec4u(round(clamp(c, vec4f(0.0), vec4f(65535.0))));
    return q.xz | (q.yw << vec2u(16u));
}

fn texel(which: u32, x: u32, y: u32) -> vec4f {
    let i = y * P.w + x;
    if (which == 0u) {
        return unpack(frame_a[i]);
    }
    return unpack(frame_b[i]);
}

fn put(x: u32, y: u32, c: vec4f) {
    out_px[y * P.w + x] = pack(c);
}
