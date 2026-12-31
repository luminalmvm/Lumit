// Volumetric light (lumit_core::haze, which is the oracle and carries the
// explanation). Compiled after the noise core and fx_lighting.wgsl, whose
// lights, casters and `transmitted` it reads through the same uniform `p`,
// and the models' shadow maps through `mapped`, which the oracle has no
// models for.
//
// haze_march runs at half size: each texel walks its ray from the eye to the
// scene's depth and keeps the light scattered towards the eye and how much of
// what is behind is left. haze_apply lays that over the full-size picture,
// reading the sixteen nearest half-size texels weighted by how close their
// depth is to this pixel's.
//
// The same walk takes up to four boxes of smoke, each a 3D field of density in
// red and heat in green with the light reaching it worked out beforehand
// (smoke_lit). Haze behind a box is dimmed by it. A surface the ray stops at is
// dimmed by what the smoke keeps from each light, which is smoke's shadow.

const SCATTER_PER_PX: f32 = 0.0025;
const EXTINCTION_PER_PX: f32 = 0.000025;
const PARALLEL_SHARE: f32 = 0.02;
const POINT_SHARE: f32 = 0.2;
const FALLOFF_PX: f32 = 100.0;
const MAX_SCATTER: f32 = 0.95;

struct Haze {
    // xyz = the eye, w = the zoom.
    eye: vec4<f32>,
    // The camera's right axis and the comp's width, its axis down the
    // picture and the comp's height.
    right: vec4<f32>,
    up: vec4<f32>,
    // The way it looks, w = raster pixels per comp pixel.
    forward: vec4<f32>,
    // The sphere the lit haze is kept inside: centre, radius.
    sphere: vec4<f32>,
    // x = the clip w the scene depth is counted from, y = how many pixels a
    // texel of the walk covers, z = how many steps a ray takes, w = how many
    // boxes of smoke there are.
    view: vec4<f32>,
    // Per light: Volumetric, Haze density, Forward scatter, Noise, percent.
    look: array<vec4<f32>, 8>,
    // Per light: Noise size and how far the noise has drifted, comp pixels,
    // then Height falloff, percent.
    grain: array<vec4<f32>, 8>,
};

// The scene's depth at full size: clip w less `view.x`.
@group(0) @binding(1) var depth: texture_2d<f32>;
@group(0) @binding(6) var<uniform> h: Haze;
// haze_march's half-size result, read by haze_apply.
@group(0) @binding(7) var scatter: texture_2d<f32>;
@group(0) @binding(22) var embers: texture_2d<f32>;
@group(0) @binding(24) var ahead: texture_2d<f32>;

// As lumit_core::haze::jitter.
fn haze_jitter(x: u32, y: u32) -> f32 {
    return fract(52.982918 * fract(0.06711056 * f32(x) + 0.00583715 * f32(y)));
}

// As lumit_core::haze::extinction.
fn haze_extinction(live: u32) -> f32 {
    var s: f32 = 0.0;
    for (var i: u32 = 0u; i < live; i = i + 1u) {
        let k = h.look[i];
        s = max(s, k.y / 100.0 * EXTINCTION_PER_PX * min(k.x / 100.0, 1.0));
    }
    return s;
}

// As lumit_core::haze::thickness, with the ground through the comp's middle.
fn thickness(pos: vec3<f32>, i: u32) -> f32 {
    let k = h.look[i];
    let q = h.grain[i];
    let above = max(h.up.w * 0.5 - pos.y, 0.0);
    let height = exp2(-q.z / 100.0 * above / FALLOFF_PX);
    if (k.w <= 0.0 || q.x <= 0.0) {
        return height;
    }
    let s = 1.0 / q.x;
    let x = (pos.x + q.y) * s;
    let y = (pos.y - q.y * 0.25) * s;
    let z = (pos.z + q.y * 0.5) * s;
    // No loop. Read from the uniform, as a literal nought lets one
    // compiler fold the `%` the core guards and refuse it.
    let cycle = i32(h.grain[0].w);
    let n = nc_perlin3(0u, 0u, x, y, z, cycle)
        + 0.5 * nc_perlin3(0u, 1u, x * 2.0, y * 2.0, z * 2.0, cycle);
    return height * max(1.0 + k.w / 100.0 * n, 0.0);
}

