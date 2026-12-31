// The mesh pass (mesh.rs): a 3D model's triangles drawn through the comp's
// camera, shaded with its metal-rough materials and the comp's lights. Shaded
// in comp space, where the lights are, so a model and a plane under one light
// take the same light: light_core.wgsl and shadow_core.wgsl are prepended, the
// same maths planes read.
//
// Depth is a constant clip z over clip w, as a run of 3D layers cut by depth
// draws it (composite.rs, CUT_NEAR): nearer is larger, and nothing is far
// enough to be clipped.

// composite.rs's CUT_NEAR, which this has to match.
const CUT_NEAR: f32 = 1e-4;
const PI: f32 = 3.14159265;

override PICTURES: bool = true;
override NORMALS: bool = true;
override PROJECTOR: bool = true;
override GLASS: bool = true;
override COAT: bool = true;
override ENVIRONMENT: bool = true;
override SHADOWS: bool = true;

struct Frame {
    // Comp pixels to clip space, its z left for the vertex to set.
    clip: mat4x4<f32>,
    // xyz = the eye in comp pixels, w = how many lights.
    eye: vec4<f32>,
    // x = 1 when the layer takes no light, y = how a view shades it (0 as it
    // exports, 1 in a studio light, 2 as its normals), z = 1 to tint its
    // faces by which way they face, w = whether it takes shadows: 0 no, 1 yes,
    // 2 only the shadows.
    flags: vec4<f32>,
    wire: vec4<f32>,
    lights: array<Light, 8>,
};

struct Draw {
    // Model space to comp pixels.
    model: mat4x4<f32>,
    // The normals' matrix, its columns. normal0.w = 1 where the matrix
    // mirrors, which turns the faces inside out.
    normal0: vec4<f32>,
    normal1: vec4<f32>,
    normal2: vec4<f32>,
    // Comp pixels as drawn to where the point stood when a camera its colour
    // is projected from was read: another moment under Hold or motion blur.
    rest: mat4x4<f32>,
};

// A texture slot: the 2 by 3 transform of its uvs, which uv set it reads in
// row0.w, and whether it has a picture in row1.w.
struct Slot {
    row0: vec4<f32>,
    row1: vec4<f32>,
};

