struct Params {
    cut: f32,
    invert: u32,
    luminance: u32,
    vertical: u32,
    fit: u32,
    clip: u32,
    stride: u32,
    pad: u32,
}

@group(0) @binding(0) var region: texture_2d<f32>;
@group(0) @binding(1) var sheet: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn mask(at: vec2<i32>) -> f32 {
    let v = textureLoad(region, at, 0);
    let gray = 0.2126 * v.r + 0.7152 * v.g + 0.0722 * v.b;
    return clamp(select(v.a, gray, p.luminance != 0u), 0.0, 1.0);
}

fn coverage(v: f32) -> f32 {
    let c = clamp((v - p.cut) * 2.0 + 0.5, 0.0, 1.0);
    return select(c, 1.0 - c, p.invert != 0u);
}

fn cell(x: i32, y: i32) -> f32 {
    let pos = vec2<i32>(x, y);
    return mask(select(pos, pos.yx, p.vertical != 0u));
}

@compute @workgroup_size(8, 8)
fn spans(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid.xy >= textureDimensions(dst))) { return; }
    let at = vec2<i32>(gid.xy);
    let band = textureLoad(sheet, vec2<i32>(at.y, 0), 0);
    var top = 0;
    var bottom = 0;
    if (p.fit == 0u) {
        bottom = select(0, 1, cell(at.x, i32(band.z)) >= p.cut);
    } else {
        for (var y = i32(band.x); y < i32(band.y); y++) {
            if (coverage(cell(at.x, y)) >= 0.5) {
                top = y;
                bottom = y + 1;
                break;
            }
        }
        if (bottom != 0) {
            for (var y = i32(band.y) - 1; y > top; y--) {
                if (coverage(cell(at.x, y)) >= 0.5) {
                    bottom = y + 1;
                    break;
                }
            }
        }
    }
    textureStore(dst, at, vec4<f32>(vec4<i32>(top & 255, top >> 8u, bottom & 255, bottom >> 8u)));
}

fn data(i: u32) -> vec4<f32> {
    return textureLoad(sheet, vec2<i32>(i32(i % p.stride), i32(i / p.stride)), 0);
}

fn sample_word(at: vec2<i32>, dims: vec2<i32>, start: u32) -> vec4<f32> {
    if (any(at < vec2<i32>(0)) || any(at >= dims)) { return vec4<f32>(0.0); }
    return data(start + u32(at.y * dims.x + at.x));
}

fn label_uv(d: vec2<f32>, scale: vec2<f32>, basis: vec4<f32>) -> vec2<f32> {
    let x = vec2<f32>(abs(d.x));
    let y = vec2<f32>(abs(d.y));
    let local = clamp(d.x * vec2<f32>(basis.x, -basis.y), -x, x) + clamp(d.y * basis.yx, -y, y);
    let q = local / scale;
    let residual = fma(-q, scale, local);
    return (q + residual / scale) + basis.zw - vec2<f32>(0.5);
}

fn interpolate(a: vec4<f32>, b: vec4<f32>, t: f32) -> vec4<f32> {
    let delta = b - a;
    return a + clamp(delta * t, -abs(delta), abs(delta));
}

fn nearest_half(v: vec4<f32>) -> vec4<f32> {
    let bits = bitcast<vec4<u32>>(v);
    let odd = (bits >> vec4<u32>(13u)) & vec4<u32>(1u);
    let normal = (bits + vec4<u32>(0xfffu) + odd) & vec4<u32>(0xffffe000u);
    let small = round(v * 16777216.0) / 16777216.0;
    return select(small, bitcast<vec4<f32>>(normal), abs(v) >= vec4<f32>(0.00006103515625));
}

@compute @workgroup_size(8, 8)
fn draw_words(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid.xy >= textureDimensions(dst))) { return; }
    let origin = data(0u);
    let labels = origin.w != 0.0;
    let xy = vec2<f32>(gid.xy) + origin.xy;
    let tile = 1u + (gid.y / 16u) * u32(origin.z) + gid.x / 64u;
    let row = vec2<u32>(data(tile).xy);
    var out = vec4<f32>(0.0);
    for (var i = 0u; i < row.y; i++) {
        let rec = u32(data(row.x + i).x);
        let bounds = data(rec);
        if (any(xy < bounds.xy) || any(xy >= bounds.zw)) { continue; }
        let pos = data(rec + 1u);
        let info = data(rec + 2u);
        let d = xy + vec2<f32>(0.5) - pos.xy;
        var uv = d / pos.zw - vec2<f32>(0.5);
        if (labels) { uv = label_uv(d, pos.zw, data(rec + 3u)); }
        if (any(uv <= vec2<f32>(-1.0)) || any(uv >= info.xy)) { continue; }
        let dims = vec2<i32>(info.xy);
        let start = u32(info.z);
        let base = vec2<i32>(floor(uv));
        let f = uv - floor(uv);
        let a = sample_word(base, dims, start);
        let b = sample_word(base + vec2<i32>(1, 0), dims, start);
        let c = sample_word(base + vec2<i32>(0, 1), dims, start);
        let e = sample_word(base + vec2<i32>(1, 1), dims, start);
        if (labels) {
            let s = interpolate(interpolate(a, b, f.x), interpolate(c, e, f.x), f.y);
            if (s.a <= 0.0) { continue; }
            let tint = data(rec + 4u);
            var rgb = s.rgb;
            if (tint.w == 1.0) { rgb = tint.rgb * s.a; }
            if (tint.w == 2.0) { rgb *= tint.rgb; }
            out = vec4<f32>(rgb, s.a) + clamp(out * (1.0 - s.a), -abs(out), abs(out));
        } else {
            let upper = a + (b - a) * f.x;
            let lower = c + (e - c) * f.x;
            let s = upper + (lower - upper) * f.y;
            if (s.a > 0.0) { out = s + out * (1.0 - s.a); }
        }
    }
    if (labels) { out = nearest_half(out); }
    if (p.clip != 0u) { out *= coverage(mask(vec2<i32>(gid.xy))); }
    textureStore(dst, vec2<i32>(gid.xy), out);
}
