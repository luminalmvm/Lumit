struct PhysMapPass {
    w: u32,
    h: u32,
    source: u32,
    pad: u32,
    contrast: f32,
    threshold: f32,
    pad2: vec2<f32>,
};

@group(0) @binding(0) var<uniform> map_pass: PhysMapPass;
@group(0) @binding(1) var map_picture: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> map_cells: array<u32>;

fn phys_map_encode(c: f32) -> f32 {
    let v = clamp(c, 0.0, 1.0);
    if (v <= 0.0031308) {
        return v * 12.92;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

fn phys_map_byte(v: f32) -> u32 {
    return u32(min(clamp(v, 0.0, 1.0) * 255.0 + 0.5, 255.0));
}

fn phys_map_weight(px: vec4<f32>) -> f32 {
    let a = clamp(px.a, 0.0, 1.0);
    if (map_pass.source == 0u) {
        return a;
    }
    var rgb = vec3<f32>(0.0);
    if (px.a > 0.0) {
        rgb = px.rgb / px.a;
    }
    var l = clamp(
        phys_map_encode(rgb.r) * 0.2126 + phys_map_encode(rgb.g) * 0.7152 + phys_map_encode(rgb.b) * 0.0722,
        0.0,
        1.0,
    );
    if (map_pass.source == 2u) {
        l = 1.0 - l;
    }
    let q = (l - map_pass.threshold) / max(1.0 - map_pass.threshold, 0.0001);
    if (q <= 0.0) {
        return 0.0;
    }
    return pow(min(q, 1.0), max(map_pass.contrast, 0.05)) * a;
}

@compute @workgroup_size(8, 8)
fn phys_map(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= map_pass.w || gid.y >= map_pass.h) {
        return;
    }
    let size = textureDimensions(map_picture);
    let x0 = gid.x * size.x / map_pass.w;
    let x1 = max((gid.x + 1u) * size.x / map_pass.w, x0 + 1u);
    let y0 = gid.y * size.y / map_pass.h;
    let y1 = max((gid.y + 1u) * size.y / map_pass.h, y0 + 1u);
    var weight = 0.0;
    var colour = vec4<f32>(0.0);
    var n = 0.0;
    for (var y = y0; y < min(y1, size.y); y++) {
        for (var x = x0; x < min(x1, size.x); x++) {
            let px = textureLoad(map_picture, vec2<u32>(x, y), 0);
            weight += phys_map_weight(px);
            colour += max(px, vec4<f32>(0.0));
            n += 1.0;
        }
    }
    var rgb = vec3<f32>(0.0);
    if (colour.a > 1e-5) {
        rgb = colour.rgb / colour.a;
    }
    let w = select(0.0, weight / n, n > 0.0);
    map_cells[gid.y * map_pass.w + gid.x] = phys_map_byte(phys_map_encode(rgb.r))
        | (phys_map_byte(phys_map_encode(rgb.g)) << 8u)
        | (phys_map_byte(phys_map_encode(rgb.b)) << 16u)
        | (phys_map_byte(w) << 24u);
}

struct PhysLayerPass {
    inv: array<vec4<f32>, 3>,
    size: vec4<f32>,
    wear: vec4<f32>,
    bbox: vec4<f32>,
    seed: vec4<u32>,
};

@group(0) @binding(3) var<uniform> layer_pass: PhysLayerPass;
@group(0) @binding(4) var layer_base: texture_2d<f32>;
@group(0) @binding(5) var layer_picture: texture_2d<f32>;
@group(0) @binding(6) var dst: texture_storage_2d<rgba16float, write>;

fn phys_layer_texel(p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(layer_picture));
    return textureLoad(layer_picture, clamp(p, vec2<i32>(0), size - 1), 0);
}

fn phys_layer_sample(uv: vec2<f32>) -> vec4<f32> {
    let at = uv * layer_pass.size.zw - 0.5;
    let fl = floor(at);
    let f = at - fl;
    let i = vec2<i32>(fl);
    let top = mix(phys_layer_texel(i), phys_layer_texel(i + vec2<i32>(1, 0)), f.x);
    let bottom = mix(phys_layer_texel(i + vec2<i32>(0, 1)), phys_layer_texel(i + vec2<i32>(1, 1)), f.x);
    return mix(top, bottom, f.y);
}

fn phys_layer_hash(x: u32) -> f32 {
    var s = x * 747796405u + 2891336453u;
    s = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return f32((s ^ (s >> 22u)) >> 8u) * 5.96046448e-08;
}

fn phys_layer_shown(uv: vec2<f32>) -> f32 {
    if (layer_pass.wear.x < 2.0) {
        return 1.0;
    }
    let p = layer_pass.wear.y;
    let soft = layer_pass.wear.z;
    let band = layer_pass.wear.w;
    let sweep = layer_pass.seed.y;
    var gone = 0.0;
    if (sweep >= 1u) {
        let b = layer_pass.bbox;
        let sx = clamp((uv.x - b.x) / max(b.y - b.x, 0.0001), 0.0, 1.0);
        let sy = clamp((uv.y - b.z) / max(b.w - b.z, 0.0001), 0.0, 1.0);
        var s = sx;
        if (sweep == 2u) {
            s = 1.0 - sx;
        } else if (sweep == 3u) {
            s = sy;
        } else if (sweep >= 4u) {
            s = 1.0 - sy;
        }
        gone = clamp((p * (band + 1.0) - s) / band, 0.0, 1.0);
    } else {
        let cell = vec2<u32>(clamp(uv, vec2<f32>(0.0), vec2<f32>(0.99999)) * layer_pass.size.zw);
        let k = phys_layer_hash((cell.y * u32(layer_pass.size.z) + cell.x) ^ layer_pass.seed.x) * (1.0 - soft);
        gone = clamp((p - k) / soft, 0.0, 1.0);
    }
    return 1.0 - gone * gone * (3.0 - 2.0 * gone);
}

