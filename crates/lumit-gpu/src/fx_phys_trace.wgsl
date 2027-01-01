struct PhysTrace {
    trail: PhysTrail,
    want: u32,
    pa: vec3<f32>,
    pb: vec3<f32>,
    pc: vec3<f32>,
    hit: f32,
    rest: bool,
    ta: f32,
    h: f32,
    age: f32,
    life: f32,
    speed: vec3<f32>,
    heat: vec2<f32>,
    diam: f32,
    id: u32,
    flags: u32,
    burning: bool,
}

@group(1) @binding(14) var<uniform> phys_trace_look: PhysLook;
@group(1) @binding(15) var phys_trace_heat: texture_2d<f32>;

fn phys_trace_open() -> PhysTrace {
    let none = vec3<f32>(0.0);
    return PhysTrace(PhysTrail(false, none, none, 0.0, 0.0, none, 0.0, 0.0, 0.0, 0.0, 0u), 0u, none, none, none, 0.0, false, 0.0, 0.0, 0.0, 0.0, none, vec2<f32>(0.0), 0.0, 0u, 0u, false);
}

fn phys_trace_sub(t: ptr<function, PhysTrace>, pa: vec3<f32>, pb: vec3<f32>, pc: vec3<f32>, hit: f32, rest: bool, ta: f32, h: f32, age: f32, life: f32, speed: vec3<f32>, heat: vec2<f32>, diam: f32, id: u32, flags: u32, burning: bool) {
    *t = PhysTrace((*t).trail, 1u, pa, pb, pc, hit, rest, ta, h, age, life, speed, heat, diam, id, flags, burning);
}

fn phys_trace_path(t: ptr<function, PhysTrace>, pa: vec3<f32>, pb: vec3<f32>, ta: f32, h: f32, age: f32, life: f32, temp: f32, diam: f32, id: u32, flags: u32, burning: bool) {
    *t = PhysTrace((*t).trail, 1u, pa, pb, pb, -1.0, false, ta, h, age, life, vec3<f32>(0.0), vec2<f32>(temp), diam, id, flags, burning);
}

fn phys_trace_flush(t: ptr<function, PhysTrace>) {
    let q = *t;
    if (q.want == 0u) {
        return;
    }
    (*t).want = 0u;
    let mid = (q.pa + q.pb) * 0.5;
    let eye = (phys_view.pos0.xyz + phys_view.pos1.xyz) * 0.5;
    let glow = phys_glow(phys_trace_look, phys_trace_heat, PhysShine(mid, q.age, q.speed, q.life, q.heat, q.ta + ps.t0, q.diam, q.id, q.flags, q.burning, phys_normalize(mid - eye), vec3<f32>(0.0)));
    var trail = q.trail;
    if (q.hit < 0.0 || !phys_trail_room(&trail, 4u)) {
        let whole = q.hit < 0.0 || q.rest;
        phys_trail_step(&trail, q.pa, select(q.pc, q.pb, whole), q.ta, select(q.h * q.hit, q.h, whole), glow.xyz, glow.w);
        (*t).trail = trail;
        return;
    }
    phys_trail_cut(&trail);
    let tc = q.h * q.hit + q.ta;
    phys_path(q.pa, q.pc, q.ta, tc, glow.xyz, glow.w);
    if (q.rest) {
        phys_path(q.pc, q.pb, tc, q.ta + q.h, glow.xyz, glow.w);
    }
    trail.laid = trail.laid + 2u;
    (*t).trail = trail;
}

fn phys_trace_close(t: ptr<function, PhysTrace>) {
    var trail = (*t).trail;
    phys_trail_cut(&trail);
    (*t).trail = trail;
}
