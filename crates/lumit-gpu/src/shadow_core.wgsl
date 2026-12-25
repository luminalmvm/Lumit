// How much of a light gets past the 3D layers that cast shadows, shared by
// the lighting pass and the haze. Prepended after light_core.wgsl. Each that
// takes it declares what it reads: `p`, with `casters_head`, then `casters`,
// `caster_bins`, `squares` and `square_sampler`.

// Whether there can be more casters than a mask has room for.
override MANY: bool = true;

const BIN_SIDE: u32 = 32u;
const SHADOW_GAP: f32 = 0.5;
const SHADOW_OPAQUE: f32 = 1e-3;

struct Caster {
    // xyz = the picture's top-left corner, w = Light transmission.
    origin: vec4<f32>,
    // xyz = its full width and height as edges, u.w = its channel, v.w = its last level.
    u: vec4<f32>,
    v: vec4<f32>,
    // Where the picture sits in its square: corner, width and height.
    place: vec4<f32>,
    cell: vec4<f32>,
};

// The square at `at`, its empty edge held beyond it, as the oracle's
// ShadowCaster::sample.
fn square_at(c: Caster, at: vec2<f32>, lod: f32) -> vec4<f32> {
    if (!MANY || (c.u.w < 0.5 && c.cell.w >= 1.0)) {
        return textureSampleLevel(squares, square_sampler, at, u32(c.cell.x + 0.5), lod);
    }
    let level = clamp(lod, 0.0, c.v.w);
    let low = floor(level);
    var s = level_at(c, at, low);
    if (level > low) {
        s = mix(s, level_at(c, at, low + 1.0), level - low);
    }
    if (c.u.w > 0.5) {
        return vec4<f32>(0.0, 0.0, 0.0, dot(s, vec4<f32>(vec4<f32>(c.u.w) == vec4<f32>(1.0, 2.0, 3.0, 4.0))));
    }
    return s;
}

fn level_at(c: Caster, at: vec2<f32>, level: f32) -> vec4<f32> {
    let half = 0.5 * exp2(level - c.v.w);
    let uv = c.cell.yz + clamp(at, vec2<f32>(half), vec2<f32>(1.0 - half)) * c.cell.w;
    return textureSampleLevel(squares, square_sampler, uv, u32(c.cell.x + 0.5), level);
}

fn caster_run(pos: vec3<f32>, l: Light, count: u32) -> vec2<u32> {
    let slot = u32(l.shadow.z + 0.5);
    if (slot == 0u) {
        return vec2<u32>(0u, count);
    }
    let parallel = u32(l.flags.x + 0.5) == 2u;
    let d = select(pos - light_centre(l), l.axis.xyz, parallel);
    let a = abs(d);
    var face = 4u;
    var along = d.z;
    var across = d.xy;
    var at = pos;
    if (a.x >= a.y && a.x >= a.z) {
        face = 0u;
        along = d.x;
        across = d.yz;
        at = pos.yzx;
    } else if (a.y >= a.z) {
        face = 2u;
        along = d.y;
        across = d.xz;
        at = pos.xzy;
    }
    face = face + select(0u, 1u, along < 0.0);
    var q = across / along;
    if (parallel) {
        q = at.xy - q * at.z;
    }
    let head = count + ((slot - 1u) * 6u + face) * 5u;
    let first = caster_bins[head + 4u];
    if (first == 0u) {
        return vec2<u32>(0u);
    }
    let low = vec2<f32>(bitcast<f32>(caster_bins[head]), bitcast<f32>(caster_bins[head + 1u]));
    let per = vec2<f32>(bitcast<f32>(caster_bins[head + 2u]), bitcast<f32>(caster_bins[head + 3u]));
    let bin = floor((q - low) * per);
    if (any(bin < vec2<f32>(0.0)) || any(bin >= vec2<f32>(f32(BIN_SIDE)))) {
        return vec2<u32>(0u);
    }
    let i = first + u32(bin.y) * BIN_SIDE + u32(bin.x);
    return vec2<u32>(caster_bins[i], caster_bins[i + 1u]);
}