struct Material {
    base_colour: vec4<f32>,
    // rgb = emission with its strength in it.
    emissive: vec4<f32>,
    // metallic, roughness, normal scale, occlusion strength.
    params: vec4<f32>,
    // x = alpha mode (0 opaque, 1 mask, 2 blend), y = cutoff, z = 1 unlit or
    // -1 for highlights widened where the surface turns fast,
    // w = 1 with an opacity picture.
    mode: vec4<f32>,
    // transmission, IOR, clearcoat, clearcoat roughness.
    extra: vec4<f32>,
    // Base colour, metal-rough, normal, occlusion, emissive.
    slots: array<Slot, 5>,
    // Where a camera its base colour is projected from sees things, and how
    // that lands on the picture (mesh/projector.rs).
    projector: mat4x4<f32>,
    plate: mat3x3<f32>,
    // x = 1 when it projects, y and z its depth's range, z nought for none,
    // w = 1 when it holds.
    projection: vec4<f32>,
    projector_eye: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> draw: Draw;
// Each copy of the model: where it goes, in comp pixels, and its tint.
struct MeshCopy {
    place: mat4x4<f32>,
    tint: vec4<f32>,
};
@group(0) @binding(2) var<storage, read> instances: array<MeshCopy>;
@group(1) @binding(0) var<uniform> mat: Material;
@group(1) @binding(1) var base_tex: texture_2d<f32>;
@group(1) @binding(2) var mr_tex: texture_2d<f32>;
@group(1) @binding(3) var normal_tex: texture_2d<f32>;
@group(1) @binding(4) var occlusion_tex: texture_2d<f32>;
@group(1) @binding(5) var emissive_tex: texture_2d<f32>;
// In a group of their own, as a kept material takes no sampler slot (samplers.rs).
@group(2) @binding(0) var base_samp: sampler;
@group(2) @binding(1) var mr_samp: sampler;
@group(2) @binding(2) var normal_samp: sampler;
@group(2) @binding(3) var occlusion_samp: sampler;
@group(2) @binding(4) var emissive_samp: sampler;
@group(2) @binding(5) var behind_samp: sampler;
// A layer's picture whose brightness is the opacity, on the base colour's uvs.
@group(1) @binding(11) var opacity_tex: texture_2d<f32>;
// The comp's picture under the model's run of 3D layers, for glass to bend.
@group(1) @binding(12) var behind_tex: texture_2d<f32>;
@group(1) @binding(14) var projector_depth: texture_depth_2d;

struct Casters {
    casters_head: vec4<f32>,
};
@group(3) @binding(0) var<uniform> p: Casters;
@group(3) @binding(1) var squares: texture_2d_array<f32>;
@group(3) @binding(2) var square_sampler: sampler;
@group(3) @binding(3) var maps: texture_depth_2d_array;
@group(3) @binding(4) var map_sampler: sampler_comparison;
@group(3) @binding(5) var<uniform> shadow_maps: ShadowMaps;

// The comp's environment (environment_core.wgsl, prepended).
@group(3) @binding(6) var env_irradiance_cube: texture_cube<f32>;
@group(3) @binding(7) var env_specular_cube: texture_cube<f32>;
@group(3) @binding(8) var env_sampler: sampler;
@group(3) @binding(9) var<uniform> environment: Environment;
@group(3) @binding(10) var cloud_maps: texture_2d_array<f32>;
@group(3) @binding(11) var<uniform> cloud_shades: CloudShades;
@group(3) @binding(12) var<storage, read> casters: array<Caster>;
@group(3) @binding(13) var<storage, read> caster_bins: array<u32>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv0: vec2<f32>,
    @location(4) uv1: vec2<f32>,
    @location(5) colour: vec4<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv0: vec2<f32>,
    @location(4) uv1: vec2<f32>,
    @location(5) colour: vec4<f32>,
};

@vertex
fn vs_mesh(v: VertexIn, @builtin(instance_index) slot: u32) -> VsOut {
    let n = mat3x3<f32>(draw.normal0.xyz, draw.normal1.xyz, draw.normal2.xyz);
    let place = instances[slot].place;
    let model = place * draw.model;
    let at = (model * vec4<f32>(v.position, 1.0)).xyz;
    var out: VsOut;
    out.pos = frame.clip * vec4<f32>(at, 1.0);
    out.pos.z = CUT_NEAR;
    out.at = at;
    let normal = (place * vec4<f32>(n * v.normal, 0.0)).xyz;
    let long = length(normal);
    out.normal = select(vec3<f32>(0.0), normal / long, long > 0.0);
    out.tangent = vec4<f32>((model * vec4<f32>(v.tangent.xyz, 0.0)).xyz, v.tangent.w);
    out.uv0 = v.uv0;
    out.uv1 = v.uv1;
    out.colour = v.colour * instances[slot].tint;
    return out;
}

fn slot_uv(s: Slot, in: VsOut) -> vec2<f32> {
    let uv = vec3<f32>(select(in.uv0, in.uv1, s.row0.w > 0.5), 1.0);
    return vec2<f32>(dot(s.row0.xyz, uv), dot(s.row1.xyz, uv));
}

