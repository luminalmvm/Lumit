// Bend: curls the picture round a circle, as Cavalry's Bend Deformer does
// to a shape, but on pixels. From Centre along Angle, a stretch of Length is
// bent through Bend degrees; what lies past it carries on straight in the new
// direction, and what lies behind Centre is left alone.

struct Params {
    /// @point @default(960, 540) Centre
    centre: vec2<f32>,
    /// @dial @default(0) Angle
    angle: f32,
    /// @slider(-360, 360) @default(90) @unit(deg) Bend
    bend: f32,
    /// @slider(1, 4000) @default(600) @unit(px) Length
    length: f32,
};

// Where the unbent picture had the point that bending put at `l`, in the
// bend's own axes: x along the axis from Centre, y across it.
fn bd_source(l: vec2<f32>, theta: f32, way: vec2<f32>) -> vec2<f32> {
    let len = max(p.length, 1.0);
    if (abs(theta) < 1e-4 || l.x <= 0.0) {
        return l;
    }
    let r = len / theta;
    let c = vec2<f32>(0.0, r);
    let s = sign(r);
    let v = l - c;
    let a = atan2(s * v.x, -s * v.y);
    if (a * s >= 0.0 && abs(a) <= abs(theta)) {
        return vec2<f32>(a * r, r - s * length(v));
    }
    let e = c + r * vec2<f32>(way.y, -way.x);
    let u = dot(l - e, way);
    if (u > 0.0) {
        return vec2<f32>(len + u, dot(l - e, vec2<f32>(-way.y, way.x)));
    }
    return l;
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let a = radians(p.angle);
    let axis = vec2<f32>(cos(a), sin(a));
    let turn = mat2x2<f32>(axis, vec2<f32>(-axis.y, axis.x));
    let back = transpose(turn);
    let theta = radians(p.bend);
    let way = vec2<f32>(cos(theta), sin(theta));
    let l = back * (lumit_px(uv) - p.centre);
    let size = lumit_size() / max(lumit.comp_scale, 1e-6);
    let px = 1.0 / max(lumit.comp_scale, 1e-6);
    let to_right = back[0] * px;
    let to_down = back[1] * px;
    let here = bd_source(l, theta, way);
    let right = bd_source(l + to_right, theta, way) - here;
    let down = bd_source(l + to_down, theta, way) - here;
    let wide = vec2<f32>(length(right), length(down)) * lumit.comp_scale;
    let n = clamp(ceil(wide - 0.2), vec2<f32>(1.0), vec2<f32>(6.0));
    let across_x = turn * right;
    let across_y = turn * down;
    let fall = max(vec2<f32>(length(vec2<f32>(across_x.x, across_y.x)),
        length(vec2<f32>(across_x.y, across_y.y))), vec2<f32>(1e-6));
    var sum = vec4<f32>(0.0);
    for (var y = 0.0; y < n.y; y += 1.0) {
        for (var x = 0.0; x < n.x; x += 1.0) {
            let off = (vec2<f32>(x, y) + 0.5) / n - 0.5;
            let at = p.centre + turn * bd_source(l + to_right * off.x + to_down * off.y, theta, way);
            let edge = clamp(min(at, size - at) / fall * min(n.x, n.y) + 0.505, vec2<f32>(0.0), vec2<f32>(1.0));
            if (edge.x * edge.y > 0.0) {
                sum += lumit_sample(at / size) * edge.x * edge.y;
            }
        }
    }
    return sum / (n.x * n.y);
}