// One step of lumit_core::haze::march: what every showing light scatters
// towards the eye at step `i`, before the step's length.
fn haze_step(i: u32, jit: f32, t0: f32, dt: f32, d: vec3<f32>, dl: f32, dir: vec3<f32>,
             sigma: f32, live: u32, seen: VolumeSeen) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let t = t0 + (f32(i) + jit) * dt;
    let pos = h.eye.xyz + d * t;
    let left = exp(-sigma * (t - t0) * dl) * past_volumes(t, seen);
    for (var j: u32 = 0u; j < live; j = j + 1u) {
        let k = h.look[j];
        if (k.x <= 0.0) {
            continue;
        }
        let l = p.lights[j];
        var to_light = vec3<f32>(0.0);
        let strength = arrival(pos, l, &to_light);
        if (strength <= 0.0) {
            continue;
        }
        var glow: f32 = 1.0;
        if (u32(l.flags.x + 0.5) == 2u) {
            glow = PARALLEL_SHARE;
        } else {
            if (u32(l.flags.y + 0.5) == 0u) {
                let r = max(l.flags.z, 1.0);
                let far = length(to_light);
                glow = r * r / (r * r + far * far);
            }
            if (l.axis.w < -1.0) {
                glow = glow * glow * POINT_SHARE;
            }
        }
        let g = clamp(k.z / 100.0, -MAX_SCATTER, MAX_SCATTER);
        let cos_t = dot(normalise(to_light), dir);
        let phase = (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * cos_t, 1e-6), 1.5);
        var through = vec3<f32>(1.0);
        if (l.shadow.x > 0.0) {
            let past = transmitted(pos, l) * mapped(pos, vec3<f32>(0.0), l);
            through = 1.0 - l.shadow.x * (1.0 - past);
        }
        let amount = left * k.x / 100.0 * k.y / 100.0 * SCATTER_PER_PX
            * thickness(pos, j) * strength * glow * phase;
        sum = sum + amount * l.colour.rgb * through;
    }
    return sum;
}

// As lumit_core::haze::march, past whatever `seen` found on the way.
fn haze_ray(d: vec3<f32>, dl: f32, dir: vec3<f32>, end: f32, jit: f32, seen: VolumeSeen) -> vec4<f32> {
    var out = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    var shows = false;
    for (var j: u32 = 0u; j < min(u32(p.normal.w), MAX_LIT_LIGHTS); j = j + 1u) {
        shows = shows || h.look[j].x > 0.0;
    }
    if (!shows) {
        return out;
    }
    let oc = h.eye.xyz - h.sphere.xyz;
    let a = dl * dl;
    let b = dot(oc, d);
    let c = dot(oc, oc) - h.sphere.w * h.sphere.w;
    let disc = b * b - a * c;
    if (disc <= 0.0) {
        return out;
    }
    let s = sqrt(disc);
    let t0 = max((-b - s) / a, 0.0);
    let t1 = min((-b + s) / a, end);
    if (t1 <= t0) {
        return out;
    }
    let live = min(u32(p.normal.w), MAX_LIT_LIGHTS);
    let sigma = haze_extinction(live);
    // The step count comes in the uniform, a multiple of four. A constant
    // one gets every step unrolled, which takes one compiler most of a
    // minute; none unrolled leaves each shadow read waiting on the last, many
    // times slower. Four at a time is both quick to make and quick to run.
    let steps = u32(h.view.z);
    let dt = (t1 - t0) / f32(steps);
    var sum = vec3<f32>(0.0);
    for (var i: u32 = 0u; i < steps; i = i + 4u) {
        sum = sum + haze_step(i, jit, t0, dt, d, dl, dir, sigma, live, seen)
            + haze_step(i + 1u, jit, t0, dt, d, dl, dir, sigma, live, seen)
            + haze_step(i + 2u, jit, t0, dt, d, dl, dir, sigma, live, seen)
            + haze_step(i + 3u, jit, t0, dt, d, dl, dir, sigma, live, seen);
    }
    out = vec4<f32>(sum * dt * dl, exp(-sigma * (t1 - t0) * dl));
    return out;
}

@compute @workgroup_size(8, 8)
fn haze_march(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(dst);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    textureStore(dst, vec2<i32>(gid.xy), march_ray(gid, ray_of(gid)));
}

fn march_step() -> i32 {
    return i32(h.view.y);
}

fn march_middle() -> vec2<i32> {
    return vec2<i32>(select(0, march_step() / 2, h.view.w > 0.5));
}

