@group(0) @binding(1) var<storage, read> frame_a: array<u32>;
@group(0) @binding(2) var<storage, read> frame_b: array<u32>;
@group(0) @binding(6) var<storage, read_write> out_px: array<u32>;

const WHOLE: f32 = 0.999999;

fn word(which: u32, i: u32) -> u32 {
    if (which == 0u) {
        return frame_a[i];
    }
    return frame_b[i];
}

fn stored(which: u32, x: u32, y: u32) -> vec4f {
    let i = (y * P.w + x) * P.words;
    if (P.words == 1u) {
        return unpack4x8unorm(word(which, i));
    }
    if (P.words == 2u) {
        return vec4f(unpack2x16unorm(word(which, i)), unpack2x16unorm(word(which, i + 1u)));
    }
    return bitcast<vec4f>(vec4u(
        word(which, i),
        word(which, i + 1u),
        word(which, i + 2u),
        word(which, i + 3u),
    ));
}

fn texel(which: u32, x: u32, y: u32) -> vec4f {
    let c = stored(which, x, y);
    return vec4f(c.rgb * c.a, c.a);
}

fn put(x: u32, y: u32, weighed: vec4f) {
    var c = weighed;
    if (c.a < WHOLE) {
        c = vec4f(c.rgb / max(c.a, 1e-6), c.a);
    }
    let i = (y * P.w + x) * P.words;
    if (P.words == 1u) {
        out_px[i] = pack4x8unorm(c);
        return;
    }
    if (P.words == 2u) {
        out_px[i] = pack2x16unorm(c.xy);
        out_px[i + 1u] = pack2x16unorm(c.zw);
        return;
    }
    let bits = bitcast<vec4u>(c);
    out_px[i] = bits.x;
    out_px[i + 1u] = bits.y;
    out_px[i + 2u] = bits.z;
    out_px[i + 3u] = bits.w;
}