// Where on the picture the camera saw the point `at`, and in z whether it saw
// it: 1 in front of the camera, inside its frame and the picture, and first
// along its ray. Any texel within half a texel either way will do, and the depth
// is a texel's worth easier on a slope, so a pixel the face only partly covers
// isn't lost to what covers the rest, which would ring everything with the wrong
// colour. The depth map is sized so that half a texel reaches past such a pixel.
fn projected(at: vec3<f32>) -> vec3<f32> {
    let still = (draw.rest * vec4<f32>(at, 1.0)).xyz;
    let q = mat.projector * vec4<f32>(still, 1.0);
    let spot = q.xy / max(q.w, 1e-4);
    // Held, the picture stays on the surface. Following, it's read where the
    // point is drawn, or a moving shot's plate would blur twice.
    let r = select(mat.projector * vec4<f32>(at, 1.0), q, mat.projection.w > 0.5);
    let seen_at = r.xy / max(r.w, 1e-4);
    let placed = mat.plate * vec3<f32>(seen_at, 1.0);
    let uv = placed.xy / placed.z;
    let edges = vec4<f32>(seen_at, uv);
    // How far this point's picture is stretched, against how square-on the
    // face is to each: exactly 1 from the camera itself, whatever the face, so
    // only a face the camera barely saw fades to Base colour.
    let to_eye = abs(dot(normalise(cross(dpdx(at), dpdy(at))), normalise(frame.eye.xyz - at)));
    let to_camera = abs(dot(normalise(cross(dpdx(still), dpdy(still))), normalise(mat.projector_eye.xyz - still)));
    let keep = 1.0 - smoothstep(4.0, 10.0, to_eye / max(to_camera, 1e-4));
    let fx = dpdx(spot);
    let fy = dpdy(spot);
    let zx = dpdx(q.z);
    let zy = dpdy(q.z);
    let det = fx.x * fy.y - fx.y * fy.x;
    let slope = vec2<f32>(fy.y * zx - fy.x * zy, fx.x * zy - fx.y * zx) / max(abs(det), 1e-12);
    var seen = r.w > 1e-4 && q.w > 1e-4 && all(edges >= vec4<f32>(0.0)) && all(edges <= vec4<f32>(1.0));
    if (seen && mat.projection.z > 0.0) {
        let texel = 1.0 / vec2<f32>(textureDimensions(projector_depth));
        let easier = 0.5 + dot(abs(slope), texel);
        let here = (q.z - easier - mat.projection.y) / mat.projection.z;
        seen = false;
        for (var i = 0u; i < 4u; i = i + 1u) {
            let side = vec2<f32>(f32(i & 1u), f32(i >> 1u)) - 0.5;
            let at_side = spot + side * texel;
            let near = textureGatherCompare(projector_depth, map_sampler, at_side, here);
            seen = seen || any(near > vec4<f32>(0.5));
        }
    }
    return vec3<f32>(uv, f32(seen) * keep);
}

// What is left of light `l` at `pos` past the shadows in its way, as a 3D
// layer works it out.
fn left_of(pos: vec3<f32>, n: vec3<f32>, l: Light) -> vec3<f32> {
    if (!SHADOWS || frame.flags.w < 0.5 || l.shadow.x <= 0.0) {
        return vec3<f32>(1.0);
    }
    return 1.0 - l.shadow.x * (1.0 - transmitted(pos, l) * mapped(pos, n, l));
}

// Karis' fit of the split-sum lookup, as a scale and bias on f0: how much a
// uniform light round about reflects off a surface this rough, at this angle.
fn env_fit(roughness: f32, nv: f32) -> vec2<f32> {
    let r = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    return vec2<f32>(a * -1.04 + r.z, a * 1.04 + r.w);
}

// GGX with Smith's height-correlated visibility, in the units the diffuse
// term is in, which leaves out the pi.
fn ggx(a2: f32, nh: f32, nl: f32, nv: f32) -> f32 {
    let k = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * k * k);
    let vis = 0.5 / max(nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2), 1e-6);
    return d * vis * PI * nl;
}

fn glint(at: vec3<f32>, r: vec3<f32>, l: Light) -> vec4<f32> {
    let centre = light_centre(l);
    let ex = l.c1.xyz - l.c0.xyz;
    let ey = l.c3.xyz - l.c0.xyz;
    let hx = 0.5 * length(ex);
    let hy = 0.5 * length(ey);
    let ux = normalise(ex);
    let uy = normalise(ey);
    let pn = normalise(cross(ex, ey));
    let facing = dot(r, pn);
    let t = dot(centre - at, pn) / select(facing, 1e-6, abs(facing) < 1e-6);
    var q = at + r * select(max(dot(centre - at, r), 0.0), t, t > 0.0 && abs(facing) >= 1e-6);
    q = q - pn * dot(q - centre, pn);
    let p = centre + ux * clamp(dot(q - centre, ux), -hx, hx) + uy * clamp(dot(q - centre, uy), -hy, hy);
    let d = max(length(p - at), 1e-3);
    return vec4<f32>(normalise(p - at), sqrt(4.0 * hx * hy / PI) / (2.0 * d));
}

