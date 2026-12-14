@compute @workgroup_size(64)
fn phys_points(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k >= phys_pick.count) {
        return;
    }
    let slot = phys_pick.first + k;
    var job = phys_state_job(slot);
    job.samples = 0u;
    if (job.weight > 0.0) {
        let at = 1u + slot * 4u;
        let a = phys_state[at];
        let b = phys_state[at + 1u];
        let c = phys_state[at + 2u];
        let d = phys_state[at + 3u];
        let age = bitcast<f32>(c.w);
        let mode = phys_look.mode;
        let cold = mode == PHYS_FREE || (mode == PHYS_LIT && (d.w & PHYS_EMBER) == 0u);
        job.p1x = bitcast<f32>(a.w);
        job.p1y = bitcast<f32>(b.x);
        job.p1z = bitcast<f32>(b.y);
        job.u0 = age;
        job.u1 = phys_life_of(phys_look, d.y, cold, phys_pick.t - age, d.w);
        job.samples = d.y;
    }
    phys_jobs[k] = job;
}
