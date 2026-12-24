// Lighting: long shadows and a light, as Cavalry's Lighting Filter. Every
// clear pixel looks towards the light for something opaque in the way; if it
// finds it, it is in shadow. The layer's own pixels are brightened by the
// light, more the closer they are to it.
//
// The shadow can only fall inside the layer's picture, so use it on a layer
// as big as the comp (a precomp, or a full-size shape layer).

struct Params {
    /// @choice("Point", "Directional") @default("Point") Light
    light: u32,
    /// @point @default(400, 200) Light position
    light_position: vec2<f32>,
    /// @dial @default(45) Angle
    angle: f32,
    /// @slider(0, 2000) @default(400) @unit(px) Length
    length: f32,
    /// @bounded(0, 100) @default(50) Fade
    fade: f32,
    /// @default(0, 0, 0, 0.6) Shadow colour
    shadow_colour: vec4<f32>,
    /// @default(1, 0.95, 0.85, 1) Light colour
    light_colour: vec4<f32>,
    /// @slider(0, 400) @default(50) Light intensity
    light_intensity: f32,
    /// @slider(0, 4000) @default(1200) @unit(px) Light radius
    light_radius: f32,
};

const LI_STEPS: i32 = 640;

fn li_alpha(at: vec2<i32>) -> f32 {
    return textureLoad(src, clamp(at, vec2<i32>(0), vec2<i32>(textureDimensions(src)) - 1), 0).a;
}

fn li_texel(t: texture_2d<f32>, uv: vec2<f32>) -> vec2<i32> {
    let at = (uv * lumit_size() + vec2<f32>(lumit.roi_offset)) / lumit_raster();
    return vec2<i32>(floor(at * vec2<f32>(textureDimensions(t))));
}

// The most opaque pixel in squares of 4; `blocks` has them of 16 and of 64.
fn squares(uv: vec2<f32>) -> vec4<f32> {
    let at = vec2<i32>(floor((uv * lumit_size() + vec2<f32>(lumit.roi_offset)) * 0.25));
    var most = 0.0;
    for (var y = 0; y <= 5; y += 1) {
        for (var x = 0; x <= 5; x += 1) {
            most = max(most, li_alpha(at * 4 + vec2<i32>(x, y)));
        }
    }
    return vec4<f32>(most, 0.0, 0.0, 1.0);
}

fn li_most(at: vec2<i32>, n: i32) -> f32 {
    let last = vec2<i32>(textureDimensions(pass_squares)) - 1;
    if (any(at > last)) {
        return 0.0;
    }
    var most = 0.0;
    for (var y = 0; y < n; y += 1) {
        for (var x = 0; x < n; x += 1) {
            most = max(most, textureLoad(pass_squares, min(at + vec2<i32>(x, y), last), 0).r);
        }
    }
    return most;
}

fn blocks(uv: vec2<f32>) -> vec4<f32> {
    let at = li_texel(pass_squares, uv);
    return vec4<f32>(li_most(at * 4, 4), li_most(at * 16, 16), 0.0, 1.0);
}

fn li_leave(at: vec2<f32>, dir: vec2<f32>, n: f32) -> f32 {
    let low = floor(at / n) * n;
    let t = (select(low, low + n, dir > vec2<f32>(0.0)) - at) / dir;
    return max(min(t.x, t.y), 0.0) + 0.02;
}

// The most opaque thing from `start` along `toward`, crossing empty squares.
fn li_block(start: vec2<f32>, toward: vec2<f32>, reach: f32, fade: f32) -> f32 {
    let last = vec2<i32>(textureDimensions(pass_squares)) - 1;
    let low = vec2<f32>(lumit.roi_offset);
    let high = low + lumit_size();
    let dir = select(toward, vec2<f32>(1e-5), abs(toward) < vec2<f32>(1e-5));
    let stride = max(reach / 400.0, 1.0);
    var block = 0.0;
    var s = min(1.0, reach);
    for (var i = 0; i < LI_STEPS; i += 1) {
        let q = start + dir * s;
        let f = 1.0 - fade * s;
        if (f <= block || any(q < low) || any(q > high)) {
            break;
        }
        let at = q - 0.5;
        let base = vec2<i32>(floor(at));
        let square = clamp(base >> vec2<u32>(2u), vec2<i32>(0), last);
        var gap = stride;
        if (textureLoad(pass_blocks, square >> vec2<u32>(4u), 0).g * f <= block) {
            gap = li_leave(at, dir, 64.0);
        } else if (textureLoad(pass_blocks, square >> vec2<u32>(2u), 0).r * f <= block) {
            gap = li_leave(at, dir, 16.0);
        } else if (textureLoad(pass_squares, square, 0).r * f <= block) {
            gap = li_leave(at, dir, 4.0);
        } else {
            let w = fract(at);
            let above = mix(li_alpha(base), li_alpha(base + vec2<i32>(1, 0)), w.x);
            let below = mix(li_alpha(base + vec2<i32>(0, 1)), li_alpha(base + vec2<i32>(1, 1)), w.x);
            block = max(block, mix(above, below, w.y) * f);
        }
        if (s >= reach) {
            break;
        }
        s = min(s + gap, reach);
    }
    return block;
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let here = lumit_sample(uv);
    let px = lumit_px(uv);
    var toward = -vec2<f32>(cos(radians(p.angle)), sin(radians(p.angle)));
    var reach = p.length;
    var dist = 0.0;
    if (p.light == 0u) {
        let v = p.light_position - px;
        dist = length(v);
        toward = v / max(dist, 1e-3);
        reach = min(p.length, dist);
    }
    let room = p.shadow_colour.a * (1.0 - here.a);
    var shadow = 0.0;
    if (room > 0.0 && reach > 0.0) {
        let start = uv * lumit_size() + vec2<f32>(lumit.roi_offset);
        let fade = p.fade / 100.0 / max(p.length * lumit.comp_scale, 1e-3);
        shadow = room * li_block(start, toward, reach * lumit.comp_scale, fade);
    }
    var k = 1.0;
    if (p.light == 0u) {
        k = 1.0 - smoothstep(0.0, max(p.light_radius, 1e-3), dist);
    }
    let lit = here.rgb * (vec3<f32>(1.0) + p.light_colour.rgb * p.light_intensity / 100.0 * k);
    return vec4<f32>(lit + p.shadow_colour.rgb * shadow, here.a + shadow);
}
