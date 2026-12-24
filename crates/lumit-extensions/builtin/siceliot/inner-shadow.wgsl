// Inner shadow: a soft shadow cast inside the layer's edges, as Cavalry's
// Inner Shadow Filter. The layer's outside is shifted by Distance towards
// Angle, blurred by Size at half size, and laid over the layer
// where it draws. Past the layer's own edges counts as outside.

struct Params {
    /// @default(0, 0, 0, 0.75) Colour
    colour: vec4<f32>,
    /// @dial @default(45) Angle
    angle: f32,
    /// @slider(0, 200) @default(12) @unit(px) Distance
    distance: f32,
    /// @slider(0, 200) @default(16) @unit(px) Size
    size: f32,
    /// @bounded(0, 100) @default(0) Choke
    choke: f32,
};

const IS_TAPS: f32 = 100.0;

fn is_outside(at: vec2<i32>) -> f32 {
    let size = vec2<i32>(lumit_size());
    if (any(at < vec2<i32>(0)) || any(at >= size)) {
        return 1.0;
    }
    return 1.0 - lumit_load(at).a;
}

// The outside at half size, and in green over twice the width for wide blurs.
fn small(uv: vec2<f32>) -> vec4<f32> {
    let at = vec2<i32>(floor(uv * lumit_size() - 0.499));
    var near = 0.0;
    var wide = 0.0;
    for (var y = -1; y <= 2; y += 1) {
        for (var x = -1; x <= 2; x += 1) {
            let v = is_outside(at + vec2<i32>(x, y));
            wide += v;
            near += select(0.0, v, (x == 0 || x == 1) && (y == 0 || y == 1));
        }
    }
    return vec4<f32>(near / 4.0, wide / 16.0, 0.0, 1.0);
}

fn is_blur(t: texture_2d<f32>, uv: vec2<f32>, dir: vec2<i32>) -> f32 {
    let size = vec2<f32>(textureDimensions(t));
    let at = (uv * lumit_size() + vec2<f32>(lumit.roi_offset)) / lumit_raster() * size - 0.5;
    let shift = vec2<f32>(cos(radians(p.angle)), sin(radians(p.angle))) * p.distance;
    let half = lumit.comp_scale * size.x / lumit_raster().x;
    let radius = max(p.size * half, 1.0);
    let skip = select(2.0 * ceil(radius / IS_TAPS), 1.0, radius < 24.0);
    let middle = dot(at - shift * half, vec2<f32>(dir));
    let start = ceil(middle - radius);
    let here = vec2<i32>(round(at)) * (vec2<i32>(1) - dir);
    let last = vec2<i32>(size) - 1;
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0; i <= i32(2.0 * IS_TAPS); i += 1) {
        let n = start + f32(i) * skip;
        if (n > middle + radius) {
            break;
        }
        let x = (n - middle) / radius;
        let w = exp(-4.0 * x * x);
        let q = here + dir * i32(n);
        var v = 1.0;
        if (all(q >= vec2<i32>(0)) && all(q <= last)) {
            let s = textureLoad(t, q, 0);
            v = select(s.r, s.g, skip > 1.0);
        }
        sum += v * w;
        total += w;
    }
    return sum / max(total, 1e-6);
}

fn spread_x(uv: vec2<f32>) -> vec4<f32> {
    let v = is_blur(pass_small, uv, vec2<i32>(1, 0));
    return vec4<f32>(v, v, v, 1.0);
}

fn spread_y(uv: vec2<f32>) -> vec4<f32> {
    let v = is_blur(pass_spread_x, uv, vec2<i32>(0, 1));
    return vec4<f32>(v, v, v, 1.0);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let here = lumit_sample(uv);
    var s = lumit_read(pass_spread_y, uv).r;
    s = clamp(s / (1.0 - 0.95 * p.choke / 100.0), 0.0, 1.0);
    let a = s * p.colour.a;
    return vec4<f32>(here.rgb * (1.0 - a) + p.colour.rgb * a * here.a, here.a);
}
