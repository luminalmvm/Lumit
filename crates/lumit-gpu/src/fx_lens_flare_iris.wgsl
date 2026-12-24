struct Tables {
    twiddle: array<vec2<f32>, 128>,
    phase: array<vec2<f32>, 256>,
    bands: array<vec4<f32>, 100>,
    peak: vec4<f32>,
};

const N: u32 = 256u;
const LINE_BITS: u32 = 8u;
const TEXELS: u32 = 65536u;
const BANDS: u32 = 100u;
const LAST: f32 = 255.0;

@group(0) @binding(0) var<storage, read> vignette: array<u32>;
@group(0) @binding(1) var<storage, read> mask: array<f32>;
@group(0) @binding(2) var<storage, read> tables: Tables;
@group(0) @binding(3) var<storage, read_write> waves: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> pattern: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> light: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> peaks: array<atomic<u32>, 8>;
@group(0) @binding(7) var sprite: texture_storage_2d<rgba32float, write>;
@group(0) @binding(8) var wider: texture_2d<f32>;
@group(0) @binding(9) var halved: texture_storage_2d<rgba32float, write>;

var<workgroup> row: array<vec4<f32>, N>;
var<workgroup> tops: array<atomic<u32>, 4>;

fn cmul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

fn passes(slice: u32, at: u32) -> f32 {
    let i = slice * TEXELS + at;
    return unpack2x16unorm(vignette[i >> 1u])[i & 1u];
}

@compute @workgroup_size(256, 1, 1)
fn iris_rows(@builtin(local_invocation_id) lid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>) {
    let x = lid.x;
    let y = wid.x;
    let pair = wid.y;
    if (x == 0u && y == 0u) {
        atomicStore(&peaks[pair * 2u], 0u);
        atomicStore(&peaks[pair * 2u + 1u], 0u);
    }
    let at = y * N + x;
    let wave = cmul(tables.phase[x], tables.phase[y]) * mask[at];
    row[reverseBits(x) >> (32u - LINE_BITS)] =
        vec4<f32>(wave * passes(pair * 2u, at), wave * passes(pair * 2u + 1u, at));
    workgroupBarrier();
    for (var half = 1u; half < N; half = half * 2u) {
        if (x < N / 2u) {
            butterfly(x, half);
        }
        workgroupBarrier();
    }
    waves[pair * TEXELS + at] = row[x];
}

fn butterfly(b: u32, half: u32) {
    let k = b & (half - 1u);
    let i = (b / half) * half * 2u + k;
    let w = tables.twiddle[k * (N / 2u / half)];
    let a = row[i];
    let c = row[i + half];
    let turned = vec4<f32>(cmul(c.xy, w), cmul(c.zw, w));
    row[i] = a + turned;
    row[i + half] = a - turned;
}

@compute @workgroup_size(256, 1, 1)
fn iris_columns(@builtin(local_invocation_id) lid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>) {
    let y = lid.x;
    let at = wid.y * TEXELS + y * N + wid.x;
    row[reverseBits(y) >> (32u - LINE_BITS)] = waves[at];
    workgroupBarrier();
    for (var half = 1u; half < N; half = half * 2u) {
        if (y < N / 2u) {
            butterfly(y, half);
        }
        workgroupBarrier();
    }
    let sum = row[y];
    waves[at] = vec4<f32>(length(sum.xy), length(sum.zw), 0.0, 0.0);
}

fn centred(x: i32, y: i32) -> u32 {
    let p = vec2<u32>(clamp(vec2<i32>(x, y), vec2<i32>(0), vec2<i32>(i32(N) - 1)));
    let q = (p + N / 2u) & vec2<u32>(N - 1u);
    return q.y * N + q.x;
}

@compute @workgroup_size(8, 8, 1)
fn iris_soften(@builtin(global_invocation_id) gid: vec3<u32>) {
    var sum = vec4<f32>(0.0);
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let at = centred(i32(gid.x) + dx, i32(gid.y) + dy) + gid.z * 2u * TEXELS;
            let share = f32((2 - abs(dx)) * (2 - abs(dy))) / 16.0;
            sum = sum + share * vec4<f32>(waves[at].xy, waves[at + TEXELS].xy);
        }
    }
    pattern[gid.z * TEXELS + gid.y * N + gid.x] = sum;
}

