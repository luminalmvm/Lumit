@compute @workgroup_size(64)
fn phys_ribbons(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    let len = u32(phys_look.ribbon.x);
    if (k >= phys_pick.count || len < 2u || phys_look.ribbon.y <= 0.0) {
        return;
    }
    let slot = phys_pick.first + k;
    let plate = phys_state_plate(slot);
    let job = plate.job;
    let rgb = vec3<f32>(job.r, job.g, job.b) * phys_look.ribbon.y;
    let s = job.diameter * phys_look.ribbon.z;
    if (rgb.x + rgb.y + rgb.z <= 0.0 || !(s > 0.0)) {
        return;
    }
    let cap = (arrayLength(&phys_state) - 1u) / (4u + len);
    let base = 1u + cap * 4u + slot * len;
    let part = phys_pick.into_step;
    var newer = bitcast<vec3<f32>>(phys_state[base].xyz);
    var p1 = select(newer, plate.head, part > 0.0);
    var p0 = p1;
    for (var i = 1u; i < len; i = i + 1u) {
        let r = phys_state[base + i];
        if (r.w == 0u) {
            break;
        }
        let kept = bitcast<vec3<f32>>(r.xyz);
        let next = phys_state[base + min(i + 1u, len - 1u)];
        let older = select(kept, bitcast<vec3<f32>>(next.xyz), next.w != 0u);
        var p2 = kept;
        var p3 = older;
        if (part > 0.0) {
            p2 = mix(kept, newer, part);
            p3 = select(p2, mix(older, kept, part), next.w != 0u && i + 1u < len);
        }
        var prev = p1;
        for (var j = 1u; j <= 3u; j = j + 1u) {
            let t = f32(j) / 3.0;
            let c = (((p1 * 3.0 - p0) - p2 * 3.0 + p3) * (t * t * t) + ((p2 * 4.0 + (p0 * 2.0 - p1 * 5.0)) - p3) * (t * t) + (p2 - p0) * t + p1 * 2.0) * 0.5;
            let wt = exp2(phys_look.ribbon.w * log2(max(1.0 - ((t + f32(i - 1u)) - 0.166666672) / f32(len), 0.0)));
            let colour = rgb * wt;
            phys_put(PhysJob(prev.x, prev.y, prev.z, c.x, c.y, c.z, 0.5, 0.5, colour.x, colour.y, colour.z, (wt * 0.65 + 0.35) * s, job.weight, PHYS_SAMPLES));
            prev = c;
        }
        p0 = p1;
        p1 = p2;
        newer = kept;
    }
}
