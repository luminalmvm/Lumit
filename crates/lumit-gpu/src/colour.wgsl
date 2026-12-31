// The colour pipeline's one shader (docs/impl/gpu-foundation.md §2).
//
// Both passes draw a fullscreen triangle and copy texels; the colour maths
// lives in the TEXTURE FORMATS, which is the whole trick:
//  - linearise pass: source view is Rgba8UnormSrgb, so hardware decodes
//    sRGB → linear on sample; the render target is Rgba16Float, so linear
//    values land in the working format untouched.
//  - display pass: source is the linear Rgba16Float; the render target is
//    Rgba8UnormSrgb, so hardware encodes linear → sRGB on write.
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> VsOut {
    var out: VsOut;
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, 1.0 - (y + 1.0) * 0.5);
    return out;
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> view: ViewParams;

// The two viewer-only controls (docs/07-UI-SPEC.md §2.2, docs/06 §3.3).
// Neither may ever reach an export: every export path passes the neutral value,
// which this shader short-circuits on so a neutral pass is bit-identical to the
// plain copy it used to be.
struct ViewParams {
    /// 2^stops, computed host-side so the Viewer's number and the Exposure
    /// effect's multiply by the identical float. 1.0 is neutral.
    gain: f32,
    /// 0 off, 1 on. A fixed curve, no measurement, no carried state — the
    /// picture at a frame never depends on which frame preceded it.
    tone_map: u32,
    origin: vec2<u32>,
};

/// Rec. 709 luminance, the working space's own primaries (docs/06 §3).
fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

/// Where the shoulder starts. Below this the curve is the identity, exactly —
/// which is the whole promise of the control: on an ordinary composite whose
/// values never pass 1, turning it on changes nothing at all.
const KNEE: f32 = 0.8;

/// Fold everything above the knee into the room left below 1.
///
/// `knee + room * (1 - exp(-(L - knee) / room))` has slope exactly 1 at the
/// knee, so the join is smooth, and approaches 1 without ever reaching it, so
/// no highlight — however bright — clips flat. It is a rolloff, not a grade:
/// scaling RGB by the luminance ratio keeps hue and saturation where the
/// author put them.
fn tone_map_rgb(c: vec3<f32>) -> vec3<f32> {
    let l = luma(c);
    if (l <= KNEE) {
        return c;
    }
    let room = 1.0 - KNEE;
    let mapped = KNEE + room * (1.0 - exp(-(l - KNEE) / room));
    return c * (mapped / l);
}

@fragment
fn fs_copy(in: VsOut) -> @location(0) vec4<f32> {
    return shade(in);
}

@fragment
fn fs_table(in: VsOut) -> @location(0) vec4<f32> {
    return tabled(shade(in));
}

@fragment
fn fs_table_alpha_in(in: VsOut) -> @location(0) vec4<f32> {
    return alpha_in(tabled(shade(in)));
}

fn tabled(s: vec4<f32>) -> vec4<f32> {
    if (SAME_READ) {
        return vec4<f32>(srgb_as_nvidia(s.rgbb).rgb, s.a);
    }
    return s;
}

@fragment
fn fs_snapshot(in: VsOut) -> @location(0) vec4<f32> {
    return textureLoad(src, vec2<u32>(in.pos.xy) + view.origin, 0);
}

fn decoded(s: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(srgb_decode(s.r), srgb_decode(s.g), srgb_decode(s.b), s.a);
}

@fragment
fn fs_decode(in: VsOut) -> @location(0) vec4<f32> {
    return decoded(shade(in));
}

fn alpha_in(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(c.rgb * c.a, c.a);
}

@fragment
fn fs_copy_alpha_in(in: VsOut) -> @location(0) vec4<f32> {
    return alpha_in(shade(in));
}

@fragment
fn fs_decode_alpha_in(in: VsOut) -> @location(0) vec4<f32> {
    return alpha_in(decoded(shade(in)));
}

@fragment
fn fs_ocio_alpha_in(in: VsOut) -> @location(0) vec4<f32> {
    return alpha_in(ocio_straight(in));
}

