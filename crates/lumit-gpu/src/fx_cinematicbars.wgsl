struct Params {
    fill: vec4<f32>,
    frame: vec4<f32>,
    ratio: f32,
    amount: f32,
    offset: f32,
    band: f32,
    opacity: f32,
    mix_amt: f32,
    orientation: u32,
    _pad: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn cover(c: f32, size: f32, near: f32, far: f32) -> f32 {
    let a = clamp((c - near - 0.5) / p.band + 1.0, 0.0, 1.0);
    let b = clamp((size - far - c - 0.5) / p.band + 1.0, 0.0, 1.0);
    return 1.0 - min(a, b);
}

@compute @workgroup_size(8, 8)
fn cinematic_bars(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    var frame = vec4<f32>(0.0, 0.0, f32(size.x), f32(size.y));
    if (p.frame.z > 0.0) {
        frame = p.frame;
    }
    let w = frame.z;
    let h = frame.w;
    let vertical = p.orientation == 2u || (p.orientation == 0u && p.ratio < w / h);
    var total = max(h - w / p.ratio, 0.0);
    if (vertical) {
        total = max(w - h * p.ratio, 0.0);
    }
    let t = total * p.amount;
    let near = t * 0.5 * (1.0 + p.offset);
    let far = t * 0.5 * (1.0 - p.offset);
    let x = f32(xy.x) + 0.5 - frame.x;
    let y = f32(xy.y) + 0.5 - frame.y;
    let outside = x < 0.0 || y < 0.0 || x > w || y > h;
    if (outside || (near <= 0.0 && far <= 0.0)) {
        textureStore(dst, xy, o);
        return;
    }
    var a = cover(y, h, near, far);
    if (vertical) {
        a = cover(x, w, near, far);
    }
    a = a * p.mix_amt;
    textureStore(dst, xy, o * (1.0 - a * p.opacity) + a * p.fill);
}
