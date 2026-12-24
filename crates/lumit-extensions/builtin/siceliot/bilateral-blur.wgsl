// Bilateral blur: smooths areas of similar colour and keeps the edges
// between them sharp, as Cavalry's Bilateral Blur Filter. A neighbour counts
// less the more its colour differs, by Tolerance. Drawn across, then down.

struct Params {
    /// @slider(0, 100) @default(8) @unit(px) Radius
    radius: f32,
    /// @bounded(1, 100) @default(20) Tolerance
    tolerance: f32,
};

const BB_TAPS: i32 = 36;

fn bb_line(t: texture_2d<f32>, uv: vec2<f32>, way: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(t)) - vec2<i32>(1);
    let at = vec2<i32>(floor(uv * lumit_size())) + vec2<i32>(lumit.roi_offset);
    let centre = textureLoad(t, clamp(at, vec2<i32>(0), last), 0);
    let reach = max(p.radius, 0.0) * lumit.comp_scale;
    let n = min(i32(ceil(reach)), BB_TAPS);
    if (n < 1) {
        return centre;
    }
    let gap = max(reach / f32(BB_TAPS), 1.0);
    let fall = 3.0 / (reach * reach + 1.0);
    let differ = 1.0 / pow(max(p.tolerance / 100.0, 1e-3), 2.0);
    var sum = centre;
    var total = 1.0;
    for (var i = 1; i <= n; i += 2) {
        let x = round(vec2<f32>(f32(i), f32(i + 1)) * gap);
        let near = way * i32(x.x);
        let next = way * i32(x.y);
        let a = textureLoad(t, clamp(at - near, vec2<i32>(0), last), 0);
        let b = textureLoad(t, clamp(at + near, vec2<i32>(0), last), 0);
        let c = textureLoad(t, clamp(at - next, vec2<i32>(0), last), 0);
        let d = textureLoad(t, clamp(at + next, vec2<i32>(0), last), 0);
        let da = a - centre;
        let db = b - centre;
        let dc = c - centre;
        let dd = d - centre;
        var edge = min(vec2<f32>(reach + 1.0) - x, vec2<f32>(1.0));
        if (i == n) {
            edge.y = 0.0;
        }
        let far = -(fall * x * x).xxyy - differ * vec4<f32>(dot(da, da), dot(db, db), dot(dc, dc), dot(dd, dd));
        let w = exp(far) * edge.xxyy;
        sum += a * w.x + b * w.y + c * w.z + d * w.w;
        total += w.x + w.y + w.z + w.w;
    }
    return sum / total;
}

fn across(uv: vec2<f32>) -> vec4<f32> {
    return bb_line(src, uv, vec2<i32>(1, 0));
}

fn down(uv: vec2<f32>) -> vec4<f32> {
    return bb_line(pass_across, uv, vec2<i32>(0, 1));
}
