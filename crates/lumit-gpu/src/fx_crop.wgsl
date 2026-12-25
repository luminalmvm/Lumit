// Crop: takes the picture away past four edges, each a fraction of the frame
// from its own side, with a soft edge `band` pixels wide. Mirrors
// lumit_core::fx::effects::crop::crop and ::crop_keep op for op (the CPU is
// the oracle).

struct Params {
    edges: vec4<f32>,  // left, top, right, bottom, each 0..1 from its own side
    band: f32,         // the feather's width in raster px, floored above zero
    mix_amt: f32,      // 0..1, blended against the unprocessed input
    radius: f32,
    corners: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(8, 8)
fn crop(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let w = f32(size.x);
    let h = f32(size.y);
    let x = f32(xy.x) + 0.5;
    let y = f32(xy.y) + 0.5;
    let start = vec2<f32>(x, y) - p.edges.xy * vec2<f32>(w, h);
    let end = vec2<f32>(w, h) - p.edges.zw * vec2<f32>(w, h) - vec2<f32>(x, y);
    let edge = min(start, end);
    var inside = min(edge.x, edge.y);
    var band = p.band;
    if (p.radius > 0.0 && p.corners != 0u) {
        let span = start + end;
        let radius = min(p.radius, 0.5 * min(span.x, span.y));
        let corner = select(0u, 1u, start.x > end.x) + select(0u, 2u, start.y > end.y);
        if (radius > 0.0 && (p.corners & (1u << corner)) != 0u && all(edge < vec2<f32>(radius))) {
            inside = radius - length(vec2<f32>(radius) - edge);
        }
        band = max(band, 1.0);
    }
    let keep = clamp(inside / band + 0.5, 0.0, 1.0);
    // `1 − mix·(1 − keep)`, so a kept pixel scales by exactly 1.
    textureStore(dst, xy, o * (1.0 - p.mix_amt * (1.0 - keep)));
}
