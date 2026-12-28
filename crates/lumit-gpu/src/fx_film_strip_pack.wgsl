struct Pack {
    origin: vec2<i32>,
    size: vec2<i32>,
    crop: vec2<f32>,
    blank: i32,
    _pad: i32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> pack: Pack;
@group(0) @binding(5) var smp: sampler;

const MOST: f32 = 12.0;

@compute @workgroup_size(8, 8)
fn film_strip_pack(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = vec2<i32>(id.xy);
    if (any(at >= pack.size)) {
        return;
    }
    if (pack.blank != 0) {
        textureStore(dst, pack.origin + at, vec4<f32>(0.0, 0.0, 0.0, 1.0));
        return;
    }
    let size = vec2<f32>(pack.size);
    let step = pack.crop / size;
    let middle = ((vec2<f32>(at) + 0.5) / size - 0.5) * pack.crop + 0.5;
    let taps = clamp(ceil(step * vec2<f32>(textureDimensions(src))), vec2<f32>(1.0), vec2<f32>(MOST));
    var sum = vec3<f32>(0.0);
    for (var y = 0.0; y < taps.y; y += 1.0) {
        for (var x = 0.0; x < taps.x; x += 1.0) {
            let q = middle + ((vec2<f32>(x, y) + 0.5) / taps - 0.5) * step;
            if (all(q >= vec2<f32>(0.0)) && all(q <= vec2<f32>(1.0))) {
                let c = textureSampleLevel(src, smp, q, 0.0).rgb;
                sum += min(select(vec3<f32>(0.0), c, c > vec3<f32>(0.0)), vec3<f32>(4096.0));
            }
        }
    }
    textureStore(dst, pack.origin + at, vec4<f32>(sum / (taps.x * taps.y), 1.0));
}