// How much of the light gets past the casters to `pos`, per channel, before
// the shadow's darkness, as lumit_core::lighting::transmitted. A few casters
// come as a mask of those that can reach this layer, more in bins round the light.
fn transmitted(pos: vec3<f32>, l: Light) -> vec3<f32> {
    var through = vec3<f32>(1.0);
    let kind = u32(l.flags.x + 0.5);
    if (kind == 3u) {
        return through;
    }
    var dir = light_centre(l) - pos;
    var bounded = true;
    if (kind == 2u) {
        dir = -l.axis.xyz;
        bounded = false;
    }
    let reach = length(dir);
    if (reach < 1e-6) {
        return through;
    }
    let count = u32(p.casters_head.x);
    let own = u32(l.c3.w + 0.5);
    var mask = 0u;
    var run = vec2<u32>(0u);
    if (MANY) {
        run = caster_run(pos, l, count);
    } else {
        mask = u32(l.shadow.z + 0.5);
    }
    loop {
        var i = 0u;
        if (MANY) {
            if (run.x >= run.y) {
                break;
            }
            i = caster_bins[run.x];
            run.x = run.x + 1u;
            if (i + 1u == own) {
                continue;
            }
        } else {
            if (mask == 0u) {
                break;
            }
            i = firstTrailingBit(mask);
            mask = mask & (mask - 1u);
        }
        let c = casters[i];
        let size = p.casters_head.y * c.cell.w;
        let n = cross(c.u.xyz, c.v.xyz);
        let den = dot(dir, n);
        if (abs(den) < 1e-12) {
            continue;
        }
        let t = dot(c.origin.xyz - pos, n) / den;
        if (t * reach <= SHADOW_GAP || (bounded && t >= 1.0)) {
            continue;
        }
        let rel = pos + dir * t - c.origin.xyz;
        let cu = cross(c.v.xyz, n);
        let cv = cross(n, c.u.xyz);
        let du = dot(c.u.xyz, cu);
        let dv = dot(c.v.xyz, cv);
        if (abs(du) < 1e-12 || abs(dv) < 1e-12) {
            continue;
        }
        let uv = vec2<f32>(dot(rel, cu) / du, dot(rel, cv) / dv);
        let at = c.place.xy + uv * c.place.zw;
        // As soft as the caster is far along from here to the light.
        var along = t;
        if (!bounded) {
            along = min(t / max(length(light_centre(l) - pos), 1.0), 1.0);
        }
        let spread = l.shadow.y * along;
        // Stretched the way the caster turns from the light.
        let facing = max(abs(den / (reach * length(n))), 1e-3);
        let ku = dot(dir, c.u.xyz) / (reach * max(length(c.u.xyz), 1e-6) * facing);
        let kv = dot(dir, c.v.xyz) / (reach * max(length(c.v.xyz), 1e-6) * facing);
        let st = min(sqrt(1.0 + vec2<f32>(ku * ku, kv * kv)), vec2<f32>(l.shadow.w));
        let texels = spread * c.place.z * size / max(length(c.u.xyz), 1e-6);
        let edge = texels * st / size;
        if (any(at < -edge) || any(at > 1.0 + edge)) {
            continue;
        }
        var s: vec4<f32>;
        if (texels * max(st.x, st.y) < 0.5) {
            s = square_at(c, at, 0.0);
        } else {
            // Never further apart than a texel of the level read, the level
            // for the radius between the two ways.
            let g = sqrt(st.x * st.y);
            let lod = log2(texels * g);
            let off = min(texels * g, exp2(min(lod, c.v.w))) * 0.5 / (g * size) * st;
            s = 0.25 * (square_at(c, at + vec2<f32>(-off.x, -off.y), lod)
                + square_at(c, at + vec2<f32>(off.x, -off.y), lod)
                + square_at(c, at + vec2<f32>(-off.x, off.y), lod)
                + square_at(c, at + vec2<f32>(off.x, off.y), lod));
        }
        through = through * clamp(1.0 - s.a + c.origin.w * s.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        if (all(through < vec3<f32>(SHADOW_OPAQUE))) {
            break;
        }
    }
    return through;
}

// The models' shadows (mesh/shadow.rs): each light that casts, seen from where
// it shines, keeps how far the nearest model is at every texel of its map.
// Each that reads them declares `shadow_maps`, `maps` and `map_sampler` too.

struct ShadowMap {
    // x = its first view, y = how many (six round a light inside the models),
    // z = a texel's width per comp pixel of the view's w.
    view: vec4<f32>,
    // x = the nearest depth kept, y = how far past that the farthest is.
    range: vec4<f32>,
};

struct ShadowMaps {
    // x = how many lights have maps, y = the maps' side in texels.
    head: vec4<f32>,
    lights: array<ShadowMap, 8>,
    // Comp pixels to a view: xy = where on the map times w, z = depth in comp
    // pixels, w = 1, or the depth for a light that is somewhere.
    views: array<mat4x4<f32>, 48>,
};

const MAP_TAPS: u32 = 16u;
const MAP_MAX_SOFT: f32 = 24.0;
// Past this many texels the soft edge takes twice the taps, so it doesn't band.
const MAP_WIDE: f32 = 8.0;

// How much of light `l` gets past the models to `pos`, 0 to 1. `n` is the
// surface there, which it is read a little off so a model doesn't shade
// itself, nought in the air. A light's Shadow diffusion softens it as it
// does a 3D layer's shadow: wider the farther the model is from `pos`.
fn mapped(pos: vec3<f32>, n: vec3<f32>, l: Light) -> f32 {
    let past = clouded(pos, n, l);
    if (past <= SHADOW_OPAQUE) {
        return past;
    }
    return past * modelled(pos, n, l);
}

fn modelled(pos: vec3<f32>, n: vec3<f32>, l: Light) -> f32 {
    let slot = u32(l.c1.w + 0.5);
    if (slot == 0u || slot > u32(shadow_maps.head.x + 0.5)) {
        return 1.0;
    }
    let m = shadow_maps.lights[slot - 1u];
    var to_light = light_centre(l) - pos;
    if (u32(l.flags.x + 0.5) == 2u) {
        to_light = -l.axis.xyz;
    }
    var view = u32(m.view.x + 0.5);
    if (m.view.y > 1.5) {
        // All round the light: the face the way from it points along most.
        let d = -to_light;
        let a = abs(d);
        if (a.x >= a.y && a.x >= a.z) {
            view = view + select(1u, 0u, d.x > 0.0);
        } else if (a.y >= a.z) {
            view = view + select(3u, 2u, d.y > 0.0);
        } else {
            view = view + select(5u, 4u, d.z > 0.0);
        }
    }
    let seen = shadow_maps.views[min(view, 47u)];
    let w = (seen * vec4<f32>(pos, 1.0)).w;
    if (w <= 0.0) {
        return 1.0;
    }
    let texel = w * m.view.z;
    // A texel and a half off the face that looks at the light.
    let lift = select(-n, n, dot(n, to_light) >= 0.0) * texel * 1.5;
    let q = seen * vec4<f32>(pos + lift, 1.0);
    let uv = q.xy / q.w;
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 1.0;
    }
    let side = shadow_maps.head.y;
    let layer = i32(view);
    let here = q.z - texel;
    // Nothing past the farthest model casts, and an empty texel is there.
    let ref_depth = min((here - m.range.x) / m.range.y, 1.0);
    let soft = l.shadow.y;
    if (soft <= 0.0 || all(n == vec3<f32>(0.0))) {
        return textureSampleCompareLevel(maps, map_sampler, uv, layer, ref_depth);
    }
    // How far the models in the way are, on average, over the widest the
    // soft edge can be.
    let reach = clamp(soft / texel, 1.0, MAP_MAX_SOFT);
    let centre = uv * side;
    var sum: f32 = 0.0;
    var found: f32 = 0.0;
    for (var i: u32 = 0u; i < MAP_TAPS; i = i + 1u) {
        let at = centre + vec2<f32>(f32(i % 4u) - 1.5, f32(i / 4u) - 1.5) * reach / 1.5;
        let xy = clamp(vec2<i32>(at), vec2<i32>(0), vec2<i32>(i32(side) - 1));
        let raw = textureLoad(maps, xy, layer, 0);
        let d = m.range.x + raw * m.range.y;
        if (raw < 1.0 && d < here) {
            sum = sum + d;
            found = found + 1.0;
        }
    }
    if (found == 0.0) {
        return 1.0;
    }
    let blocker = sum / found;
    // As the 3D layers' shadows: the soft edge on the model times how much
    // farther the shadow lands.
    var away = max(blocker, 1.0);
    if (u32(l.flags.x + 0.5) == 2u) {
        away = max(length(light_centre(l) - pos), 1.0);
    }
    let radius = clamp(soft * (here - blocker) / away / texel, 0.5, MAP_MAX_SOFT);
    let taps = select(MAP_TAPS, MAP_TAPS * 2u, radius > MAP_WIDE);
    var lit: f32 = 0.0;
    for (var i: u32 = 0u; i < taps; i = i + 1u) {
        // A sunflower's seeds: even over the disc, no two on one ring.
        let r = sqrt((f32(i) + 0.5) / f32(taps)) * radius / side;
        let a = f32(i) * 2.39996;
        let at = uv + vec2<f32>(cos(a), sin(a)) * r;
        lit = lit + textureSampleCompareLevel(maps, map_sampler, at, layer, ref_depth);
    }
    return lit / f32(taps);
}

