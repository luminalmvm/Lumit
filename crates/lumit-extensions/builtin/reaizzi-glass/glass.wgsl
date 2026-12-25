// Reaizzi Glass: refractive glass for Lumit, as an LFX effect.
//
// Put it straight on a text, shape, solid, logo or precomp: the manifest's
// `backdrop` makes Lumit run it over the composite of everything below and
// hand it that layer's own picture as "Shape layer" (its alpha or luma). On an
// adjustment layer the silhouette is the layer picked in "Shape layer"; with
// none, a built-in rounded rectangle or ellipse.
//
// `@enabled_if` greys the rows that do nothing as things stand. Lumit builds
// without it ignore the annotation and leave every row live.
//
// The glass is a height field: 0 on the edge, rising to 1 at Depth inside.
// A built-in shape has an exact distance field, so its height is analytic.
// A layer's silhouette has none, so it is blurred at quarter size and the
// blur, read as 2b - 1, stands in for the distance from the edge.
//
//   down     1/4  the shape's coverage, averaged 4x4
//   blur_h   1/4  horizontal Gaussian: r = Depth (height), g = wide (centre)
//   blur_v   1/4  vertical Gaussian of both
//   below    1/2  the picture below, averaged 2x2, for Frost and the edge
//   frost_h  1/2  horizontal blur of it
//   frost_v  1/2  vertical blur of it
//   shade    1    refraction, dispersion, frost, magnify, light, tint
//
// Every length is a `@unit(px)` row in composition pixels, turned into raster
// pixels by `lumit.comp_scale`, so the glass keeps its size at every
// resolution.

struct Params {
    /// @choice("Shape layer", "Rounded rectangle", "Ellipse") @default("Shape layer") Shape
    shape: u32,
    /// @choice("Alpha", "Luminance", "Inverted alpha", "Inverted luminance") @default("Alpha") @enabled_if(shape = 0) @enabled_if(input) Shape channel
    channel: u32,
    /// @bounded(-50, 150) @default(50) @enabled_if(shape != 0, !input) Centre X (%)
    centre_x: f32,
    /// @bounded(-50, 150) @default(50) @enabled_if(shape != 0, !input) Centre Y (%)
    centre_y: f32,
    /// @slider(0, 4000) @default(800) @unit(px) @enabled_if(shape != 0, !input) Width
    width: f32,
    /// @slider(0, 4000) @default(450) @unit(px) @enabled_if(shape != 0, !input) Height
    height: f32,
    /// @slider(0, 1000) @default(90) @unit(px) @enabled_if(shape != 0, !input) @enabled_if(shape != 2) Corner radius
    corner: f32,
    /// @dial @default(0) @enabled_if(shape != 0, !input) Shape rotation
    rotation: f32,
    /// @slider(0, 100) @default(50) Refraction
    refraction: f32,
    /// @slider(0, 200) @default(30) @unit(px) Depth
    depth: f32,
    /// @slider(0, 100) @default(25) Dispersion
    dispersion: f32,
    /// @toggle @default(false) Wavelength
    wavelength: u32,
    /// @bounded(3, 64) @default(16) @enabled_if(wavelength = 1) Samples
    samples: f32,
    /// @slider(0, 100) @default(0) @unit(px) Frost
    frost: f32,
    /// @slider(-100, 100) @default(0) Splay
    splay: f32,
    /// @slider(-100, 100) @default(0) Magnify
    magnify: f32,
    /// @bounded(0, 100) @default(100) Magnify falloff
    magnify_falloff: f32,
    /// @bounded(0.1, 4) @default(1) Effect scale
    effect_scale: f32,
    /// @toggle @default(true) Edge highlight
    edge: u32,
    /// @slider(0.5, 40) @default(3) @unit(px) @enabled_if(edge = 1) Rim width
    rim_width: f32,
    /// @dial @default(315) Light angle
    light_angle: f32,
    /// @slider(0, 200) @default(60) Light intensity
    light_intensity: f32,
    /// @default(1, 1, 1, 1) Tint
    tint: vec4<f32>,
    /// @bounded(0, 100) @default(0) Tint amount
    tint_amount: f32,
};