fn sheen(g: vec4<f32>, n: vec3<f32>, eye: vec3<f32>, roughness: f32, f0: vec3<f32>, nv: f32) -> vec3<f32> {
    let h = normalise(g.xyz + eye);
    let nl = max(dot(n, g.xyz), 0.0);
    let a = roughness * roughness;
    let wide = min(a + g.w, 1.0);
    let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(eye, h), 0.0), 5.0);
    return ggx(a * a, max(dot(n, h), 0.0), nl, nv) * (a / wide) * (a / wide) * f;
}

fn behind(at: vec3<f32>, eye: vec3<f32>, n: vec3<f32>, ior: f32, roughness: f32) -> vec4<f32> {
    let bent = refract(-eye, n, 1.0 / max(ior, 1.0));
    let far = at + bent * 0.35 * length(frame.eye.xyz - at);
    let clip = frame.clip * vec4<f32>(far, 1.0);
    let uv = vec2<f32>(0.5, -0.5) * clip.xy / max(clip.w, 1e-6) + 0.5;
    let spread = roughness * roughness * 0.12;
    var sum = textureSampleLevel(behind_tex, behind_samp, uv, 0.0);
    if (spread < 1e-4) {
        return sum;
    }
    for (var i = 0u; i < 24u; i = i + 1u) {
        let turn = f32(i) * 2.39996;
        let off = vec2<f32>(cos(turn), sin(turn)) * spread * sqrt((f32(i) + 0.5) / 24.0);
        sum = sum + textureSampleLevel(behind_tex, behind_samp, uv + off, 0.0);
    }
    return sum / 25.0;
}

fn untouched(at: vec3<f32>, eye: vec3<f32>, n: vec3<f32>, own: vec3<f32>, tint: vec3<f32>, alpha: f32, glass: f32) -> vec4<f32> {
    let seen = behind(at, eye, n, mat.extra.y, 0.0);
    return vec4<f32>(own * alpha * (1.0 - glass) + seen.rgb * tint * glass, mix(alpha, seen.a, glass));
}

@fragment
fn fs_mesh(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let c = shade(in, front);
    if (frame.flags.z < 0.5) {
        return c;
    }
    // Fronts blue and backs red, the way the face is wound, shaded by how
    // bright the face is so the tint reads the same on any material.
    let tint = select(vec3<f32>(0.6, 0.02, 0.02), vec3<f32>(0.02, 0.1, 0.7), front != (draw.normal0.w > 0.5));
    let light = dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(tint * (0.35 * c.a + 0.65 * light), c.a);
}

// How much of the light the shadows at `at` leave, each light faded in past the
// edge it turns away at, so a normal map crossing it doesn't stipple the shadow.
fn shadow_dim(at: vec3<f32>, n: vec3<f32>, count: u32) -> vec3<f32> {
    var dim = vec3<f32>(1.0);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let facing = smoothstep(0.0, 0.1, irradiance(at, n, frame.lights[i]));
        dim = dim * mix(vec3<f32>(1.0), left_of(at, n, frame.lights[i]), facing);
    }
    return dim;
}

