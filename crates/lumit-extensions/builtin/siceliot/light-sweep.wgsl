// Light sweep: a soft band of light across the layer, as Cavalry's Light
// Sweep Filter. Keyframe Centre to sweep it over. The light only lands where
// the layer draws.

struct Params {
    /// @point @default(960, 540) Centre
    centre: vec2<f32>,
    /// @dial @default(30) Angle
    angle: f32,
    /// @slider(0, 2000) @default(160) @unit(px) Width
    width: f32,
    /// @bounded(0, 100) @default(60) Softness
    softness: f32,
    /// @default(1, 1, 1, 1) Colour
    colour: vec4<f32>,
    /// @slider(0, 400) @default(100) Intensity
    intensity: f32,
    /// @choice("Add", "Screen") @default("Add") Mode
    mode: u32,
};

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let here = lumit_sample(uv);
    let a = radians(p.angle);
    let d = abs(dot(lumit_px(uv) - p.centre, vec2<f32>(cos(a), sin(a))));
    let half = p.width * 0.5;
    let px = 1.0 / max(lumit.comp_scale, 1e-6);
    let inner = clamp(half * (1.0 - p.softness / 100.0), 0.0, max(half - 0.5 * px, 0.0));
    // The band around the line along Angle; under a pixel wide, it fades out.
    let band = (1.0 - smoothstep(inner, max(half + 1e-3, inner + px), d)) * clamp(p.width / px, 0.0, 1.0);
    let light = p.colour.rgb * p.colour.a * band * p.intensity / 100.0 * here.a;
    var rgb = here.rgb + light;
    if (p.mode == 1u) {
        rgb = here.rgb + light - here.rgb * clamp(light, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(rgb, here.a);
}
