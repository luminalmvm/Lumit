struct Params {
    w: u32,
    h: u32,
    sw: u32,
    sh: u32,
    at: u32,
    base: u32,
    ow: u32,
    oh: u32,
    sign: f32,
    still: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> f_in: array<vec4f>;
@group(0) @binding(2) var<storage, read> c_in: array<f32>;
@group(0) @binding(3) var out_tex: texture_storage_2d<rgba32float, write>;
@group(0) @binding(4) var guide: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> luma: array<f32>;

const SAME: f32 = 0.5;
const LUMA_SIGMA2: f32 = 0.0025;

fn encode(c: vec3f) -> vec3f {
    let x = clamp(c, vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3f(0.0031308));
}

fn within(q: vec2i) -> u32 {
    let at = clamp(q, vec2i(0), vec2i(i32(P.w), i32(P.h)) - 1);
    return u32(at.y) * P.w + u32(at.x);
}

fn field(i: u32) -> vec3f {
    return vec3f(f_in[i].xy, c_in[i]);
}

@compute @workgroup_size(8, 8)
fn write_field(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.ow || gid.y >= P.oh) {
        return;
    }
    if (P.still == 1u) {
        textureStore(out_tex, vec2i(gid.xy), vec4f(0.0, 0.0, 1.0, 0.0));
        return;
    }
    if (P.ow == P.w && P.oh == P.h) {
        let own = field(gid.y * P.w + gid.x);
        textureStore(out_tex, vec2i(gid.xy), vec4f(own.xy * P.sign, own.z, 0.0));
        return;
    }
    let ratio = vec2f(f32(P.w), f32(P.h)) / vec2f(f32(P.ow), f32(P.oh));
    let c = clamp(
        (vec2f(gid.xy) + 0.5) * ratio - 0.5,
        vec2f(0.0),
        vec2f(f32(P.w - 1u), f32(P.h - 1u)),
    );
    let at = vec2i(floor(c));
    let t = c - vec2f(at);
    let c00 = field(within(at));
    let c10 = field(within(at + vec2i(1, 0)));
    let c01 = field(within(at + vec2i(0, 1)));
    let c11 = field(within(at + vec2i(1, 1)));
    var s = (c00 * (1.0 - t.x) + c10 * t.x) * (1.0 - t.y) + (c01 * (1.0 - t.x) + c11 * t.x) * t.y;
    let low = min(min(c00.xy, c10.xy), min(c01.xy, c11.xy));
    let high = max(max(c00.xy, c10.xy), max(c01.xy, c11.xy));
    if (max(high.x - low.x, high.y - low.y) > SAME) {
        let own = dot(encode(textureLoad(guide, vec2i(gid.xy), 0).rgb), vec3f(0.2126, 0.7152, 0.0722));
        var near: array<vec3f, 16>;
        var weights: array<f32, 16>;
        for (var n = 0; n < 16; n++) {
            let q = at + vec2i(n % 4, n / 4) - 1;
            let i = within(q);
            let away = max(1.0 - abs(vec2f(q) - c) / 2.0, vec2f(0.0));
            let d = luma[i] - own;
            near[n] = field(i);
            weights[n] = away.x * away.y * exp(-(d * d) / LUMA_SIGMA2);
        }
        var most = 1e-6;
        for (var n = 0; n < 16; n++) {
            var sum = vec3f(0.0);
            var total = 0.0;
            for (var m = 0; m < 16; m++) {
                let apart = near[m].xy - near[n].xy;
                let w = weights[m] * exp(-dot(apart, apart));
                sum += near[m] * w;
                total += w;
            }
            if (total > most) {
                most = total;
                s = sum / total;
            }
        }
    }
    let scale = f32(P.ow) / f32(P.w) * P.sign;
    textureStore(out_tex, vec2i(gid.xy), vec4f(s.xy * scale, clamp(s.z, 0.0, 1.0), 0.0));
}

@compute @workgroup_size(8, 8)
fn write_both(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = gid.y * P.w + gid.x;
    let back = vec2f(c_in[i * 4u], c_in[i * 4u + 1u]);
    textureStore(out_tex, vec2i(gid.xy), vec4f(f_in[i].xy, back));
}
