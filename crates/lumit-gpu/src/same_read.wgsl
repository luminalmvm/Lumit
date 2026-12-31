struct Spot {
    corner: vec2<i32>,
    share: vec4<f32>,
    between: bool,
};

fn spot_as_nvidia(uv: vec2<f32>, size: vec2<i32>) -> Spot {
    let u = vec2<i32>(floor(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * 2097152.0));
    let high = (u >> vec2<u32>(10u)) * size;
    let low = (u & vec2<i32>(1023)) * size - 1044480;
    let steps = (high >> vec2<u32>(3u)) + (((high & vec2<i32>(7)) * 1024 + low) >> vec2<u32>(13u));
    let k = vec2<f32>(steps & vec2<i32>(255));
    let far = floor(k.x * k.y / 256.0 + 0.5);
    return Spot(
        steps >> vec2<u32>(8u),
        vec4<f32>(k.y - far, far, k.x - far, 256.0 - k.x - k.y + far),
        k.x + k.y > 0.0,
    );
}

fn blend_as_nvidia(v: vec4<f32>, share: vec4<f32>, kind: f32) -> f32 {
    let used = select(vec4<f32>(0.0), v, share > vec4<f32>(0.0));
    let size = abs(used);
    var top = max(max(size.x, size.y), max(size.z, size.w));
    if (kind > 2.5 || top >= 65536.0) {
        return dot(used, share) / 256.0;
    }
    var bits = 16384.0;
    if (kind > 1.5) {
        let code = select(1.055 * pow(top, 1.0 / 2.4) - 0.055, top * 12.92, top <= 0.0031308);
        let last = f32(u32(round(code * 255.0)) | 7u) / 255.0;
        top = select(pow((last + 0.055) / 1.055, 2.4), last / 12.92, last <= 0.04045) * 1.0001;
        bits = 128.0;
    }
    let unit = max(bitcast<f32>(bitcast<u32>(top) & 0x7f800000u), 1e-9) / bits;
    let sum = dot(trunc(used / unit), share) * (unit / 256.0);
    let step = max(bitcast<f32>(bitcast<u32>(sum) & 0x7f800000u) / 1024.0, exp2(-24.0));
    return sign(sum) * floor(abs(sum) / step + 0.5) * step;
}

fn srgb_as_nvidia(v: vec4<f32>) -> vec4<f32> {
    if (!SAME_READ) {
        return v;
    }
    var x = v * 65536.0;
    if (!AMD_LEVELS) {
        let code = select(1.055 * pow(v, vec4<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec4<f32>(0.0031308));
        let byte = round(code * 255.0) / 255.0;
        let light = select(pow((byte + 0.055) / 1.055, vec4<f32>(2.4)), byte / 12.92, byte <= vec4<f32>(0.04045));
        let unit = bitcast<vec4<f32>>(bitcast<vec4<u32>>(light) & vec4<u32>(0x7f800000u)) / 128.0;
        x = floor(light / max(unit, vec4<f32>(1e-9)) + 0.5) * unit * 65536.0;
    }
    let step = bitcast<vec4<f32>>(bitcast<vec4<u32>>(x) & vec4<u32>(0x7f800000u)) / 128.0;
    let up = (x == vec4<f32>(426.0)) | (x == vec4<f32>(458.0)) | (x == vec4<f32>(996.0))
        | (x == vec4<f32>(3568.0)) | (x == vec4<f32>(31360.0)) | (x == vec4<f32>(32128.0))
        | ((x > vec4<f32>(63500.0)) & (x < vec4<f32>(64500.0)));
    let down = (x == vec4<f32>(314.0)) | (x == vec4<f32>(948.0)) | (x == vec4<f32>(3472.0))
        | (x == vec4<f32>(3792.0)) | (x == vec4<f32>(4016.0)) | (x == vec4<f32>(7840.0))
        | ((x > vec4<f32>(62100.0)) & (x < vec4<f32>(63500.0)));
    let moved = x + select(vec4<f32>(0.0), step, up) - select(vec4<f32>(0.0), step, down);
    return select(moved, round(x / 20.0) * 20.0, x < vec4<f32>(250.0)) / 65536.0;
}

fn texel_as_nvidia(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, kind: f32, from_card: vec4<f32>) -> vec4<f32> {
    let eight = kind == 2.0;
    let size = vec2<i32>(textureDimensions(t));
    let at = spot_as_nvidia(uv, size);
    if (!at.between) {
        let own = textureLoad(t, clamp(at.corner, vec2<i32>(0), size - 1), 0);
        return vec4<f32>(select(own.rgb, srgb_as_nvidia(own.rgbb).rgb, eight), from_card.a);
    }
    let spot = vec2<f32>(at.corner + 1) / vec2<f32>(size);
    var r = textureGather(0, t, s, spot);
    var g = textureGather(1, t, s, spot);
    var b = textureGather(2, t, s, spot);
    var a = from_card.a;
    if (eight) {
        r = srgb_as_nvidia(r);
        g = srgb_as_nvidia(g);
        b = srgb_as_nvidia(b);
    } else if (a < 1.0) {
        a = blend_as_nvidia(textureGather(3, t, s, spot), at.share, kind);
    }
    return vec4<f32>(
        blend_as_nvidia(r, at.share, kind),
        blend_as_nvidia(g, at.share, kind),
        blend_as_nvidia(b, at.share, kind),
        a,
    );
}

fn pair_as_nvidia(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, kind: f32) -> vec2<f32> {
    let size = vec2<i32>(textureDimensions(t));
    let at = spot_as_nvidia(uv, size);
    let spot = vec2<f32>(at.corner + 1) / vec2<f32>(size);
    return vec2<f32>(
        blend_as_nvidia(textureGather(0, t, s, spot), at.share, kind),
        blend_as_nvidia(textureGather(1, t, s, spot), at.share, kind),
    );
}
