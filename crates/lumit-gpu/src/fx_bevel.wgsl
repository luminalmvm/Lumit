struct Params {
    light: vec4<f32>,
    highlight: vec4<f32>,
    shadow: vec4<f32>,
    ramp: f32,
    bias: f32,
    inside: f32,
    outside: f32,
    mix_amt: f32,
    reach: i32,
    pillow: u32,
    _pad: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

const NONE: f32 = 1000.0;
const CLEAR: f32 = 0.004;
const SOLID: f32 = 0.996;

@compute @workgroup_size(8, 8)
fn bevel_nearest(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var best = vec4<f32>(NONE, 0.0, NONE, 0.0);
    var least = vec2<f32>(NONE, NONE);
    for (var k: i32 = -p.reach; k <= p.reach; k = k + 1) {
        let x = xy.x + k;
        var a = 0.0;
        if (x >= 0 && x < size.x) {
            a = textureLoad(src, vec2<i32>(x, xy.y), 0).a;
        }
        let far = f32(abs(k));
        if (a < SOLID && far + a - 0.5 < least.x) {
            least.x = far + a - 0.5;
            best.x = f32(k);
            best.y = a;
        }
        if (a > CLEAR && far + 0.5 - a < least.y) {
            least.y = far + 0.5 - a;
            best.z = f32(k);
            best.w = a;
        }
    }
    textureStore(dst, xy, best);
}

fn alpha(xy: vec2<i32>, size: vec2<i32>) -> f32 {
    if (any(xy < vec2<i32>(0, 0)) || any(xy >= size)) {
        return 0.0;
    }
    return textureLoad(src, xy, 0).a;
}

fn to_edge(xy: vec2<i32>, off: vec2<i32>, size: vec2<i32>) -> f32 {
    let q = xy + off;
    let a = alpha(q, size);
    let nw = alpha(q + vec2<i32>(-1, -1), size);
    let ne = alpha(q + vec2<i32>(1, -1), size);
    let sw = alpha(q + vec2<i32>(-1, 1), size);
    let se = alpha(q + vec2<i32>(1, 1), size);
    let g = vec2<f32>(
        ne + 2.0 * alpha(q + vec2<i32>(1, 0), size) + se
            - nw - 2.0 * alpha(q + vec2<i32>(-1, 0), size) - sw,
        sw + 2.0 * alpha(q + vec2<i32>(0, 1), size) + se
            - nw - 2.0 * alpha(q + vec2<i32>(0, -1), size) - ne);
    let len = length(g);
    let d = vec2<f32>(off);
    if (len < 1e-3) {
        return abs(length(d) - abs(a - 0.5));
    }
    let n = g / len;
    let long = max(abs(n.x), abs(n.y));
    let short = min(abs(n.x), abs(n.y));
    let corner = 0.5 * short / long;
    var edge = (0.5 - a) * long;
    if (a < corner) {
        edge = 0.5 * (long + short) - sqrt(2.0 * long * short * a);
    } else if (a > 1.0 - corner) {
        edge = -0.5 * (long + short) + sqrt(2.0 * long * short * (1.0 - a));
    }
    let across = -dot(d, n) - edge;
    let along = max(abs(d.x * n.y - d.y * n.x) - 0.7, 0.0);
    return sqrt(across * across + along * along);
}

@compute @workgroup_size(8, 8)
fn bevel_ramp(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let inside = textureLoad(src, xy, 0).a >= 0.5;
    var least = NONE;
    var to = vec2<i32>(0, 0);
    for (var k: i32 = -p.reach; k <= p.reach; k = k + 1) {
        let y = xy.y + k;
        var n = vec4<f32>(0.0, 0.0, NONE, 0.0);
        if (y >= 0 && y < size.y) {
            n = textureLoad(orig, vec2<i32>(xy.x, y), 0);
        }
        let near = select(vec2<f32>(n.z, 0.5 - n.w), vec2<f32>(n.x, n.y - 0.5), inside);
        let far = sqrt(near.x * near.x + f32(k * k)) + near.y;
        if (near.x < NONE && far < least) {
            least = far;
            to = vec2<i32>(i32(near.x), k);
        }
    }
    var far = NONE;
    if (least < NONE) {
        far = to_edge(xy, to, size);
    }
    let d = select(-far, far, inside);
    textureStore(dst, xy, vec4<f32>(clamp(p.bias + d * p.ramp, 0.0, 1.0)));
}

fn height(xy: vec2<i32>, size: vec2<i32>) -> f32 {
    return textureLoad(orig, clamp(xy, vec2<i32>(0, 0), size - vec2<i32>(1, 1)), 0).a;
}

@compute @workgroup_size(8, 8)
fn bevel_shade(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let nw = height(xy + vec2<i32>(-1, -1), size);
    let ne = height(xy + vec2<i32>(1, -1), size);
    let sw = height(xy + vec2<i32>(-1, 1), size);
    let se = height(xy + vec2<i32>(1, 1), size);
    let gx = (ne + 2.0 * height(xy + vec2<i32>(1, 0), size) + se
        - nw - 2.0 * height(xy + vec2<i32>(-1, 0), size) - sw) / 8.0;
    let gy = (sw + 2.0 * height(xy + vec2<i32>(0, 1), size) + se
        - nw - 2.0 * height(xy + vec2<i32>(0, -1), size) - ne) / 8.0;
    var gain = p.light.w;
    if (p.pillow != 0u) {
        gain = gain * (2.0 * textureLoad(src, xy, 0).a - 1.0);
    }
    let n = vec2<f32>(-gx, -gy) * gain;
    let lz = p.light.z;
    let lit = (dot(n, p.light.xy) + lz) / sqrt(dot(n, n) + 1.0) - lz;
    let bright = clamp(lit / max(1.0 - lz, 1e-3), 0.0, 1.0) * p.highlight.a;
    let dark = clamp(-lit, 0.0, 1.0) * p.shadow.a;
    textureStore(dst, xy, vec4<f32>(p.highlight.rgb * bright + p.shadow.rgb * dark, bright + dark));
}

@compute @workgroup_size(8, 8)
fn bevel_combine(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let k = textureLoad(orig, xy, 0);
    let spread = o.a * p.inside + (1.0 - o.a) * p.outside;
    let over = vec4<f32>(o.rgb * (1.0 - k.a * p.inside) + k.rgb * spread,
                         o.a + k.a * (1.0 - o.a) * p.outside);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + over * p.mix_amt);
}