const RG_REACH: i32 = 128;
const RG_SPLIT: f32 = 0.8;
const RG_MIRROR: f32 = 0.3;
const RG_RING: i32 = 12;

// The frame in raster pixels: every length below is measured in these.
fn rg_frame() -> vec2<f32> {
    return lumit_size();
}

fn rg_scale() -> f32 {
    return max(p.effect_scale, 0.01) * lumit.comp_scale;
}

fn rg_depth() -> f32 {
    return max(p.depth * rg_scale(), 0.5);
}

fn rg_wide() -> f32 {
    let f = rg_frame();
    return max(rg_depth() * 3.0, 0.12 * min(f.x, f.y));
}

fn rg_frost_radius() -> f32 {
    return p.frost * rg_scale();
}

fn rg_rim() -> f32 {
    return max(p.rim_width * rg_scale(), 0.25);
}

// A layer gives the shape only when one is picked; otherwise the built-in
// rounded rectangle stands in, so the effect always shows glass.
fn rg_uses_layer() -> bool {
    return p.shape == 0u && lumit.input2_on > 0.5;
}

fn rg_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn rg_layer_alpha(uv: vec2<f32>) -> f32 {
    let c = lumit_sample2(uv);
    var a = c.a;
    if (p.channel == 1u || p.channel == 3u) {
        a = rg_luma(c.rgb);
    }
    a = clamp(a, 0.0, 1.0);
    if (p.channel >= 2u) {
        a = 1.0 - a;
    }
    return a;
}

fn rg_centre() -> vec2<f32> {
    return vec2<f32>(p.centre_x, p.centre_y) / 100.0 * rg_frame();
}

// Clockwise on screen (y points down), in degrees.
fn rg_rotate(v: vec2<f32>, deg: f32) -> vec2<f32> {
    let a = radians(deg);
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * v.x - s * v.y, s * v.x + c * v.y);
}

// Signed distance to the built-in shape, negative inside.
fn rg_sdf(px: vec2<f32>) -> f32 {
    let q = rg_rotate(px - rg_centre(), -p.rotation);
    let half = max(vec2<f32>(p.width, p.height) * lumit.comp_scale * 0.5, vec2<f32>(0.5, 0.5));
    if (p.shape == 2u) {
        // Ellipse: a close, cheap approximation of the true distance.
        let k0 = length(q / half);
        let k1 = length(q / (half * half));
        if (k1 < 1e-6) {
            return -min(half.x, half.y);
        }
        return k0 * (k0 - 1.0) / k1;
    }
    let r = clamp(p.corner * lumit.comp_scale, 0.0, min(half.x, half.y));
    let d = abs(q) - (half - vec2<f32>(r, r));
    return length(max(d, vec2<f32>(0.0, 0.0))) + min(max(d.x, d.y), 0.0) - r;
}

fn rg_split_for_16_bits(v: vec2<f32>) -> vec4<f32> {
    let short = unpack2x16float(pack2x16float(v));
    return vec4<f32>(short, v - short);
}

fn rg_joined(c: vec4<f32>) -> vec2<f32> {
    return c.xy + c.zw;
}

// A pass Gaussian-blurred along `dir`. The first and third channels take
// `sigma.x`, the others `sigma.y`, both in texels.
fn rg_blur(t: texture_2d<f32>, uv: vec2<f32>, dir: vec2<i32>, sigma: vec2<f32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(t)) - vec2<i32>(1, 1);
    let at = vec2<i32>(floor(uv * vec2<f32>(textureDimensions(t))));
    let wide = max(sigma, vec2<f32>(0.3));
    let far = 3.0 * max(wide.x, wide.y);
    let stride = max(i32(ceil(far / f32(RG_REACH))), 1);
    let reach = i32(ceil(far / f32(stride)));
    var sum = vec4<f32>(0.0);
    var weight = vec2<f32>(0.0);
    for (var i = -reach; i <= reach; i += 1) {
        let x = f32(i * stride) / wide;
        let w = exp(-0.5 * x * x);
        let c = textureLoad(t, clamp(at + dir * i * stride, vec2<i32>(0, 0), last), 0);
        sum += c * w.xyxy;
        weight += w;
    }
    return sum / weight.xyxy;
}

