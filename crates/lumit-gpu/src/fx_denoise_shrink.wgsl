@group(0) @binding(6) var out_mid: texture_storage_2d<rgba16float, write>;

fn mean_of_24_around(squares: texture_2d<f32>, g: vec2<u32>) -> vec4<f32> {
    let px = 1.0 / vec2<f32>(p.dims.xy);
    let at = (vec2<f32>(g) + 0.5) * px;
    let x = vec2<f32>(1.5 * px.x, 0.0);
    let y = vec2<f32>(0.0, 1.5 * px.y);
    let corners = textureSampleLevel(squares, between, at - x - y, 0.0)
        + textureSampleLevel(squares, between, at + x - y, 0.0)
        + textureSampleLevel(squares, between, at - x + y, 0.0)
        + textureSampleLevel(squares, between, at + x + y, 0.0);
    let sides = textureSampleLevel(squares, between, at - x, 0.0)
        + textureSampleLevel(squares, between, at + x, 0.0)
        + textureSampleLevel(squares, between, at - y, 0.0)
        + textureSampleLevel(squares, between, at + y, 0.0);
    return (corners * 4.0 + sides * 2.0) / (24.0 * SQUARES_FIT_HALF_FLOAT);
}

fn kept(d: vec4<f32>, energy: vec4<f32>, noise: vec4<f32>, amount: vec4<f32>, lift: f32) -> f32 {
    let fine = vec4<f32>(1.0, 1.0, 0.0, 0.0);
    let plain = max(1.0 - noise / (energy + 1e-12), vec4<f32>(0.0));
    let over = clamp(energy / max(noise, vec4<f32>(1e-30)) - 1.0, vec4<f32>(0.0), vec4<f32>(1.0));
    let gain = plain + p.fin.z * fine * (1.0 - plain) * over;
    return dot(d * (1.0 - amount * (1.0 - gain)), 1.0 + lift * fine * gain);
}

@compute @workgroup_size(8, 8)
fn shrink(@builtin(global_invocation_id) g: vec3<u32>) {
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
    let blended = max(a.w, 1.0);
    let luma = p.sig.x * tone_at(textureLoad(in5, q, 0).x) * p.lband;
    let chroma = p.sig.y * p.cband;
    let quiet = chroma * chroma / blended;
    let amount = p.fin.y * p.bamt;
    textureStore(out_mid, q, vec4<f32>(
        kept(y, mean_of_24_around(squares0, g.xy), luma * luma / blended, p.fin.x * p.bamt, p.fin.w * 0.5),
        kept(cb, mean_of_24_around(squares1, g.xy), quiet, amount, 0.0),
        kept(cr, mean_of_24_around(squares2, g.xy), quiet, amount, 0.0),
        0.0,
    ));
}
