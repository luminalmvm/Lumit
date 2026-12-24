// Denoise's average (temporal::accumulate): the current frame (in0) and up to
// four neighbours lined up with it (in1 to in4), each by how well its 3x3 patch
// agrees. The common part is pasted ahead of this text. More neighbours take
// more passes, the average so far (in5) carried between them.

fn count() -> u32 { return p.pass_.x; }
fn going_on() -> bool { return (p.pass_.w & 8u) != 0u; }

@group(0) @binding(6) var out_mid: texture_storage_2d<rgba16float, write>;

fn sum_of_9_around(squares: texture_2d<f32>, q: vec2<i32>) -> vec4<f32> {
    let px = 1.0 / vec2<f32>(p.dims.xy);
    let at = (vec2<f32>(q) + 0.5) * px;
    let near = at - 0.5 * px;
    let far = at + px;
    let sum = textureSampleLevel(squares, between, near, 0.0) * 4.0
        + textureSampleLevel(squares, between, vec2<f32>(far.x, near.y), 0.0) * 2.0
        + textureSampleLevel(squares, between, vec2<f32>(near.x, far.y), 0.0) * 2.0
        + textureSampleLevel(squares, between, far, 0.0);
    return sum / SQUARES_FIT_HALF_FLOAT;
}

// Both sums are at most 32. Divided so, the bits never spell an infinity or a
// number too small to keep.
fn packed(sums: vec2<f32>) -> f32 {
    return bitcast<f32>(pack2x16unorm(sums / 32.0));
}

fn carried(v: f32) -> vec2<f32> {
    return unpack2x16unorm(bitcast<u32>(v)) * 32.0;
}

@compute @workgroup_size(8, 8)
fn average(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.dims.x || g.y >= p.dims.y) {
        return;
    }
    let q = vec2<i32>(g.xy);
    let cur = textureLoad(in0, q, 0);
    let sl = p.sig.x * tone_at(cur.x);
    let sc = p.sig.y;
    let per = 1.0 / (2.0 * max(vec2<f32>(sl * sl, sc * sc), vec2<f32>(1e-12)));
    var sum = cur.xyz;
    var sums = vec2<f32>(1.0);
    if (going_on()) {
        let so_far = textureLoad(in5, q, 0);
        sums = carried(so_far.w);
        sum = so_far.xyz * sums.x;
    }
    var agree = vec4<f32>(0.0);
    if (p.tone.w > 0.0 && p.sig.w > 0.0) {
        let d = sum_of_9_around(squares0, q) * per.x + sum_of_9_around(squares1, q) * per.y;
        agree = clamp(1.0 - (d / 27.0 - p.sig.z) / p.sig.w, vec4<f32>(0.0), vec4<f32>(1.0));
    }
    let one = textureLoad(in1, q, 0);
    let two = textureLoad(in2, q, 0);
    let three = textureLoad(in3, q, 0);
    let four = textureLoad(in4, q, 0);
    let bound = vec4<f32>(vec4<u32>(0u, 1u, 2u, 3u) < vec4<u32>(count()));
    let wgt = agree * agree * vec4<f32>(one.w, two.w, three.w, four.w) * bound;
    sum = sum + wgt.x * one.xyz + wgt.y * two.xyz + wgt.z * three.xyz + wgt.w * four.xyz;
    sums = sums + vec2<f32>(dot(wgt, vec4<f32>(1.0)), dot(wgt, wgt));
    var w = sums.x * sums.x / sums.y;
    if (p.pass_.y != 0u) {
        w = packed(sums);
    }
    textureStore(out_mid, q, vec4<f32>(sum / sums.x, w));
}