fn srgb_decode(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

// ---------------------------------------------------------------------------
// The OCIO variants (docs/impl/ocio.md §5.2).
//
// The sampler itself - the shaper, the curve read, the tetrahedral cube read
// and `ocio_apply` - lives in `ocio_sample.wgsl`, which is prepended to this
// file and to the OCIO effects' kernel at pipeline creation, so the Viewer, the
// export and an effect in a stack all read a baked table with one arithmetic.
// This file declares the bindings that sampler reads and the fragment
// entry points around it.
// ---------------------------------------------------------------------------

/// The curve table, `CURVE_WIDTH` samples per row, `p.curve_rows` rows per
/// stage, both stages in one texture.
@group(1) @binding(0) var curve: texture_2d<f32>;
/// The cube, red fastest, so `(x=r, y=g, z=b)` needs no transpose.
@group(1) @binding(1) var cube: texture_3d<f32>;
@group(1) @binding(2) var<uniform> p: OcioParams;


/// The colour transform is not linear, so it has to see the colour the author
/// authored: unpremultiply, transform, put it back — the same discipline the
/// tone map above and every affine grade in the effect set use. An opaque
/// frame, which is every export, takes the cheap branch.
fn ocio_shade(in: VsOut) -> vec4<f32> {
    let s = shade(in);
    if (s.a > 0.0 && s.a != 1.0) {
        return vec4<f32>(ocio_apply(s.rgb / s.a) * s.a, s.a);
    }
    return vec4<f32>(ocio_apply(s.rgb), s.a);
}

fn ocio_straight(in: VsOut) -> vec4<f32> {
    let s = shade(in);
    return vec4<f32>(ocio_apply(s.rgb), s.a);
}

@fragment
fn fs_ocio_in(in: VsOut) -> @location(0) vec4<f32> {
    return ocio_straight(in);
}

/// The eight-bit display variants. The display targets
/// are viewed as plain `Unorm` rather than `UnormSrgb`, because a baked view's
/// output is ALREADY display-encoded — letting the hardware encode it a second
/// time is the pale-washed-out bug ocio.md §5.2 names, and it looks exactly
/// like a subtle grading mistake rather than like a bug.
@fragment
fn fs_ocio(in: VsOut) -> @location(0) vec4<f32> {
    return ocio_shade(in);
}

/// The sixteen-bit display variant. No `srgb_encode` here — the artefact has
/// already encoded — but the same clamp a unorm write applies, so the deep
/// target and the eight-bit one carry the same values.
@fragment
fn fs_ocio16(in: VsOut) -> @location(0) vec4<f32> {
    let s = ocio_shade(in);
    return vec4<f32>(clamp(s.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), s.a);
}

/// The display pass for a SIXTEEN-bit export target.
//
// The trick at the top of this file — let the texture format do the gamma —
// has one gap: there is no sixteen-bit sRGB format for the hardware to encode
// into. So the deep display target is Rgba16Float and this applies the same
// curve the hardware applies on an Rgba8UnormSrgb write, in the one place it
// can be compared against it (`the_deep_display_agrees_with_the_eight_bit_one`
// does exactly that, to within a code). Alpha is not encoded, matching the
// hardware, and the clamp matches what a unorm write does to a value past
// full scale.
@fragment
fn fs_display16(in: VsOut) -> @location(0) vec4<f32> {
    let s = shade(in);
    return vec4<f32>(srgb_encode(s.r), srgb_encode(s.g), srgb_encode(s.b), s.a);
}

/// Linear → sRGB, the IEC 61966-2-1 transfer the hardware writes.
fn srgb_encode(c: f32) -> f32 {
    let v = clamp(c, 0.0, 1.0);
    if (v <= 0.0031308) {
        return v * 12.92;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

fn shade(in: VsOut) -> vec4<f32> {
    let s = textureSample(src, samp, in.uv);
    // The neutral point, bit-exact: the linearise pass and every export take
    // this branch, so they are the copy they always were.
    if (view.gain == 1.0 && view.tone_map == 0u) {
        return s;
    }
    // A scene-linear gain is a scalar, so premultiplied alpha rides through it
    // untouched. The curve is not linear, so it has to see the colour
    // the author authored: unpremultiply, map, put it back.
    var rgb = s.rgb * view.gain;
    if (view.tone_map != 0u && s.a > 0.0) {
        rgb = tone_map_rgb(rgb / s.a) * s.a;
    } else if (view.tone_map != 0u) {
        rgb = tone_map_rgb(rgb);
    }
    return vec4<f32>(rgb, s.a);
}