fn shade(in: VsOut, front: bool) -> vec4<f32> {
    // Every picture and slope read first, while every pixel of the quad is
    // still running.
    let base_uv = slot_uv(mat.slots[0], in);
    let normal_uv = slot_uv(mat.slots[2], in);
    // Projected, the colour is the picture wherever the camera saw this point
    // and its Base colour everywhere else.
    let projecting = PROJECTOR && mat.projection.x > 0.5;
    var seen = vec3<f32>(base_uv, 0.0);
    if (projecting) {
        seen = projected(in.at);
    }
    var read = vec4<f32>(1.0);
    var mr = vec4<f32>(1.0);
    var occlusion = 1.0;
    var glow = vec3<f32>(1.0);
    var shown = vec3<f32>(1.0);
    if (PICTURES) {
        read = textureSample(base_tex, base_samp, seen.xy);
        mr = textureSample(mr_tex, mr_samp, slot_uv(mat.slots[1], in));
        occlusion = textureSample(occlusion_tex, occlusion_samp, slot_uv(mat.slots[3], in)).r;
        glow = textureSample(emissive_tex, emissive_samp, slot_uv(mat.slots[4], in)).rgb;
        shown = textureSample(opacity_tex, base_samp, seen.xy).rgb;
        if (!projecting && mat.slots[0].row1.w > 1.5 && mat.mode.x > 0.5) {
            read = vec4<f32>(read.rgb / max(read.a, 1e-4), read.a);
        }
    }
    var base = mat.base_colour * in.colour * read;
    // `seen.z` is how much of the picture a point keeps. All of it is shaded as
    // the picture alone, some of it fades from the surface as it's lit.
    let plate = seen.z >= 1.0;
    let fading = seen.z > 0.0 && !plate;
    let own = mat.base_colour * in.colour;
    let whole = read.rgb + own.rgb * (1.0 - read.a);
    if (projecting) {
        base = vec4<f32>(mix(own.rgb, whole, seen.z), own.a);
    }
    var mapped = vec3<f32>(1.0);
    if (NORMALS) {
        mapped = textureSample(normal_tex, normal_samp, normal_uv).xyz;
    }
    // A layer's normals come as light, so back to how a normal map stores them.
    if (mat.slots[2].row1.w > 1.5) {
        mapped = select(1.055 * pow(mapped, vec3<f32>(1.0 / 2.4)) - 0.055, mapped * 12.92, mapped <= vec3<f32>(0.0031308));
    }
    mapped = mapped * 2.0 - 1.0;
    let dx = dpdx(in.at);
    let dy = dpdy(in.at);
    let uv_dx = dpdx(normal_uv);
    let uv_dy = dpdy(normal_uv);
    let turn = fwidth(in.normal);

    var alpha = base.a;
    if (mat.mode.w > 0.5) {
        alpha = alpha * clamp(dot(shown, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    }
    let mode = u32(mat.mode.x + 0.5);
    if (mode == 1u) {
        if (alpha < mat.mode.y) {
            discard;
        }
        alpha = 1.0;
    } else if (mode == 0u) {
        alpha = 1.0;
    } else if (alpha <= 0.0 && mat.mode.y < 0.0) {
        discard;
    }
    let emissive = mat.emissive.rgb * glow;
    let look = u32(frame.flags.y + 0.5);
    let count = min(u32(frame.eye.w), 8u);
    let accepts = u32(frame.flags.w + 0.5);
    let surround = ENVIRONMENT && environment.colour.w > 0.5;
    let eye = normalise(frame.eye.xyz - in.at);
    // How much it lets through. It bends the picture behind only as it
    // exports, since the other looks draw none, and a model showing only its
    // shadows has no surface to bend it.
    let clear = mat.extra.x * (1.0 - clamp(mat.params.x * mr.b, 0.0, 1.0));
    let glass = select(0.0, clear, GLASS && look == 0u && accepts != 2u);
    // Glass covers as much as what it shows does.
    let surface = mix(alpha, 1.0, glass);
    if (look == 0u && (mat.mode.z > 0.5 || (count == 0u && !surround))) {
        if (accepts == 2u && !plate) {
            return untouched(in.at, eye, normalise(in.normal), whole + emissive, whole, alpha, glass) * seen.z;
        }
        return untouched(in.at, eye, normalise(in.normal), base.rgb + emissive, base.rgb, alpha, glass);
    }

    // A mesh with no normals is shaded flat, facing the eye.
    var n = normalise(in.normal);
    if (all(n == vec3<f32>(0.0))) {
        n = normalise(cross(dx, dy));
        n = select(n, -n, dot(n, eye) < 0.0);
    } else if (front == (draw.normal0.w > 0.5)) {
        n = -n;
    }
    if (NORMALS && mat.slots[2].row1.w > 0.5) {
        // Its tangents, or with none the way its uvs run across the screen.
        var t = in.tangent.xyz;
        var w = in.tangent.w;
        if (w == 0.0) {
            let det = uv_dx.x * uv_dy.y - uv_dy.x * uv_dx.y;
            t = select(vec3<f32>(0.0), (uv_dy.y * dx - uv_dx.y * dy) / det, abs(det) > 1e-12);
            w = 1.0;
        }
        t = normalise(t - n * dot(n, t));
        if (any(t != vec3<f32>(0.0))) {
            // A mirrored layer reverses the cross product, so it's put back.
            let flip = select(1.0, -1.0, draw.normal0.w > 0.5);
            let b = cross(n, t) * select(1.0, -1.0, w < 0.0) * flip;
            let s = mat.params.z;
            n = normalise(t * mapped.x * s + b * mapped.y * s + n * mapped.z);
        }
    }
    if (look == 0u && (frame.flags.x > 0.5 || accepts == 2u || plate)) {
        // Unlit, or showing only its shadows, so only the shadows touch it. A
        // projected picture has its light in it already, and shadows on it are
        // how something new sits in the shot.
        let dim = shadow_dim(in.at, n, count);
        if (accepts == 2u && !plate) {
            // Just the shadow, in the colour a caster lets through.
            let lo = clamp(min(dim.x, min(dim.y, dim.z)), 0.0, 1.0);
            let shadow = vec4<f32>((dim - lo) * alpha, (1.0 - lo) * alpha);
            return mix(shadow, untouched(in.at, eye, n, (whole + emissive) * dim, whole, alpha, glass), seen.z);
        }
        return untouched(in.at, eye, n, (base.rgb + emissive) * dim, base.rgb, alpha, glass);
    }

    if (look == 2u) {
        // x right, y up and z towards the comp's own camera, as colour.
        let c = vec3<f32>(n.x, -n.y, -n.z) * 0.5 + 0.5;
        return vec4<f32>(pow(c, vec3<f32>(2.2)) * alpha, alpha);
    }

    let metallic = clamp(mat.params.x * mr.b, 0.0, 1.0);
    var roughness = clamp(mat.params.y * mr.g, 0.045, 1.0);
    if (mat.mode.z < -0.5) {
        // As rough as the turn across this pixel spreads the light anyway.
        let a = roughness * roughness;
        roughness = pow(a * a + min(0.125 * dot(turn, turn), 0.18), 0.25);
    }
    let ao = 1.0 + mat.params.w * (occlusion - 1.0);
    let albedo = select(base.rgb, own.rgb, fading && look == 0u);
    if (look == 1u) {
        // The studio light: a key from over the eye's shoulder and a sky
        // that's brighter overhead, whatever lights the comp has.
        let key = normalise(eye + vec3<f32>(-0.4, -0.7, 0.0));
        let sky = mix(0.15, 0.45, 0.5 - 0.5 * n.y);
        let h = normalise(key + eye);
        let shine = pow(max(dot(n, h), 0.0), mix(80.0, 6.0, roughness)) * mix(0.3, 0.03, roughness);
        // Glass keeps a film of its colour and its highlight, and lets the
        // rest through without bending it, as a view has no picture to bend.
        let film = alpha * (1.0 - 0.8 * clear);
        let matte = albedo * (sky + 0.55 * max(dot(n, key), 0.0)) * ao;
        return vec4<f32>(matte * film + (shine + emissive) * alpha, film);
    }
    let diffuse_colour = albedo * (1.0 - metallic);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let a2 = roughness * roughness * roughness * roughness;
    let nv = max(dot(n, eye), 1e-4);
    // A clear varnish over the rest: a second highlight, and what it
    // reflects is light the layer under it doesn't get.
    let coat = select(0.0, clamp(mat.extra.z, 0.0, 1.0), COAT);
    let coat_rough = clamp(mat.extra.w, 0.045, 1.0);
    let coat_a2 = coat_rough * coat_rough * coat_rough * coat_rough;
    var ambient = vec3<f32>(0.0);
    var diffuse = vec3<f32>(0.0);
    var specular = vec3<f32>(0.0);
    var coat_specular = vec3<f32>(0.0);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let l = frame.lights[i];
        if (u32(l.flags.x + 0.5) == 3u) {
            ambient = ambient + l.colour.rgb;
            continue;
        }
        // The planes' own diffuse term: an area light's whole rectangle,
        // every other light from its middle.
        let e = irradiance(in.at, n, l);
        if (e <= 0.0) {
            continue;
        }
        // An area light's highlight comes from its point nearest the reflection, widened by its size.
        var to_light = vec3<f32>(0.0);
        let strength = arrival(in.at, l, &to_light);
        let ld = normalise(to_light);
        let h = normalise(ld + eye);
        let nl = max(dot(n, ld), 0.0);
        let nh = max(dot(n, h), 0.0);
        let schlick = pow(1.0 - max(dot(eye, h), 0.0), 5.0);
        let f = f0 + (1.0 - f0) * schlick;
        let left = left_of(in.at, n, l) * l.colour.rgb;
        diffuse = diffuse + (1.0 - f) * e * left;
        if (AREA && u32(l.flags.x + 0.5) == 1u) {
            let g = glint(in.at, reflect(-eye, n), l);
            let shine = rect_form_factor(in.at, normalise(light_centre(l) - in.at), l) * strength;
            specular = specular + sheen(g, n, eye, roughness, f0, nv) * shine * left;
            if (coat > 0.0) {
                coat_specular = coat_specular + sheen(g, n, eye, coat_rough, vec3<f32>(0.04), nv) * coat * shine * left;
            }
            continue;
        }
        specular = specular + ggx(a2, nh, nl, nv) * f * strength * left;
        if (coat > 0.0) {
            let fc = 0.04 + 0.96 * schlick;
            coat_specular = coat_specular + ggx(coat_a2, nh, nl, nv) * fc * coat * strength * left;
        }
    }
    // A uniform ambient reflects too, or metal would stay black under it.
    let ab = env_fit(roughness, nv);
    let env = f0 * ab.x + ab.y;
    // Glass has no matte colour of its own, as that light goes through it.
    let lit = diffuse_colour * (1.0 - glass);
    var rgb = (lit + env) * ambient * ao + lit * diffuse + specular;
    let r = reflect(-eye, n);
    if (surround) {
        // The environment's split sum: what a matte surface takes from every
        // way, and the reflection at this roughness, both darkened by the
        // model's own occlusion.
        let irradiance = env_irradiance(env_irradiance_cube, env_sampler, environment, n);
        let radiance = env_radiance(env_specular_cube, env_sampler, environment, r, roughness);
        // Then the light many bounces between the microfacets keep
        // (Fdez-Aguera, as Bevy has it).
        let fr = max(vec3<f32>(1.0 - roughness), f0) - f0;
        let ks = f0 + fr * pow(1.0 - nv, 5.0);
        let fss_ess = ks * ab.x + ab.y;
        let ems = 1.0 - (ab.x + ab.y);
        let favg = f0 + (1.0 - f0) / 21.0;
        let fms_ems = fss_ess * favg / (1.0 - ems * favg) * ems;
        let kd = lit * (1.0 - (fss_ess + fms_ems));
        rgb = rgb + ((fms_ems + kd) * irradiance + fss_ess * radiance) * ao;
    }
    if (coat > 0.0) {
        let fit = env_fit(coat_rough, nv);
        let coat_env = 0.04 * fit.x + fit.y;
        var about = ambient;
        if (surround) {
            about = about + env_radiance(env_specular_cube, env_sampler, environment, r, coat_rough);
        }
        rgb = rgb * (1.0 - coat * coat_env) + about * coat_env * coat + coat_specular;
    }
    var out = vec4<f32>((rgb + emissive) * surface, alpha);
    // What glass lets through is tinted by its colour, less what it reflects,
    // and over nothing only its reflections cover.
    if (glass > 0.0) {
        let behind_it = behind(in.at, eye, n, mat.extra.y, roughness);
        let reflects = max(env.r, max(env.g, env.b));
        out = vec4<f32>(out.rgb + behind_it.rgb * albedo * glass * (1.0 - env), mix(alpha, max(behind_it.a, reflects), glass));
    }
    if (fading) {
        let dim = shadow_dim(in.at, n, count);
        out = mix(out, untouched(in.at, eye, n, (whole + emissive) * dim, whole, alpha, glass), seen.z);
    }
    return out;
}

// A view's lines along the model's edges, a hair nearer than the faces so
// the faces under them never hide them.
@vertex
fn vs_wire(v: VertexIn, @builtin(instance_index) slot: u32) -> @builtin(position) vec4<f32> {
    var pos = frame.clip * instances[slot].place * draw.model * vec4<f32>(v.position, 1.0);
    pos.z = CUT_NEAR * 1.002;
    return pos;
}

@fragment
fn fs_wire() -> @location(0) vec4<f32> {
    return frame.wire;
}

// The model's depth, as one over clip w at each pixel, its nearest sample's
// where the samples differ, and nought where it has none.
@group(0) @binding(2) var depth_one: texture_depth_2d;
@group(0) @binding(3) var depth_many: texture_depth_multisampled_2d;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(xy * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_depth_one(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(depth_one, vec2<i32>(pos.xy), 0) / CUT_NEAR);
}

@fragment
fn fs_depth_many(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var d = 0.0;
    for (var s: u32 = 0u; s < textureNumSamples(depth_many); s = s + 1u) {
        d = max(d, textureLoad(depth_many, vec2<i32>(pos.xy), i32(s)));
    }
    return vec4<f32>(d / CUT_NEAR);
}

// A picture's next level down: each pixel sits where four of the level
// above meet, so one linear read is their average.
@group(0) @binding(4) var down_from: texture_2d<f32>;
@group(0) @binding(5) var down_samp: sampler;

@fragment
fn fs_down(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(down_from));
    return textureSampleLevel(down_from, down_samp, pos.xy * 2.0 / size, 0.0);
}

