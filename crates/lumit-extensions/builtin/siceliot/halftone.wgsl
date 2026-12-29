// Halftone: redraws the picture as a printed screen. Each cell averages the
// picture under it: darker means a bigger mark, and big marks join.

struct Params {
    /// @choice("Dots", "Lines", "Squares") @default("Dots") Shape
    shape: u32,
    /// @slider(2, 200) @default(16) @unit(px) Cell size
    cell_size: f32,
    /// @dial @default(45) Angle
    angle: f32,
    /// @slider(0, 10) @default(1) @unit(px) Softness
    softness: f32,
    /// @toggle @default(0) Keep colours
    keep_colours: u32,
    /// @default(0, 0, 0, 1) Ink
    ink: vec4<f32>,
    /// @default(1, 1, 1, 1) Paper
    paper: vec4<f32>,
    /// @toggle @default(0) Reverse
    reverse: u32,
};

fn ht_turn(v: vec2<f32>, deg: f32) -> vec2<f32> {
    let a = radians(deg);
    return vec2<f32>(v.x * cos(a) - v.y * sin(a), v.x * sin(a) + v.y * cos(a));
}

fn ht_span() -> vec4<f32> {
    let size = max(p.cell_size, 1.0);
    let frame = lumit_px(vec2<f32>(1.0));
    let a = ht_turn(vec2<f32>(frame.x, 0.0), -p.angle) / size;
    let b = ht_turn(vec2<f32>(0.0, frame.y), -p.angle) / size;
    let zero = vec2<f32>(0.0);
    let first = floor(min(a, zero) + min(b, zero)) - 1.0;
    let last = floor(max(a, zero) + max(b, zero)) + 1.0;
    return vec4<f32>(first, last - first + 1.0);
}

fn ht_cell(cell: vec2<f32>, spots: i32) -> vec4<f32> {
    let size = max(p.cell_size, 1.0);
    let scale = lumit.comp_scale;
    let last = lumit_size() - 1.0;
    let first = ht_turn((cell + 0.5 / f32(spots)) * size, p.angle) * scale;
    let across = ht_turn(vec2<f32>(size / f32(spots), 0.0), p.angle) * scale;
    let down = vec2<f32>(-across.y, across.x);
    var sum = vec4<f32>(0.0);
    for (var y = 0; y < spots; y += 1) {
        for (var x = 0; x < spots; x += 1) {
            let at = first + across * f32(x) + down * f32(y);
            sum += lumit_load(vec2<i32>(clamp(floor(at), vec2<f32>(0.0), last)));
        }
    }
    return sum / f32(spots * spots);
}

// The first pass: a small picture with one pixel a cell, its average.
fn cells(uv: vec2<f32>) -> vec4<f32> {
    let table = vec2<f32>(textureDimensions(dst));
    let at = floor((uv * lumit_size() + vec2<f32>(lumit.roi_offset)) * table / lumit_raster());
    let span = ht_span();
    if (any(at >= span.zw)) {
        return vec4<f32>(0.0);
    }
    return ht_cell(span.xy + at, clamp(i32(ceil(max(p.cell_size, 1.0) * lumit.comp_scale)), 1, 8));
}

fn ht_read(cell: vec2<f32>, span: vec4<f32>) -> vec4<f32> {
    if (any(span.zw > vec2<f32>(textureDimensions(pass_cells)))) {
        return ht_cell(cell, 1);
    }
    return textureLoad(pass_cells, vec2<i32>(clamp(cell - span.xy, vec2<f32>(0.0), span.zw - 1.0)), 0);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let here = lumit_load(vec2<i32>(floor(uv * lumit_size()))).a;
    if (here <= 0.0) {
        return vec4<f32>(0.0);
    }
    let size = max(p.cell_size, 1.0);
    let q = ht_turn(lumit_px(uv), -p.angle);
    let cell = floor(q / size);
    let local = q - (cell + 0.5) * size;
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), local >= vec2<f32>(0.0));
    let soft = max(p.softness, 0.5 / max(lumit.comp_scale, 1e-3));
    let reach = size * select(0.5, 0.7072, p.shape == 0u) + soft * 0.5;
    let span = ht_span();
    var ink = vec4<f32>(0.0);
    var cover = 0.0;
    for (var i = 0; i < 4; i += 1) {
        let next = side * vec2<f32>(f32(i & 1), f32(i >> 1));
        let o = abs(local - next * size);
        if ((p.shape == 1u && next.x != 0.0) || o.y > reach || (p.shape != 1u && o.x > reach)) {
            continue;
        }
        let c = ht_read(cell + next, span);
        if (c.a <= 0.0) {
            continue;
        }
        let straight = lumit_unpremult(c);
        var dark = 1.0 - clamp(dot(straight.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        if (p.reverse == 1u) {
            dark = 1.0 - dark;
        }
        // How far inside the mark this pixel is, in pixels: positive inside.
        var inside = 0.0;
        switch p.shape {
            case 1u: {
                inside = dark * size * 0.5 - o.y;
            }
            case 2u: {
                inside = sqrt(dark) * size * 0.5 - max(o.x, o.y);
            }
            default: {
                inside = sqrt(dark) * size * 0.7071 - length(o);
            }
        }
        let k = clamp(inside / soft + 0.5, 0.0, 1.0);
        cover += k;
        ink += select(lumit_premult(p.ink), vec4<f32>(straight.rgb, 1.0), p.keep_colours == 1u) * k;
    }
    let c = mix(lumit_premult(p.paper), ink / max(cover, 1e-6), min(cover, 1.0));
    return c * here;
}
