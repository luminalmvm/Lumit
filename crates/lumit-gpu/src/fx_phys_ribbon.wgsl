@compute @workgroup_size(64)
fn phys_ribbons(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    let len = u32(phys_look.ribbon.x);
    if (k >= phys_pick.count || len < 2u || phys_look.ribbon.y <= 0.0) {
        return;
    }
    let slot = phys_pick.first + k;
    let job = phys_state_job(slot);
    let rgb = vec3<f32>(job.r, job.g, job.b) * phys_look.ribbon.y;
    let s = job.diameter * phys_look.ribbon.z;
    if (rgb.x + rgb.y + rgb.z <= 0.0 || !(s > 0.0)) {
        return;
    }
    let cap = (arrayLength(&phys_state) - 1u) / (4u + len);
    let base = 1u + cap * 4u + slot * len;
    var pts: array<vec3<f32>, 32>;
    var m = 0u;
    for (; m < min(len, 32u); m = m + 1u) {
        let r = phys_state[base + m];
        if (bitcast<f32>(r.w) == 0.0) {
            break;
        }
        pts[m] = vec3<f32>(bitcast<f32>(r.x), bitcast<f32>(r.y), bitcast<f32>(r.z));
    }
    for (var i = 1u; i < m; i = i + 1u) {
        let p0 = pts[max(i, 2u) - 2u];
        let p1 = pts[i - 1u];
        let p2 = pts[i];
        let p3 = pts[min(i + 1u, m - 1u)];
        var prev = p1;
        for (var j = 1u; j <= 3u; j = j + 1u) {
            let t = f32(j) / 3.0;
            let c = (((p1 * 3.0 - p0) - p2 * 3.0 + p3) * (t * t * t) + ((p2 * 4.0 + (p0 * 2.0 - p1 * 5.0)) - p3) * (t * t) + (p2 - p0) * t + p1 * 2.0) * 0.5;
            let wt = exp2(phys_look.ribbon.w * log2(max(1.0 - ((t + f32(i - 1u)) - 0.166666672) / f32(len), 0.0)));
            let colour = rgb * wt;
            phys_put(PhysJob(prev.x, prev.y, prev.z, c.x, c.y, c.z, 0.5, 0.5, colour.x, colour.y, colour.z, (wt * 0.65 + 0.35) * s, job.weight, PHYS_SAMPLES));
            prev = c;
        }
    }
}