struct CloudShade {
    to_deck: array<vec4<f32>, 3>,
    high: vec4<f32>,
};

struct CloudShades {
    across: vec4<f32>,
    down: vec4<f32>,
    sun: vec4<f32>,
    clouds: array<CloudShade, 4>,
};

fn cloud_left(i: i32, uv: vec2<f32>, up: f32) -> f32 {
    let v = textureSampleLevel(cloud_maps, square_sampler, uv, i, 0.0);
    let x = clamp(up, 0.0, 1.0) * 4.0;
    let tau = mix(mix(mix(mix(v.x, v.y, clamp(x, 0.0, 1.0)), v.z, clamp(x - 1.0, 0.0, 1.0)),
        v.w, clamp(x - 2.0, 0.0, 1.0)), 0.0, clamp(x - 3.0, 0.0, 1.0));
    let direct = exp(-0.487 * tau);
    return direct + (1.0 - direct) * 0.6 / (1.0 + 0.11 * tau);
}

fn clouded(pos: vec3<f32>, n: vec3<f32>, l: Light) -> f32 {
    if (l.c2.w < 0.5) {
        return 1.0;
    }
    let q = vec4<f32>(pos, 1.0);
    let uv = vec2<f32>(dot(cloud_shades.across, q), dot(cloud_shades.down, q));
    let side = f32(textureDimensions(cloud_maps).x);
    var through: f32 = 1.0;
    for (var i: u32 = 0u; i < min(u32(cloud_shades.sun.w + 0.5), 4u); i = i + 1u) {
        let c = cloud_shades.clouds[i];
        let a = vec3<f32>(dot(c.to_deck[0], q), dot(c.to_deck[1], q), dot(c.to_deck[2], q));
        let sun = cloud_shades.sun.xyz;
        let b = vec3<f32>(dot(c.to_deck[0].xyz, sun), dot(c.to_deck[1].xyz, sun), dot(c.to_deck[2].xyz, sun));
        let endless = c.high.w > 0.5;
        let safe = select(vec3<f32>(-1.0), vec3<f32>(1.0), b >= vec3<f32>(0.0))
            * max(abs(b), vec3<f32>(1e-6, select(1e-6, 0.02, endless), 1e-6));
        let t0 = -a / safe;
        let t1 = (c.high.xyz - a) / safe;
        let lo = min(t0, t1);
        let hi = max(t0, t1);
        var s = vec2<f32>(lo.y, hi.y);
        if (!endless) {
            s = vec2<f32>(max(s.x, max(lo.x, lo.z)), min(s.y, min(hi.x, hi.z)));
        }
        if (s.y <= max(s.x, 0.0)) {
            continue;
        }
        let up = -s.x / (s.y - s.x);
        let radius = l.shadow.y * max(0.5 * (s.x + s.y), 0.0)
            / max(length(light_centre(l) - pos), 1.0) * length(cloud_shades.across.xyz);
        if (radius * side < 0.5 || all(n == vec3<f32>(0.0))) {
            through = through * cloud_left(i32(i), uv, up);
            continue;
        }
        var lit: f32 = 0.0;
        for (var k: u32 = 0u; k < MAP_TAPS; k = k + 1u) {
            let r = sqrt((f32(k) + 0.5) / f32(MAP_TAPS)) * radius;
            let w = f32(k) * 2.39996;
            lit = lit + cloud_left(i32(i), uv + vec2<f32>(cos(w), sin(w)) * r, up);
        }
        through = through * lit / f32(MAP_TAPS);
    }
    return through;
}
