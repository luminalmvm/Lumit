// Erosion: shrinks the layer's shape (Amount above 0, a choke) or grows it
// (Amount below 0, a spread), as Cavalry's Erosion Filter. Each pixel takes
// the most transparent (or the most opaque) pixel within Amount, across then
// down, so the corners stay square. Past the layer's edges counts as clear.

struct Params {
    /// @slider(-64, 64) @default(8) @unit(px) Amount
    amount: f32,
};

const ER_MAX: f32 = 64.0;

fn er_load(xy: vec2<i32>, first: bool) -> vec4<f32> {
    let size = vec2<i32>(lumit_size());
    if (any(xy < vec2<i32>(0)) || any(xy >= size)) {
        return vec4<f32>(0.0);
    }
    if (first) {
        return lumit_load(xy);
    }
    return textureLoad(pass_rows, xy + vec2<i32>(lumit.roi_offset), 0);
}

fn er_pick(best: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    if (p.amount >= 0.0) {
        return select(best, s, s.a < best.a);
    }
    return select(best, s, s.a > best.a);
}

fn er_line(uv: vec2<f32>, dir: vec2<i32>, first: bool) -> vec4<f32> {
    let xy = vec2<i32>(floor(uv * lumit_size()));
    let reach = clamp(abs(p.amount) * lumit.comp_scale, 0.0, ER_MAX);
    let whole = i32(floor(reach + 1e-3));
    let end = select(1.0, 0.0, p.amount >= 0.0);
    var best = er_load(xy, first);
    for (var i = 1; i <= whole && best.a != end; i += 1) {
        best = er_pick(er_pick(best, er_load(xy - dir * i, first)), er_load(xy + dir * i, first));
    }
    let part = reach - f32(whole);
    if (part > 1e-3 && best.a != end) {
        let i = whole + 1;
        let next = er_pick(er_pick(best, er_load(xy - dir * i, first)), er_load(xy + dir * i, first));
        best = mix(best, next, part);
    }
    return best;
}

fn rows(uv: vec2<f32>) -> vec4<f32> {
    return er_line(uv, vec2<i32>(1, 0), true);
}

fn cols(uv: vec2<f32>) -> vec4<f32> {
    return er_line(uv, vec2<i32>(0, 1), false);
}
