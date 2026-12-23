@group(0) @binding(1) var<storage, read> frame_a: array<vec4f>;
@group(0) @binding(2) var<storage, read> frame_b: array<vec4f>;
@group(0) @binding(7) var<storage, read_write> out_px: array<vec4f>;

const WHITE: f32 = 1.0;

fn unpack(p: vec4f) -> vec4f {
    return p;
}

fn pack(c: vec4f) -> vec4f {
    return c;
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
