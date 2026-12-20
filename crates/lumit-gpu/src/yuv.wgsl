struct Yuv {
    grey: i32,
    ky: i32,
    oy: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
    across: u32,
    down: u32,
    last: u32,
    wide: u32,
    interleaved: u32,
};

@group(0) @binding(0) var luma: texture_2d<u32>;
@group(0) @binding(1) var cb: texture_2d<u32>;
@group(0) @binding(2) var cr: texture_2d<u32>;
@group(0) @binding(3) var<uniform> m: Yuv;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn sample(v: u32) -> i32 {
    if (m.wide == 0u) {
        return i32(v);
    }
    return i32(v >> 4u);
}

fn code(v: i32) -> f32 {
    return f32(clamp(v >> 16u, 0, 255)) / 255.0;
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<u32>(pos.xy);
    let at = vec2<u32>(min(p.x >> m.across, m.last), p.y >> m.down);
    let c = textureLoad(cb, at, 0);
    let u = sample(c.r) - m.grey;
    let v = sample(select(textureLoad(cr, at, 0).r, c.g, m.interleaved != 0u)) - m.grey;
    let l = sample(textureLoad(luma, p, 0).r) * m.ky + m.oy;
    return vec4<f32>(code(l + v * m.rv), code(l + u * m.gu + v * m.gv), code(l + u * m.bu), 1.0);
}
