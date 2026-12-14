struct PhysTrace {
    open: bool,
}

fn phys_trace_open() -> PhysTrace {
    return PhysTrace(false);
}

fn phys_trace_sub(t: ptr<function, PhysTrace>, pa: vec3<f32>, pb: vec3<f32>, pc: vec3<f32>, hit: f32, rest: bool, ta: f32, h: f32, age: f32, life: f32, speed: vec3<f32>, heat: vec2<f32>, diam: f32, id: u32, flags: u32, burning: bool) {
}

fn phys_trace_path(t: ptr<function, PhysTrace>, pa: vec3<f32>, pb: vec3<f32>, ta: f32, h: f32, age: f32, life: f32, temp: f32, diam: f32, id: u32, flags: u32, burning: bool) {
}

fn phys_trace_flush(t: ptr<function, PhysTrace>) {
}

fn phys_trace_close(t: ptr<function, PhysTrace>) {
}
