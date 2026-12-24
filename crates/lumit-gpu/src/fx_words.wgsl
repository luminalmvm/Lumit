struct Word {
    at: vec2<f32>,
    anchor: vec2<f32>,
    shrink: vec2<f32>,
    turn: vec2<f32>,
    tint: vec4<f32>,
    bounds: vec4<f32>,
    size: vec2<f32>,
    tinted: u32,
    _pad: u32,
};

struct Frame {
    origin: vec2<f32>,
    size: vec2<f32>,
    threshold: f32,
    invert: u32,
    luminance: u32,
    down: u32,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> words: array<Word>;
@group(0) @binding(2) var region: texture_2d<f32>;
@group(1) @binding(0) var drawing: texture_2d<f32>;

struct Quad {
    @builtin(position) at: vec4<f32>,
    @location(0) @interpolate(flat) word: u32,
};

@vertex
fn word_vs(@builtin(vertex_index) corner: u32, @builtin(instance_index) word: u32) -> Quad {
    let side = vec2<bool>(corner == 1u || corner == 2u || corner == 4u, corner >= 2u && corner != 3u);
    let b = words[word].bounds;
    let at = (select(b.xy, b.zw, side) - frame.origin) / frame.size;
    return Quad(vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), word);
}

fn texel(at: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(drawing, clamp(at, vec2<i32>(0), size - 1), 0);
    return select(vec4<f32>(0.0), c, all(at >= vec2<i32>(0)) && all(at < size));
}

@fragment
fn word_fs(q: Quad) -> @location(0) vec4<f32> {
    let w = words[q.word];
    let d = q.at.xy + frame.origin - w.at;
    let turned = vec2<f32>(d.x * w.turn.x + d.y * w.turn.y, d.y * w.turn.x - d.x * w.turn.y);
    let uv = turned / w.shrink + w.anchor - 0.5;
    if !(all(uv > vec2<f32>(-1.0)) && all(uv < w.size)) {
        return vec4<f32>(0.0);
    }
    let whole = floor(uv);
    let t = uv - whole;
    let at = vec2<i32>(whole);
    let size = vec2<i32>(w.size);
    let a = texel(at, size);
    let b = texel(at + vec2<i32>(1, 0), size);
    let c = texel(at + vec2<i32>(0, 1), size);
    let e = texel(at + vec2<i32>(1, 1), size);
    let upper = a + (b - a) * t.x;
    let lower = c + (e - c) * t.x;
    let s = upper + (lower - upper) * t.y;
    if w.tinted == 1u {
        return vec4<f32>(w.tint.rgb * s.a, s.a);
    }
    if w.tinted == 2u {
        return vec4<f32>(s.rgb * w.tint.rgb, s.a);
    }
    return s;
}

fn measure(at: vec2<i32>) -> f32 {
    let c = textureLoad(region, at, 0);
    return clamp(select(c.a, 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b, frame.luminance != 0u), 0.0, 1.0);
}

fn coverage(v: f32) -> f32 {
    let c = clamp((v - frame.threshold) * 2.0 + 0.5, 0.0, 1.0);
    return select(c, 1.0 - c, frame.invert != 0u);
}

@vertex
fn keep_vs(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(corner & 1u) * 4.0 - 1.0, f32(corner >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn keep_fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(coverage(measure(vec2<i32>(at.xy + frame.origin))));
}

@group(0) @binding(3) var<storage, read> bands: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read_write> reached: array<vec2<u32>>;

fn across(x: u32, y: u32) -> vec2<i32> {
    return vec2<i32>(select(vec2<u32>(x, y), vec2<u32>(y, x), frame.down != 0u));
}

@compute @workgroup_size(64)
fn reach(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(region);
    let span = select(size.x, size.y, frame.down != 0u);
    let tall = select(size.y, size.x, frame.down != 0u);
    if id.x >= span {
        return;
    }
    let band = bands[id.y];
    var hit = vec2<u32>(0xffffffffu, 0u);
    for (var y = u32(max(band.x, 0.0)); y < min(u32(max(ceil(band.y), 0.0)), tall); y++) {
        if coverage(measure(across(id.x, y))) >= 0.5 {
            hit = vec2<u32>(min(hit.x, y), y + 1u);
        }
    }
    reached[id.y * span + id.x] = hit;
}

@compute @workgroup_size(64)
fn middle(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(region);
    let span = select(size.x, size.y, frame.down != 0u);
    let tall = select(size.y, size.x, frame.down != 0u);
    if id.x >= span {
        return;
    }
    let band = bands[id.y];
    let y = min(u32(max((band.x + band.y) * 0.5, 0.0)), tall - 1u);
    reached[id.y * span + id.x] = vec2<u32>(bitcast<u32>(measure(across(id.x, y))), 0u);
}