@fragment
fn fs_add(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(down_from, vec2<i32>(pos.xy), 0);
}

// A shadow map's view (mesh/shadow.rs): frame.clip is comp pixels to the
// view, xy where on the map times w, z the depth in comp pixels, and
// frame.eye.xy the nearest depth kept and how far past it the farthest is.
// Kept in at.x on the way.
@vertex
fn vs_shadow(v: VertexIn) -> VsOut {
    let c = frame.clip * (draw.model * vec4<f32>(v.position, 1.0));
    var out: VsOut;
    out.pos = vec4<f32>(2.0 * c.x - c.w, c.w - 2.0 * c.y, 0.5 * c.w, c.w);
    out.at = vec3<f32>(c.z, 0.0, 0.0);
    out.uv0 = v.uv0;
    out.uv1 = v.uv1;
    out.colour = v.colour;
    return out;
}

// Where a part is cut out by its Mask, or mostly see-through when it blends,
// it casts nothing.
@fragment
fn fs_shadow(in: VsOut) -> @builtin(frag_depth) f32 {
    let mode = u32(mat.mode.x + 0.5);
    if (mode != 0u) {
        let a = (mat.base_colour * in.colour
            * textureSample(base_tex, base_samp, slot_uv(mat.slots[0], in))).a;
        if (a < select(0.5, mat.mode.y, mode == 1u)) {
            discard;
        }
    }
    return clamp((in.at.x - frame.eye.x) / frame.eye.y, 0.0, 1.0);
}
