struct Params {
    operation: u32,
    boolean: u32,
    vector: u32,
    amount: f32,
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var other: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var spans: texture_2d<f32>;

fn entry(index: u32) -> vec4<f32> {
    let width = textureDimensions(spans).x;
    return textureLoad(spans, vec2<u32>(index % width, index / width), 0);
}

fn coverage(pos: vec2<u32>) -> f32 {
    let rows = vec4<u32>(entry(pos.y));
    let x = f32(pos.x);
    var sum = 0.0;
    for (var j = 0u; j < 4u; j++) {
        let start = rows[j];
        if start == 0u { continue; }
        var lo = start + 1u;
        let end = lo + u32(entry(start).x);
        var hi = end;
        while hi - lo > 4u {
            let mid = (lo + hi) / 2u;
            if entry(mid).y <= x { lo = mid + 1u; } else { hi = mid; }
        }
        for (var i = lo; i < end; i++) {
            let edge = entry(i).xy;
            if edge.x >= x + 1.0 { break; }
            sum += max(0.0, min(edge.y, x + 1.0) - max(edge.x, x)) * 0.25;
        }
    }
    return clamp(sum, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn clone_deformer(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if any(id.xy >= size) { return; }
    let a = textureLoad(src, id.xy, 0);
    var c = a;
    if p.boolean != 0u {
        let dims = vec2<i32>(textureDimensions(other));
        let at = vec2<i32>(id.xy) - (vec2<i32>(size) - dims) / 2;
        var b = vec4<f32>(0.0);
        if all(at >= vec2<i32>(0)) && all(at < dims) {
            b = textureLoad(other, at, 0);
        }
        switch p.operation {
            case 0u: { c = a + b * (1.0 - a.a); }
            case 1u: { c = a * (1.0 - b.a); }
            case 2u: { c = a * b.a; }
            case 3u: { c = a * (1.0 - b.a) + b * (1.0 - a.a); }
            default: { c = b * (1.0 - a.a); }
        }
    }
    if p.vector != 0u {
        let alpha = coverage(id.xy);
        if c.a > 1e-5 {
            c = vec4<f32>(c.rgb * (alpha / c.a), alpha);
        } else {
            c = vec4<f32>(0.0);
        }
    }
    if p.amount < 1.0 { c = a + (c - a) * p.amount; }
    textureStore(dst, id.xy, c);
}