fn rg_shape_sigma() -> vec2<f32> {
    let texel = rg_frame().x / f32(textureDimensions(pass_down).x);
    return vec2<f32>(rg_depth(), rg_wide()) * 0.5 / texel;
}

fn rg_frost_radius_used() -> f32 {
    return select(min(rg_depth() * 0.35, 0.02 * rg_frame().y), rg_frost_radius(), p.frost > 0.0);
}

fn rg_frost_sigma() -> vec2<f32> {
    let texel = rg_frame().x / f32(textureDimensions(pass_below).x);
    return vec2<f32>(max(rg_frost_radius_used() * 0.5, 0.5) / texel);
}

// How much of the rim band a layer pixel sits in: 1 on the silhouette's edge,
// falling to 0 at Rim width inside. Read off the full-size silhouette, so a
// text's outline is as sharp as a built-in shape's.
fn rg_layer_band(uv: vec2<f32>, rim: f32) -> f32 {
    var inside = 0.0;
    for (var i = 0; i < RG_RING; i += 1) {
        let a = f32(i) * 6.28318531 / f32(RG_RING);
        let off = vec2<f32>(cos(a), sin(a)) * rim / rg_frame();
        inside += rg_layer_alpha(uv + off);
    }
    return clamp(2.0 * (1.0 - inside / f32(RG_RING)), 0.0, 1.0);
}

fn down(uv: vec2<f32>) -> vec4<f32> {
    if (!rg_uses_layer()) {
        return vec4<f32>(0.0);
    }
    let e = 1.0 / rg_frame();
    let a = 0.25 * (rg_layer_alpha(uv - e) + rg_layer_alpha(uv + e)
        + rg_layer_alpha(uv + vec2<f32>(e.x, -e.y)) + rg_layer_alpha(uv + vec2<f32>(-e.x, e.y)));
    return rg_split_for_16_bits(vec2<f32>(a));
}

fn blur_h(uv: vec2<f32>) -> vec4<f32> {
    if (!rg_uses_layer()) {
        return vec4<f32>(0.0);
    }
    return rg_split_for_16_bits(rg_joined(rg_blur(pass_down, uv, vec2<i32>(1, 0), rg_shape_sigma())));
}

fn blur_v(uv: vec2<f32>) -> vec4<f32> {
    if (!rg_uses_layer()) {
        return vec4<f32>(0.0);
    }
    return rg_split_for_16_bits(rg_joined(rg_blur(pass_blur_h, uv, vec2<i32>(0, 1), rg_shape_sigma())));
}

fn below(uv: vec2<f32>) -> vec4<f32> {
    if (p.frost <= 0.0 && p.edge == 0u) {
        return vec4<f32>(0.0);
    }
    return lumit_sample(uv);
}

fn frost_h(uv: vec2<f32>) -> vec4<f32> {
    if (p.frost <= 0.0 && p.edge == 0u) {
        return vec4<f32>(0.0);
    }
    return rg_blur(pass_below, uv, vec2<i32>(1, 0), rg_frost_sigma());
}

fn frost_v(uv: vec2<f32>) -> vec4<f32> {
    if (p.frost <= 0.0 && p.edge == 0u) {
        return vec4<f32>(0.0);
    }
    return rg_blur(pass_frost_h, uv, vec2<i32>(0, 1), rg_frost_sigma());
}

