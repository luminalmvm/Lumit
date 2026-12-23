struct Shown {
    eye: vec4<f32>,
    right: vec4<f32>,
    down: vec4<f32>,
    ahead: vec4<f32>,
    from_box: array<vec4<f32>, 4>,
    cells: vec4<f32>,
    low: vec4<f32>,
    high: vec4<f32>,
    more: vec4<f32>,
};

@group(0) @binding(0) var<uniform> e: Shown;
@group(0) @binding(1) var<storage, read> embers: array<vec4<f32>>;
@group(0) @binding(2) var fields: texture_3d<f32>;
@group(0) @binding(3) var clamped: sampler;
@group(0) @binding(4) var depth: texture_2d<f32>;

const SMALLEST: f32 = 0.7;
const SPREAD: f32 = 3.0;
const TOP: f32 = 1.4;
const SMOKE_STEPS: i32 = 12;
const MOST_LENS: f32 = 160.0;
const BRIGHTER: f32 = 5.0;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) light: vec3<f32>,
    @location(2) @interpolate(flat) half_long: f32,
    @location(3) @interpolate(flat) away: f32,
    @location(4) @interpolate(flat) soft: f32,
};

fn placed(q: vec3<f32>) -> vec3<f32> {
    return e.from_box[0].xyz * q.x + e.from_box[1].xyz * q.y + e.from_box[2].xyz * q.z;
}

fn seen(p: vec3<f32>) -> vec3<f32> {
    let q = p - e.eye.xyz;
    let z = dot(q, e.ahead.xyz) / e.eye.w;
    let at = vec2<f32>(dot(q, e.right.xyz), dot(q, e.down.xyz)) / max(z, 1e-4);
    return vec3<f32>((at + vec2<f32>(e.right.w, e.down.w) * 0.5) * e.ahead.w, z);
}

fn past_gas(q: vec3<f32>, p: vec3<f32>) -> f32 {
    let to = e.eye.xyz - p;
    let x = e.from_box[0].xyz;
    let y = e.from_box[1].xyz;
    let z = e.from_box[2].xyz;
    let way = vec3<f32>(dot(to, x) / dot(x, x), dot(to, y) / dot(y, y), dot(to, z) / dot(z, z));
    let safe = select(way, vec3<f32>(1e-9), abs(way) < vec3<f32>(1e-9));
    let far = max(-q / safe, (vec3<f32>(1.0) - q) / safe);
    let end = clamp(min(far.x, min(far.y, far.z)), 0.0, 1.0);
    var sum: f32 = 0.0;
    for (var k = 0; k < SMOKE_STEPS; k = k + 1) {
        let t = (f32(k) + 0.5) / f32(SMOKE_STEPS) * end;
        let f = textureSampleLevel(fields, clamped, q + way * t, 0.0).xy;
        sum = sum + f.x * (1.0 - 0.85 * smoothstep(0.0, 0.5, f.y - 0.3));
    }
    return exp(-sum * length(to) * end / f32(SMOKE_STEPS) * e.more.y);
}

@vertex
fn ember_out(@builtin(vertex_index) k: u32, @builtin(instance_index) i: u32) -> Out {
    var out: Out;
    out.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    let own = embers[i * 2u];
    let speed = embers[i * 2u + 1u];
    if (own.w <= 0.0) {
        return out;
    }
    let q = own.xyz / e.cells.xyz;
    let p = placed(q) + e.from_box[3].xyz;
    let a = seen(p);
    let b = seen(p - placed(speed.xyz / e.cells.xyz) * e.cells.w);
    if (a.z < 0.02 || b.z < 0.02) {
        return out;
    }
    let grain = f32((i * 2654435769u) >> 8u) / 16777216.0;
    let real = e.more.x * (0.4 + 1.6 * grain * grain * grain * grain) * 0.5 / a.z * e.ahead.w;
    let sharp = max(real, SMALLEST);
    let lens = min(e.from_box[0].w * abs(a.z - e.from_box[1].w) / a.z, MOST_LENS);
    let wide = sqrt(sharp * sharp + lens * lens);
    let along = a.xy - b.xy;
    let long = length(along);
    let dir = select(vec2<f32>(1.0, 0.0), along / max(long, 1e-6), long > 1e-3);
    let side = vec2<f32>(f32(k & 1u), f32(k >> 1u)) * 2.0 - vec2<f32>(1.0);
    out.half_long = long * 0.5 / wide;
    out.at = side * vec2<f32>(out.half_long + SPREAD, SPREAD);
    let middle = (a.xy + b.xy) * 0.5;
    let at = middle + (dir * out.at.x + vec2<f32>(-dir.y, dir.x) * out.at.y) * wide;
    let size = vec2<f32>(textureDimensions(depth));
    out.pos = vec4<f32>(at.x / size.x * 2.0 - 1.0, 1.0 - at.y / size.y * 2.0, 0.0, 1.0);
    let heat = clamp(own.w / max(speed.w, 1e-4), 0.0, 1.0);
    let young = smoothstep(0.0, 0.05, speed.w - own.w);
    let blink = 0.75 + 0.25 * sin(own.w * (17.0 + 23.0 * grain) + grain * 40.0);
    let bright = e.high.w * pow(heat, 1.3) * young * blink * (real * real) / (wide * wide)
        / pow(1.0 + out.half_long, 0.55);
    out.soft = smoothstep(0.8, 2.5, lens / sharp);
    out.light = mix(e.low.rgb, e.high.rgb, smoothstep(0.1, 0.8, heat)) * bright * past_gas(q, p)
        * mix(1.0, BRIGHTER, out.soft);
    out.away = a.z;
    return out;
}

@fragment
fn ember_light(in: Out) -> @location(0) vec4<f32> {
    let stops = textureLoad(depth, vec2<i32>(in.pos.xy), 0).rg;
    let there = max(stops.r, stops.g) + e.more.z;
    if (there < in.away) {
        discard;
    }
    let tail = clamp((in.at.x + in.half_long) / max(in.half_long * 2.0, 1e-3), 0.0, 1.0);
    let far = vec2<f32>(max(abs(in.at.x) - in.half_long, 0.0), in.at.y / mix(mix(0.5, 1.0, tail), 1.0, in.soft));
    let d = dot(far, far);
    let point = exp(-d * 2.6) + 0.03 * max(exp(-d * 0.45) - 0.017, 0.0);
    let disc = 0.42 * (1.0 - smoothstep(0.8, 1.05, sqrt(d)));
    let light = in.light * mix(mix(0.25, 1.0, tail), 1.0, in.soft) * mix(point, disc, in.soft);
    let most = max(light.r, max(light.g, light.b));
    if (most <= 1e-5) {
        discard;
    }
    let each = TOP * (vec3<f32>(1.0) - exp(-light / TOP));
    let even = light * (TOP * (1.0 - exp(-most / TOP)) / most);
    return vec4<f32>(mix(even, each, e.low.w) * e.more.w, 0.0);
}
