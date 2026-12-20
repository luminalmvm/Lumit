@group(0) @binding(15) var<storage, read> cells_in: array<i32>;
@group(0) @binding(18) var<storage, read_write> cells: array<atomic<i32>>;
@group(0) @binding(16) var<uniform> colliders: array<Collider, 32>;
@group(0) @binding(17) var<storage, read> phys_solid_words: array<u32>;

var<private> phys_solid_on: u32;

fn sim_word(i: u32) -> u32 {
    return phys_solid_words[i + 1u];
}

fn sim_sdf(i: u32) -> f32 {
    return bitcast<f32>(phys_solid_words[phys_solid_words[0] + i]);
}

fn phys_px() -> vec3<f32> {
    let k = bitcast<f32>(phys_hits.pad0);
    return vec3<f32>(k, -k, -k);
}

fn phys_solid_hit(p0: vec3<f32>, p1: vec3<f32>, clock: f32, h: f32) -> PhysHit {
    var hit = PhysHit(false, 1.0, p1, vec3<f32>(0.0), vec3<f32>(0.0));
    let count = min(phys_hits.pad1, 32u);
    if (count == 0u) {
        return hit;
    }
    let px = phys_px();
    let a = p0 * px;
    let b = p1 * px;
    let span = vec3<f32>(clock / ps.dt, (clock + h) / ps.dt, h);
    var best = SimHit(2.0, vec3<f32>(0.0), 0u, b, vec3<f32>(0.0), 0.0);
    for (var c = 0u; c < count; c++) {
        if (colliders[c].kind == K_MODEL) {
            sim_model(c, span.x, vec4<f32>(a, 1.0), vec4<f32>(b, 1.0), span, &best);
        } else if (colliders[c].kind == K_WALLS) {
            sim_walls(c, a, b, span.x, span, &best);
        }
    }
    if (best.s > 1.0) {
        return hit;
    }
    hit.found = true;
    hit.t = best.s;
    hit.at = (best.n * max(1e-4 * px.x, best.out) + best.at) / px;
    hit.n = phys_normalize(best.n * sign(px));
    hit.w = best.moving / px;
    phys_solid_on = select(15u, best.which + 9u, best.which < 6u);
    return hit;
}

fn phys_flock_air(pos: vec3<f32>, vel: vec3<f32>, air: vec3<f32>) -> vec3<f32> {
    let r = phys_sf(PS_FLOCK);
    if (!(r > 0.0)) {
        return air;
    }
    let ways = vec3<f32>(phys_sf(PS_FLOCK + 1u), phys_sf(PS_FLOCK + 2u), phys_sf(PS_FLOCK + 3u));
    return sim_steer(pos, vel, r, 16.0 / r, ways) * 0.25 + air;
}

fn phys_path_node(i: u32) -> vec4<f32> {
    let offset = arrayLength(&phys_solid_words) - 4u * (ps.base - i);
    return bitcast<vec4<f32>>(vec4<u32>(phys_solid_words[offset], phys_solid_words[offset+1u],
        phys_solid_words[offset+2u], phys_solid_words[offset+3u]));
}

fn phys_follow(id: u32, age: f32) -> vec3<f32> {
    var st = phys_mix32(phys_du(PD_SEED_HASH) ^ (id * 625341585u));
    let birth = phys_draw01(&st);
    var lo = 0u;
    var hi = ps.base - 1u;
    let end = phys_path_node(hi);
    let length_m = max(end.w, 1e-8);
    let share = phys_draw01(&st) + age * phys_sf(PS_LAUNCH_SPEED) / length_m;
    let closed = distance(phys_path_node(0u).xyz, end.xyz) < 1e-6;
    let at = length_m * select(clamp(share, 0.0, 1.0), fract(share), closed);
    while (hi - lo > 1u) {
        let mid = (lo + hi) >> 1u;
        if (phys_path_node(mid).w < at) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let a = phys_path_node(lo);
    let b = phys_path_node(hi);
    return a.xyz + (b.xyz - a.xyz) * clamp((at - a.w) / max(b.w - a.w, 1e-8), 0.0, 1.0);
}

fn phys_behaves() -> bool {
    return true;
}

struct PhysHeld {
    x: vec3<f32>,
    v: vec3<f32>,
};

fn phys_held(pos: vec3<f32>, on: u32, tau: f32, h: f32) -> PhysHeld {
    if (on >= 9u) {
        let c = on - 9u;
        if (c >= min(phys_hits.pad1, 6u)) {
            return PhysHeld(pos, vec3<f32>(0.0));
        }
        let px = phys_px();
        let pose = tau / ps.dt + 0.5;
        let own = sim_own(c, pose, vec4<f32>(pos * px, 1.0));
        let x = sim_back(c, pose + h / ps.dt, own) / px;
        return PhysHeld(x, (x - pos) / max(h, 1e-6));
    }
    if (on == 0u || on > min(phys_hits.count, 8u)) {
        return PhysHeld(pos, vec3<f32>(0.0));
    }
    let c = phys_collider(on - 1u);
    if (c.moving == 0u) {
        return PhysHeld(pos, vec3<f32>(0.0));
    }
    let t = tau + h;
    let o0 = tau * c.d_o + c.o;
    let u0 = phys_normalize(tau * c.d_u + c.u);
    let v0 = phys_normalize(tau * c.d_v + c.v);
    let o1 = t * c.d_o + c.o;
    let u1 = phys_normalize(t * c.d_u + c.u);
    let v1 = phys_normalize(t * c.d_v + c.v);
    let r = pos - o0;
    let off = phys_dot(r, phys_normalize(cross(u0, v0)));
    let x = phys_normalize(cross(u1, v1)) * off + (v1 * phys_dot(r, v0) + (u1 * phys_dot(r, u0) + o1));
    return PhysHeld(x, (x - pos) / max(h, 1e-6));
}

fn phys_edge_out(p: vec3<f32>) -> bool {
    let b = vec4<f32>(phys_sf(PS_EDGE_BOX), phys_sf(PS_EDGE_BOX + 1u), phys_sf(PS_EDGE_BOX + 2u), phys_sf(PS_EDGE_BOX + 3u));
    return phys_su(PS_EDGE) == 1u && (p.x < b.x || p.x > b.z || p.y < b.y || p.y > b.w);
}

fn phys_edge_wrap(p: vec3<f32>) -> vec3<f32> {
    if (phys_su(PS_EDGE) != 2u) {
        return p;
    }
    let lo = vec2<f32>(phys_sf(PS_EDGE_BOX), phys_sf(PS_EDGE_BOX + 1u));
    let span = vec2<f32>(phys_sf(PS_EDGE_BOX + 2u), phys_sf(PS_EDGE_BOX + 3u)) - lo;
    if (!(min(span.x, span.y) > 0.0)) {
        return p;
    }
    return vec3<f32>(p.xy - span * floor((p.xy - lo) / span), p.z);
}