fn rg_read(px: vec2<f32>, blurred: bool) -> vec4<f32> {
    let uv = px / rg_frame();
    if (blurred) {
        return lumit_bilinear(pass_frost_v, uv);
    }
    return lumit_sample(uv);
}

fn rg_split(origin: vec2<f32>, reach: vec2<f32>, spread: f32, blurred: bool) -> vec4<f32> {
    let middle = rg_read(origin + reach, blurred);
    let span = 2.0 * spread * length(reach);
    if (span < 0.2) {
        return middle;
    }
    if (p.wavelength == 0u) {
        let red = rg_read(origin + reach * (1.0 - spread), blurred).r;
        let blue = rg_read(origin + reach * (1.0 + spread), blurred).b;
        return vec4<f32>(red, middle.g, blue, middle.a);
    }
    let grain = select(1.0, max(0.5 * rg_frost_radius_used(), 1.0), blurred);
    let most = clamp(i32(round(p.samples)), 3, 64);
    let count = clamp(i32(ceil(2.0 * span / grain)) + 1, 3, most);
    var sum = vec3<f32>(0.0);
    var weight = vec3<f32>(0.0);
    for (var i = 0; i < count; i += 1) {
        let x = 2.0 * f32(i) / f32(count - 1) - 1.0;
        let w = vec3<f32>(max(-x, 0.0), 1.0 - abs(x), max(x, 0.0));
        sum += rg_read(origin + reach * (1.0 + spread * x), blurred).rgb * w;
        weight += w;
    }
    return vec4<f32>(sum / weight, middle.a);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let here = lumit_load(vec2<i32>(floor(uv * rg_frame())));
    let depth = rg_depth();
    let rim = rg_rim();
    let px = uv * rg_frame();

    var alpha = 0.0;
    var t = 0.0;
    var grad = vec2<f32>(0.0);
    var to_mid = vec2<f32>(0.0);
    var exact_mid = false;
    var band = 0.0;
    if (rg_uses_layer()) {
        alpha = rg_layer_alpha(uv);
        if (alpha <= 0.0) {
            return here;
        }
        let e = 4.0 / rg_frame();
        let h = rg_joined(lumit_read(pass_blur_v, uv));
        let hx1 = rg_joined(lumit_read(pass_blur_v, uv + vec2<f32>(e.x, 0.0)));
        let hx0 = rg_joined(lumit_read(pass_blur_v, uv - vec2<f32>(e.x, 0.0)));
        let hy1 = rg_joined(lumit_read(pass_blur_v, uv + vec2<f32>(0.0, e.y)));
        let hy0 = rg_joined(lumit_read(pass_blur_v, uv - vec2<f32>(0.0, e.y)));
        t = clamp(2.0 * h.r - 1.0, 0.0, 1.0);
        // d(2b - 1) = 2 db, over two steps of 4 px.
        grad = vec2<f32>(hx1.r - hx0.r, hy1.r - hy0.r) / 4.0;
        to_mid = vec2<f32>(hx1.g - hx0.g, hy1.g - hy0.g);
        if (p.edge != 0u && (t < 1.0 || rim > 1.5 * depth)) {
            band = rg_layer_band(uv, rim);
        }
    } else {
        let d = rg_sdf(px);
        alpha = clamp(0.5 - d, 0.0, 1.0);
        if (alpha <= 0.0) {
            return here;
        }
        t = clamp(-d / depth, 0.0, 1.0);
        let k = 0.5;
        let gx = rg_sdf(px + vec2<f32>(k, 0.0)) - rg_sdf(px - vec2<f32>(k, 0.0));
        let gy = rg_sdf(px + vec2<f32>(0.0, k)) - rg_sdf(px - vec2<f32>(0.0, k));
        if (t < 1.0) {
            grad = -vec2<f32>(gx, gy) / (2.0 * k) / depth;
        }
        to_mid = rg_centre() - px;
        exact_mid = true;
        if (p.edge != 0u) {
            band = 1.0 - smoothstep(0.0, rim, max(-d, 0.0));
        }
    }

    // A rounded edge: steepest at the rim, easing to flat at Depth inside.
    let z = 1.0 - (1.0 - t) * (1.0 - t);
    let steep = min(length(grad) * depth, 1.4) * pow(1.0 - t, 1.5);
    var outward = vec2<f32>(0.0);
    if (length(grad) > 1e-6) {
        outward = -normalize(grad);
    }
    var mid_dir = vec2<f32>(0.0);
    if (length(to_mid) > 1e-6) {
        mid_dir = normalize(to_mid);
    }

    // Refraction reads from outside the rim inwards; Splay pushes the
    // distortion away from the middle.
    var bend = outward * steep * (p.refraction / 100.0) * depth * 1.8;
    bend -= mid_dir * (p.splay / 100.0) * depth * 1.5 * (1.0 - z);

    // Magnify: read towards the middle (bulge) or away from it (curve in).
    let weight = mix(1.0, z, clamp(p.magnify_falloff / 100.0, 0.0, 1.0));
    var lens = vec2<f32>(0.0);
    if (exact_mid) {
        lens = to_mid * (p.magnify / 100.0) * 0.5 * weight;
    } else {
        lens = mid_dir * (p.magnify / 100.0) * depth * 2.0 * weight;
    }

    // Dispersion: each colour bends by its own amount, blue the most.
    let spread = clamp(p.dispersion / 100.0, 0.0, 1.0) * RG_SPLIT;
    var glass = rg_split(px + lens, bend, spread, p.frost > 0.0);

    let tilt = steep * 1.7;
    let normal = normalize(vec3<f32>(outward * tilt, 1.0));
    if (p.edge != 0u && steep > 0.01) {
        let away = outward * depth * (1.0 + 1.5 * (1.0 - t));
        let mirrored = 0.5 * rg_split(px, away, spread * RG_MIRROR, true)
            + 0.3 * rg_split(px, away * 2.0, spread * RG_MIRROR, true)
            + 0.2 * rg_split(px, away * 3.2, spread * RG_MIRROR, true);
        let share = 0.55 * (1.0 - normal.z) * (1.0 - normal.z) * 4.0;
        glass = vec4<f32>(mix(glass.rgb * (1.0 - 0.3 * min(steep, 1.0)), mirrored.rgb, min(share, 0.6)), glass.a);
    }

    // Tint multiplies the glass by its colour.
    let ta = clamp(p.tint_amount / 100.0, 0.0, 1.0);
    glass = vec4<f32>(mix(glass.rgb, glass.rgb * p.tint.rgb, ta), glass.a);

    // Light. A soft glow near the edge always; with Edge highlight on, a lit
    // outline, a gleam on the rounded edge and light gathered on the far side.
    let a = radians(p.light_angle);
    let towards = vec2<f32>(sin(a), -cos(a));
    let facing = dot(outward, towards);
    let lit = pow(max(facing, 0.0), 1.5) + 0.4 * pow(max(-facing, 0.0), 2.0);
    let glow = pow(1.0 - z, 3.0) * 0.25;
    var edge_light = 0.0;
    if (p.edge != 0u) {
        let halfway = normalize(vec3<f32>(towards * 0.8, 1.6));
        let gleam = pow(max(dot(normal, halfway), 0.0), 60.0) * smoothstep(0.05, 0.3, steep);
        let gathered = pow(max(-facing, 0.0), 2.0) * smoothstep(0.0, 0.3, t) * (1.0 - smoothstep(0.3, 1.0, t));
        edge_light = 0.7 * gleam + 0.09 * gathered + band * (0.14 + 1.0 * lit);
    }
    let light = (edge_light + 0.5 * glow) * max(p.light_intensity, 0.0) / 100.0;
    glass = vec4<f32>(glass.rgb + vec3<f32>(light), max(glass.a, clamp(light, 0.0, 1.0)));

    return mix(here, glass, alpha);
}