@compute @workgroup_size(8, 8)
fn phys_layer(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (f32(gid.x) >= layer_pass.size.x || f32(gid.y) >= layer_pass.size.y) {
        return;
    }
    let base = textureLoad(layer_base, vec2<i32>(gid.xy), 0);
    let px = vec3<f32>(f32(gid.x) + 0.5, f32(gid.y) + 0.5, 1.0);
    let q = vec3<f32>(dot(layer_pass.inv[0].xyz, px), dot(layer_pass.inv[1].xyz, px), dot(layer_pass.inv[2].xyz, px));
    var c = vec4<f32>(0.0);
    if (q.z > 0.0) {
        let uv = q.xy / q.z;
        if (all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))) {
            c = phys_layer_sample(uv) * phys_layer_shown(uv);
        }
    }
    textureStore(dst, vec2<i32>(gid.xy), c + base * (1.0 - c.a));
}

struct PhysStackPass {
    plane: vec4<f32>,
    mode: vec4<u32>,
};

fn phys_stack_blend(mode: u32, b: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    let cb = select(vec3<f32>(0.0), b.rgb / b.a, b.a > 0.0);
    let cs = select(vec3<f32>(0.0), s.rgb / s.a, s.a > 0.0);
    let mixed = blend_pixel(mode, vec4<f32>(cb, 1.0), vec4<f32>(cs, 1.0)).rgb;
    return vec4<f32>(s.rgb * (1.0 - b.a) + b.rgb * (1.0 - s.a) + s.a * b.a * mixed, s.a + b.a - s.a * b.a);
}

@group(0) @binding(7) var<uniform> stack_pass: PhysStackPass;
@group(0) @binding(8) var stack_under: texture_2d<f32>;
@group(0) @binding(9) var stack_under_depth: texture_2d<f32>;
@group(0) @binding(10) var stack_over: texture_2d<f32>;
@group(0) @binding(11) var stack_over_depth: texture_2d<f32>;
@group(0) @binding(12) var out_tex: texture_storage_2d<rgba16float, write>;
@group(0) @binding(13) var stack_depth_out: texture_storage_2d<r32float, write>;
@group(0) @binding(14) var stack_under_own: texture_2d<f32>;
@group(0) @binding(15) var stack_over_own: texture_2d<f32>;
@group(0) @binding(16) var stack_own_out: texture_storage_2d<r32float, write>;

fn stack_own(kept: u32, drawn: f32) -> f32 {
    return select(f32(kept), drawn, kept == 2u);
}

@compute @workgroup_size(8, 8)
fn phys_stack(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(stack_over);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let p = vec2<i32>(gid.xy);
    let a = textureLoad(stack_under, p, 0);
    var da = dot(stack_pass.plane.xyz, vec3<f32>(f32(gid.x) + 0.5, f32(gid.y) + 0.5, 1.0));
    if (stack_pass.plane.w == 0.0) {
        da = textureLoad(stack_under_depth, p, 0).x;
    }
    let b = textureLoad(stack_over, p, 0);
    let db = textureLoad(stack_over_depth, p, 0).x;
    let over_near = stack_pass.mode.y != 0u || db < 0.0 || (da >= 0.0 && db >= da);
    let near = select(a, b, over_near);
    let far = select(b, a, over_near);
    let solid = select(vec2<f32>(a.a, b.a), vec2<f32>(0.0), vec2<f32>(da, db) < vec2<f32>(0.0));
    let some = select(vec2<f32>(a.a, b.a), solid, max(solid.x, solid.y) > 1e-3);
    let wa = some.x * select(1.0, 1.0 - some.y, over_near);
    let wb = some.y * select(1.0 - some.x, 1.0, over_near);
    var d = max(abs(da), abs(db));
    if (wa + wb > 1e-6) {
        d = (wa * abs(da) + wb * abs(db)) / (wa + wb);
    }
    if (min(da, db) < 0.0 && max(solid.x, solid.y) < 0.5) {
        d = -d;
    }
    let mixes = stack_pass.mode.x != 0u;
    let lum = vec3<f32>(0.2126, 0.7152, 0.0722);
    let light = max(vec2<f32>(dot(a.rgb, lum), dot(b.rgb, lum)), vec2<f32>(0.0)) * vec2<f32>(
        select(1.0, 1.0 - b.a, over_near && !mixes),
        select(1.0 - a.a, 1.0, over_near),
    );
    let own = vec2<f32>(
        stack_own(stack_pass.mode.z, textureLoad(stack_under_own, p, 0).x),
        stack_own(stack_pass.mode.w, textureLoad(stack_over_own, p, 0).x),
    );
    var share = select(own.x, own.y, over_near);
    if (light.x + light.y > 1e-6) {
        share = dot(light, own) / (light.x + light.y);
    }
    textureStore(stack_own_out, p, vec4<f32>(share, 0.0, 0.0, 1.0));
    var out = near + far * (1.0 - near.a);
    if (stack_pass.mode.x != 0u && over_near) {
        out = phys_stack_blend(stack_pass.mode.x, a, b);
    }
    textureStore(out_tex, p, out);
    textureStore(stack_depth_out, p, vec4<f32>(d, 0.0, 0.0, 1.0));
}