@compute @workgroup_size(8, 8, 1)
fn iris_spread(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    if (li < 4u) {
        atomicStore(&tops[li], 0u);
    }
    workgroupBarrier();
    let ndc = 2.0 * vec2<f32>(gid.xy) / LAST - 1.0;
    var red = vec4<f32>(0.0);
    var green = vec4<f32>(0.0);
    var blue = vec4<f32>(0.0);
    let base = gid.z * TEXELS;
    if (dot(ndc, ndc) < 1.0) {
        for (var k = 0u; k < BANDS; k = k + 1u) {
            let band = tables.bands[k];
            let p = (ndc * band.x * 0.5 + 0.5) * LAST;
            if (any(p < vec2<f32>(0.0)) || any(p > vec2<f32>(LAST))) {
                continue;
            }
            let c = min(vec2<u32>(p), vec2<u32>(N - 2u));
            let t = p - vec2<f32>(c);
            let at = base + c.y * N + c.x;
            let upper = mix(pattern[at], pattern[at + 1u], t.x);
            let lower = mix(pattern[at + N], pattern[at + N + 1u], t.x);
            let seen = mix(upper, lower, t.y);
            red = red + band.y * seen;
            green = green + band.z * seen;
            blue = blue + band.w * seen;
        }
    }
    for (var i = 0u; i < 4u; i = i + 1u) {
        let rgb = max(vec3<f32>(red[i], green[i], blue[i]), vec3<f32>(0.0));
        light[(gid.z * 4u + i) * TEXELS + gid.y * N + gid.x] = vec4<f32>(rgb, 0.0);
        atomicMax(&tops[i], bitcast<u32>(max(rgb.x, max(rgb.y, rgb.z))));
    }
    workgroupBarrier();
    if (li < 4u) {
        atomicMax(&peaks[gid.z * 4u + li], atomicLoad(&tops[li]));
    }
}

@compute @workgroup_size(8, 8, 1)
fn iris_finish(@builtin(global_invocation_id) gid: vec3<u32>) {
    var held = gid.z;
    var peak = bitcast<f32>(atomicLoad(&peaks[held]));
    while (held > 0u && peak <= 1e-9) {
        held = held - 1u;
        peak = bitcast<f32>(atomicLoad(&peaks[held]));
    }
    let r = length(2.0 * vec2<f32>(gid.xy) / LAST - 1.0);
    let t = clamp((r - 0.7) / 0.3, 0.0, 1.0);
    let fade = 1.0 - t * t * (3.0 - 2.0 * t);
    let rgb = light[held * TEXELS + gid.y * N + gid.x].rgb;
    textureStore(
        sprite,
        vec2<i32>(i32(gid.x), i32(gid.z * N + gid.y)),
        vec4<f32>(rgb * (tables.peak.x / max(peak, 1e-9) * fade), 0.0),
    );
}

@compute @workgroup_size(8, 8, 1)
fn iris_halve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let to = textureDimensions(halved);
    if (any(gid.xy >= to)) {
        return;
    }
    let res = i32(to.x) * 2;
    let slice = i32(gid.y / to.x);
    let corner = 2 * vec2<i32>(i32(gid.x), i32(gid.y % to.x)) - 1;
    var sum = vec3<f32>(0.0);
    for (var j = 0; j < 4; j = j + 1) {
        for (var i = 0; i < 4; i = i + 1) {
            let at = corner + vec2<i32>(i, j);
            if (all(at >= vec2<i32>(0)) && all(at < vec2<i32>(res))) {
                let share = select(0.375, 0.125, i == 0 || i == 3)
                    * select(0.375, 0.125, j == 0 || j == 3);
                sum = sum + textureLoad(wider, vec2<i32>(at.x, slice * res + at.y), 0).rgb * share;
            }
        }
    }
    textureStore(halved, vec2<i32>(gid.xy), vec4<f32>(sum, 0.0));
}
