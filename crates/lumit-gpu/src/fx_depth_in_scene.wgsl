struct View {
    frame: vec4<f32>,
    comp: vec4<f32>,
    range: vec4<f32>,
    kind: vec4<u32>,
};

@group(0) @binding(0) var<uniform> v: View;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn ds_vs(@builtin(vertex_index) i: u32) -> VsOut {
    let c = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

struct Out {
    @location(0) colour: vec4<f32>,
    @location(1) inv_w: vec4<f32>,
};

const FAR: f32 = 1e9;

fn texel(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(t));
    let xy = clamp(vec2<i32>(floor(uv * size)), vec2<i32>(0), vec2<i32>(size) - 1);
    return textureLoad(t, xy, 0);
}

fn channel_of(c: vec4<f32>) -> f32 {
    switch (v.kind.y) {
        case 1u: { return c.a; }
        case 2u: { return c.r; }
        case 3u: { return c.g; }
        case 4u: { return c.b; }
        default: { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b; }
    }
}

fn metres(c: vec4<f32>) -> f32 {
    let near = v.range.x;
    let far = v.range.y;
    let span = far - near;
    var m = 0.0;
    switch (v.kind.x) {
        case 1u: { m = abs(c.r); }
        case 2u: { m = select(near + channel_of(c) * span, FAR, channel_of(c) <= 0.0); }
        case 3u: { m = max(far - channel_of(c) * span, 1e-6); }
        case 4u: {
            let g = channel_of(c);
            m = select(1.0 / abs(g), FAR, abs(g) < 1e-18);
        }
        default: {
            var g = clamp(channel_of(c), 0.0, 1.0);
            if (v.kind.z == 1u) {
                g = 1.0 - g;
            }
            m = mix(near, far, g);
        }
    }
    if (!(m > 0.0) || m >= FAR) {
        return FAR;
    }
    return m;
}

@fragment
fn ds_fs(in: VsOut) -> Out {
    let uv = in.pos.xy / v.frame.xy;
    let colour = texel(src, uv);
    var m = metres(texel(depth, uv));
    if (m >= FAR && colour.a > 0.0 && colour.a < 1.0) {
        let step = 1.0 / vec2<f32>(textureDimensions(depth));
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                m = min(m, metres(texel(depth, uv + vec2<f32>(f32(x), f32(y)) * step)));
            }
        }
    }
    let zoom = v.comp.z;
    if (v.kind.w == 1u && m < FAR) {
        let o = in.pos.xy / v.frame.z - v.comp.xy * 0.5;
        m *= inverseSqrt(1.0 + dot(o, o) / (zoom * zoom));
    }
    let w = m * v.comp.w / zoom;
    var out: Out;
    out.colour = colour;
    out.inv_w = vec4<f32>(select(0.0, select(1.0 / w, 1e-12, m >= FAR), colour.a > 0.0), 0.0, 0.0, 0.0);
    return out;
}