fn stops_at(at: vec2<i32>) -> vec2<f32> {
    let z = textureLoad(depth, at, 0).rg;
    return vec2<f32>(z.r, max(z.r, z.g));
}

const NO_SPARK: f32 = 1e30;
const SEEN_AS: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn spark_in(texel: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(depth)) - vec2<i32>(1);
    let step = march_step();
    var nearest = NO_SPARK;
    for (var j: i32 = 0; j < step * step; j = j + 1) {
        let z = stops_at(min(texel * step + vec2<i32>(j % step, j / step), last));
        if (z.x < z.y) {
            nearest = min(nearest, z.x);
        }
    }
    return nearest;
}

fn to_sparks() -> bool {
    return h.grain[3].w > 0.5;
}

struct Ray {
    at: vec2<i32>,
    d: vec3<f32>,
    z: f32,
    seen: VolumeSeen,
};

fn stop_of(texel: vec2<i32>, at: vec2<i32>) -> f32 {
    let past = stops_at(at).y;
    if (!to_sparks()) {
        return past;
    }
    let spark = spark_in(texel);
    let blurred = h.grain[2].w > 0.5;
    return select(spark, select(-h.view.x, past, blurred), spark == NO_SPARK);
}

fn ray_of(gid: vec3<u32>) -> Ray {
    let full = vec2<i32>(textureDimensions(depth));
    let at = min(vec2<i32>(gid.xy) * march_step() + march_middle(), full - vec2<i32>(1));
    var q = vec2<f32>(at) + vec2<f32>(0.5);
    if (h.view.w > 0.5) {
        q = (vec2<f32>(gid.xy) + vec2<f32>(0.5)) * h.view.y;
    }
    q = q / max(h.forward.w, 1e-6);
    let z = stop_of(vec2<i32>(gid.xy), at);
    let d = h.right.xyz * (q.x - h.right.w * 0.5)
        + h.up.xyz * (q.y - h.up.w * 0.5)
        + h.forward.xyz * h.eye.w;
    var ray = Ray(at, d, z, nothing_seen());
    if (h.view.w > 0.5) {
        ray.seen = volumes_ray(d, length(d), z + h.view.x, box_jitter(gid.x, gid.y));
    }
    return ray;
}

fn march_ray(gid: vec3<u32>, ray: Ray) -> vec4<f32> {
    let d = ray.d;
    let z = ray.z;
    let seen = ray.seen;
    let end = z + h.view.x;
    let jit = haze_jitter(gid.x, gid.y);
    let dl = length(d);
    let dir = normalise(d);
    var out = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if (any(dir != vec3<f32>(0.0))) {
        out = haze_ray(d, dl, dir, end, jit, seen);
        out = vec4<f32>(out.rgb + seen.light, out.a * seen.left);
        if (h.view.w > 0.5 && z < NO_SURFACE && !to_sparks()) {
            let refused = textureLoad(no_shadow, ray.at, 0);
            let refuses = textureDimensions(no_shadow).x > 1u
                && abs(max(refused.r, refused.g) - z) < 0.01;
            if (!refuses) {
                out.a = out.a * volume_shadow(h.eye.xyz + d * end, box_jitter(gid.x, gid.y));
            }
        }
    }
    return out;
}

struct Nearby {
    sum: vec4<f32>,
    weight: f32,
    best: vec4<f32>,
    nearest: f32,
}

fn one_more(so_far: Nearby, at: vec2<i32>, hp: vec2<f32>, z: f32, tol: f32, sparks: bool) -> Nearby {
    let half = vec2<i32>(textureDimensions(scatter));
    let size = vec2<i32>(textureDimensions(src));
    let c = clamp(at, vec2<i32>(0), half - vec2<i32>(1));
    var s: vec4<f32>;
    var there: f32;
    if (sparks) {
        there = spark_in(c);
        if (there == NO_SPARK) {
            return so_far;
        }
        s = textureLoad(ahead, c, 0);
    } else {
        there = stops_at(min(c * march_step() + march_middle(), size - vec2<i32>(1))).y;
        s = textureLoad(scatter, c, 0);
    }
    let dz = abs(there - z);
    let wide = h.grain[1].w;
    let tent = clamp(vec2<f32>(wide) - abs(vec2<f32>(at) - hp), vec2<f32>(0.0), vec2<f32>(wide * 2.0 - 2.0));
    let w = tent.x * tent.y / (1.0 + (dz / tol) * (dz / tol));
    var near = so_far;
    near.sum = near.sum + s * w;
    near.weight = near.weight + w;
    if (dz < near.nearest) {
        near.nearest = dz;
        near.best = s;
    }
    return near;
}

