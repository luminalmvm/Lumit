struct PhysPick {
    t: f32,
    open: f32,
    close: f32,
    still: f32,
    first: u32,
    count: u32,
    converge: u32,
    into_step: f32,
    eye: vec3<f32>,
    ahead: f32,
    pieces: vec4<u32>,
}

@group(0) @binding(13) var<storage, read> phys_state: array<vec4<u32>>;
@group(0) @binding(14) var<uniform> phys_look: PhysLook;
@group(0) @binding(15) var phys_heat: texture_2d<f32>;
@group(0) @binding(16) var<uniform> phys_pick: PhysPick;

const PHYS_DEAD: u32 = 0x20000u;

struct PhysStatePlate {
    job: PhysJob,
    ta: vec3<f32>,
    tb: vec3<f32>,
    id: u32,
    vel: vec3<f32>,
    age: f32,
    life: f32,
    head: vec3<f32>,
}

fn phys_state_job(slot: u32) -> PhysJob {
    return phys_state_plate(slot).job;
}

fn phys_state_plate(slot: u32) -> PhysStatePlate {
    let job = PhysJob(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, PHYS_SAMPLES);
    var out = PhysStatePlate(job, vec3<f32>(0.0), vec3<f32>(0.0), 0u, vec3<f32>(0.0), 0.0, 0.0, vec3<f32>(0.0));
    if (slot >= phys_state[0].y) {
        return out;
    }
    let at = 1u + slot * 4u;
    let a = phys_state[at];
    let b = phys_state[at + 1u];
    let c = phys_state[at + 2u];
    let d = phys_state[at + 3u];
    if ((d.w & PHYS_DEAD) != 0u) {
        return out;
    }
    let pos = vec3<f32>(bitcast<f32>(a.x), bitcast<f32>(a.y), bitcast<f32>(a.z));
    var vel = vec3<f32>(bitcast<f32>(a.w), bitcast<f32>(b.x), bitcast<f32>(b.y));
    let temp = bitcast<f32>(b.z);
    let age = bitcast<f32>(c.w);
    let mode = phys_look.mode;
    let cold = mode == PHYS_FREE || (mode == PHYS_LIT && (d.w & PHYS_EMBER) == 0u);
    if (cold && phys_pick.converge != 0u) {
        vel = vec3<f32>(0.0);
    }
    out.head = vel * phys_pick.ahead + pos;
    let life = phys_life_of(phys_look, d.y, cold, phys_pick.t - age, d.w);
    var plate = vec3<f32>(0.0);
    if (phys_look.flake.x != 0u) {
        let pl = phys_plate_at(d.y, age, phys_look.up.xyz, phys_look.plate.x, phys_look.plate.y, phys_look.plate.z, 0.0);
        out.ta = pl.ta;
        out.tb = pl.tb;
        let resting = (d.w & 0x100u) != 0u;
        if (phys_look.flake.z != 0u && cold && ((c.z & 0x80000000u) != 0u || resting)) {
            var n = phys_look.up.xyz;
            if (!resting) {
                n = phys_unfold_normal(b.w);
            }
            var ta = out.ta - n * phys_dot(n, out.ta);
            if (phys_dot(ta, ta) < 1e-10) {
                ta = phys_plate_tangent(n);
            }
            out.ta = phys_normalize(ta);
            out.tb = cross(n, out.ta);
        }
        plate = phys_normalize(cross(out.ta, out.tb));
        if (phys_look.flake.y != 0u) {
            plate = phys_normalize(phys_pick.eye - pos);
        }
        out.id = d.y;
        out.vel = vel;
        out.age = age;
        out.life = life;
    }
    let shine = PhysShine(pos, age, vel, life, vec2<f32>(temp, temp), phys_pick.t, bitcast<f32>(c.x), d.y, d.w, bitcast<f32>(c.y) > 0.0, phys_normalize(pos - phys_pick.eye), plate);
    let glow = phys_glow(phys_look, phys_heat, shine);
    var p0 = pos;
    var p1 = pos;
    var weight = phys_pick.still;
    if (weight <= 0.0 || phys_pick.open != 0.0) {
        p0 = vel * phys_pick.open + pos;
        p1 = vel * phys_pick.close + pos;
    }
    if (weight <= 0.0) {
        weight = phys_pick.close - phys_pick.open;
    }
    out.job = PhysJob(p0.x, p0.y, p0.z, p1.x, p1.y, p1.z, 0.0, 1.0, glow.x, glow.y, glow.z, glow.w, weight, PHYS_SAMPLES);
    return out;
}

@compute @workgroup_size(64)
fn phys_from_state(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k >= phys_pick.count) {
        return;
    }
    phys_jobs[k] = phys_state_job(phys_pick.first + k);
}
