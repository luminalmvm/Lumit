// Four point warp: pins the layer's four corners to four points and can bow
// each edge in or out, as Cavalry's Four Point Warp. The defaults match a
// 1920 x 1080 layer, so it starts with no change. Each pixel is traced back
// to the picture with Newton's method.

struct Params {
    /// @point @default(0, 0) Top left
    top_left: vec2<f32>,
    /// @point @default(1920, 0) Top right
    top_right: vec2<f32>,
    /// @point @default(1920, 1080) Bottom right
    bottom_right: vec2<f32>,
    /// @point @default(0, 1080) Bottom left
    bottom_left: vec2<f32>,
    /// @slider(-1000, 1000) @default(0) @unit(px) Curve top
    curve_top: f32,
    /// @slider(-1000, 1000) @default(0) @unit(px) Curve right
    curve_right: f32,
    /// @slider(-1000, 1000) @default(0) @unit(px) Curve bottom
    curve_bottom: f32,
    /// @slider(-1000, 1000) @default(0) @unit(px) Curve left
    curve_left: f32,
};

// The outward side of the edge from a to b, for corners going clockwise.
fn fw_out(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let e = b - a;
    return normalize(vec2<f32>(e.y, -e.x) + vec2<f32>(1e-6));
}

fn fw_bows() -> mat4x2<f32> {
    return mat4x2<f32>(
        4.0 * p.curve_top * fw_out(p.top_left, p.top_right),
        4.0 * p.curve_right * fw_out(p.top_right, p.bottom_right),
        4.0 * p.curve_bottom * fw_out(p.bottom_right, p.bottom_left),
        4.0 * p.curve_left * fw_out(p.bottom_left, p.top_left));
}

// Where (u, v) lands, with its edges bowed, and how that moves with u and v.
fn fw_map(t: vec2<f32>, bow: mat4x2<f32>, bent: bool) -> mat3x2<f32> {
    let u = t.x;
    let v = t.y;
    let uu = u * (1.0 - u);
    let vv = v * (1.0 - v);
    let top = p.top_right - p.top_left;
    let left = p.bottom_left - p.top_left;
    let skew = p.bottom_right - p.top_right - left;
    if (!bent) {
        return mat3x2<f32>(p.top_left + u * top + v * (left + u * skew), top + v * skew, left + u * skew);
    }
    let q = (1.0 - v) * ((1.0 - u) * p.top_left + u * p.top_right)
        + v * ((1.0 - u) * p.bottom_left + u * p.bottom_right)
        + bow * vec4<f32>(uu * (1.0 - v), vv * u, uu * v, vv * (1.0 - u));
    let qu = (1.0 - v) * (p.top_right - p.top_left) + v * (p.bottom_right - p.bottom_left)
        + bow * vec4<f32>((1.0 - 2.0 * u) * (1.0 - v), vv, (1.0 - 2.0 * u) * v, -vv);
    let qv = (1.0 - u) * (p.bottom_left - p.top_left) + u * (p.bottom_right - p.top_right)
        + bow * vec4<f32>(-uu, (1.0 - 2.0 * v) * u, uu, (1.0 - 2.0 * v) * (1.0 - u));
    return mat3x2<f32>(q, qu, qv);
}

fn fw_read(at: vec2<f32>, right: vec2<f32>, down: vec2<f32>) -> vec4<f32> {
    let wide = vec2<f32>(length(right * lumit_size()), length(down * lumit_size()));
    let n = vec2<i32>(clamp(ceil(wide - 0.2), vec2<f32>(1.0), vec2<f32>(8.0)));
    if (n.x * n.y == 1) {
        return lumit_sample(at);
    }
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < n.y; y += 1) {
        for (var x = 0; x < n.x; x += 1) {
            let off = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(n) - 0.5;
            sum += lumit_sample(at + right * off.x + down * off.y);
        }
    }
    return sum / f32(n.x * n.y);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let target_px = lumit_px(uv);
    let bent = any(vec4<f32>(p.curve_top, p.curve_right, p.curve_bottom, p.curve_left) != vec4<f32>(0.0));
    var bow = mat4x2<f32>();
    if (bent) {
        bow = fw_bows();
    }
    var t = vec2<f32>(0.5);
    for (var i = 0; i < 16; i += 1) {
        let m = fw_map(t, bow, bent);
        let f = m[0] - target_px;
        let det = m[1].x * m[2].y - m[2].x * m[1].y;
        if (abs(det) < 1e-6) {
            break;
        }
        let step = vec2<f32>(m[2].y * f.x - m[2].x * f.y, -m[1].y * f.x + m[1].x * f.y) / det;
        t = clamp(t - step, vec2<f32>(-0.5), vec2<f32>(1.5));
        if (dot(f, f) < 1e-3) {
            break;
        }
    }
    let m = fw_map(t, bow, bent);
    let det = m[1].x * m[2].y - m[2].x * m[1].y;
    // Not far past the sides, where a fold would leave specks.
    let past = abs(t - clamp(t, vec2<f32>(0.0), vec2<f32>(1.0))) * lumit_size();
    if (length(m[0] - target_px) > 0.5 || abs(det) < 1e-6 || max(past.x, past.y) > 4.0) {
        return vec4<f32>(0.0);
    }
    let inside = min(t, 1.0 - t) * abs(det) / vec2<f32>(length(m[2]), length(m[1])) * lumit.comp_scale;
    let edge = clamp(inside + 0.505, vec2<f32>(0.0), vec2<f32>(1.0));
    if (edge.x * edge.y <= 0.0) {
        return vec4<f32>(0.0);
    }
    let to_px = 1.0 / (det * max(lumit.comp_scale, 1e-6));
    let right = vec2<f32>(m[2].y, -m[1].y) * to_px;
    let down = vec2<f32>(-m[2].x, m[1].x) * to_px;
    return fw_read(t, right, down) * edge.x * edge.y;
}