fn haze_near(xy: vec2<i32>, z: f32, sparks: bool) -> vec4<f32> {
    let tol = 0.02 * (z + h.view.x) + 1e-4;
    let k = 1.0 / f32(march_step());
    let hp = (vec2<f32>(xy) + vec2<f32>(0.5)) * k - vec2<f32>(0.5);
    let base = vec2<i32>(floor(hp)) - vec2<i32>(1);
    var near = Nearby(vec4<f32>(0.0), 0.0, vec4<f32>(0.0, 0.0, 0.0, 1.0), 1e30);
    // A tent over the sixteen nearest half-size texels, each weighted by how
    // near its depth is to this pixel's, so the steps' dither blurs into air
    // and an edge keeps its haze on the right side.
    if (march_step() == 1) {
        for (var j: i32 = 0; j < 9; j = j + 1) {
            near = one_more(near, base + vec2<i32>(j % 3, j / 3), hp, z, tol, sparks);
        }
    } else {
        for (var j: i32 = 0; j < 16; j = j + 1) {
            near = one_more(near, base + vec2<i32>(j % 4, j / 4), hp, z, tol, sparks);
        }
    }
    var s = near.best;
    if (near.weight > 1e-4) {
        s = near.sum / near.weight;
    }
    return vec4<f32>(s.rgb + textureLoad(embers, xy, 0).rgb, s.a);
}

fn haze_over(o: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    // The light the haze adds covers what is behind as much as it is bright,
    // so it shows over transparency and leaves a precomp's alpha honest. Smoke
    // covers as much as it dims too, or a dark plume would be no plume.
    let cover = max(s.r, max(s.g, s.b));
    var a = min(o.a + cover, 1.0);
    // Smoke's alpha already says how much it dims, so adding its light on top
    // would take what is behind away twice.
    if (h.view.w > 0.5) {
        a = max(1.0 - (1.0 - o.a) * s.a, min(cover, 1.0));
    }
    return vec4<f32>(o.rgb * s.a + s.rgb, a);
}

var<workgroup> hazy_near: atomic<u32>;

fn haze_in(first: vec2<i32>, k: i32) -> bool {
    let half = vec2<i32>(textureDimensions(scatter));
    let c = clamp(first + vec2<i32>(k % 10, k / 10), vec2<i32>(0), half - vec2<i32>(1));
    return any(textureLoad(scatter, c, 0) != vec4<f32>(0.0, 0.0, 0.0, 1.0));
}

@compute @workgroup_size(8, 8)
fn haze_apply(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (lane == 0u) {
        atomicStore(&hazy_near, 0u);
    }
    workgroupBarrier();
    let corner = (vec2<f32>(wid.xy * 8u) + vec2<f32>(0.5)) / f32(march_step()) - vec2<f32>(0.5);
    let first = vec2<i32>(floor(corner)) - vec2<i32>(1);
    if (haze_in(first, i32(lane)) || (lane < 36u && haze_in(first, i32(lane) + 64))) {
        atomicStore(&hazy_near, 1u);
    }
    workgroupBarrier();
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let stops = stops_at(xy);
    var whole = vec4<f32>(textureLoad(embers, xy, 0).rgb, 1.0);
    if (atomicLoad(&hazy_near) != 0u) {
        whole = haze_near(xy, stops.y, false);
    }
    var seen = haze_over(o, whole);
    let hazy = whole.a < 1.0 || any(whole.rgb > vec3<f32>(0.0));
    if (hazy && stops.x < stops.y && textureDimensions(ahead).x > 1u) {
        let front = haze_near(xy, stops.x, true);
        let spark = haze_over(o, front);
        let behind = max(whole.rgb - front.rgb, vec3<f32>(0.0));
        let short_by = dot(seen.rgb - spark.rgb, SEEN_AS) / max(dot(behind, SEEN_AS), 1e-6);
        let clear = 1.0 - clamp(max(o.r, max(o.g, o.b)), 0.0, 1.0);
        seen = vec4<f32>(spark.rgb + clamp(short_by, clear, 1.0) * behind, max(seen.a, spark.a));
    }
    textureStore(dst, xy, seen);
}
