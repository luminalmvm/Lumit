struct LumaParams {
    w: u32,
    h: u32,
    sw: u32,
    sh: u32,
    d: u32,
    words: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(0) var<uniform> p: LumaParams;
@group(0) @binding(1) var<storage, read> frame: array<u32>;
@group(0) @binding(2) var<storage, read_write> out: array<f32>;

fn encoded(c: vec3f) -> vec3f {
    let v = clamp(c, vec3f(0.0), vec3f(65504.0));
    return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

fn colour(x: u32, y: u32) -> vec3f {
    let i = (y * p.sw + x) * p.words;
    if (p.words == 1u) {
        return unpack4x8unorm(frame[i]).xyz;
    }
    if (p.words == 2u) {
        return vec3f(unpack2x16unorm(frame[i]), unpack2x16unorm(frame[i + 1u]).x);
    }
    return encoded(bitcast<vec3f>(vec3u(frame[i], frame[i + 1u], frame[i + 2u])));
}

@compute @workgroup_size(8, 8)
fn frame_luma(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= p.w || gid.y >= p.h) {
        return;
    }
    var acc = 0.0;
    for (var j = 0u; j < p.d; j++) {
        for (var i = 0u; i < p.d; i++) {
            let x = min(gid.x * p.d + i, p.sw - 1u);
            let y = min(gid.y * p.d + j, p.sh - 1u);
            acc += dot(colour(x, y), vec3f(0.2126, 0.7152, 0.0722));
        }
    }
    out[gid.y * p.w + gid.x] = acc / f32(p.d * p.d);
}
