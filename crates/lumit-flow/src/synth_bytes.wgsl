@group(0) @binding(1) var<storage, read> frame_a: array<u32>;
@group(0) @binding(2) var<storage, read> frame_b: array<u32>;
@group(0) @binding(7) var<storage, read_write> out_px: array<u32>;

const WHITE: f32 = 255.0;

fn unpack(p: u32) -> vec4f {
    return vec4f(
        f32(p & 0xffu),
        f32((p >> 8u) & 0xffu),
        f32((p >> 16u) & 0xffu),
        f32((p >> 24u) & 0xffu),
    );
}

fn pack(c: vec4f) -> u32 {
    let q = vec4u(round(clamp(c, vec4f(0.0), vec4f(255.0))));
    return q.x | (q.y << 8u) | (q.z << 16u) | (q.w << 24u);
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
