struct PhysMirror {
    plane: vec4<f32>,
    f0: f32,
    f90: f32,
    falloff: f32,
    rough: f32,
    streak: f32,
    haze: f32,
    count: u32,
    floor: u32,
    cards: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(26) var<storage, read> phys_mirror_in: array<PhysJob>;
@group(0) @binding(28) var<uniform> phys_mirror: PhysMirror;

const PHYS_MIRROR_STEPS: f32 = 4.0;

fn phys_mirror_lobe(job: PhysJob, n: vec3<f32>, qa: vec3<f32>, qb: vec3<f32>, h: f32, k: f32, w: f32, cosv: f32, share: vec2<f32>) -> PhysJob {
    let d = job.diameter;
    let dl = max(d, 2.0 * k * h);
    let c = vec3<f32>(job.r, job.g, job.b) * (w * (d * d) / max(dl * dl, 1e-20));
    let ua = job.u0 + (job.u1 - job.u0) * share.x;
    let ub = job.u0 + (job.u1 - job.u0) * share.y;
    let weight = job.weight * (share.y - share.x);
    let blur = min(k * h / max(dl * 0.5, 1e-9), 1.0);
    let s = min(1.0 + (min(1.0 / max(cosv, 0.083), 12.0) - 1.0) * phys_mirror.streak * blur, 24.0);
    if (s > 1.01) {
        let mid = (qa + qb) * 0.5;
        let reach = dl * 0.5 * (s - 1.0);
        let lo = mid - n * reach;
        let hi = mid + n * min(reach, h);
        let um = (ua + ub) * 0.5;
        return PhysJob(lo.x, lo.y, lo.z, hi.x, hi.y, hi.z, um, um, c.x, c.y, c.z, dl, weight, PHYS_SAMPLES);
    }
    return PhysJob(qa.x, qa.y, qa.z, qb.x, qb.y, qb.z, ua, ub, c.x, c.y, c.z, dl, weight, PHYS_SAMPLES);
}

fn phys_mirror_plane(job: PhysJob, n0: vec3<f32>, q: vec3<f32>, card: i32) {
    let m = phys_mirror;
    let eye = phys_eye_at(0.5);
    var n = n0;
    if (phys_dot(eye.pos - q, n) < 0.0) {
        n = -n;
    }
    let p0 = vec3<f32>(job.p0x, job.p0y, job.p0z);
    let p1 = vec3<f32>(job.p1x, job.p1y, job.p1z);
    let h0 = phys_dot(p0 - q, n);
    let h1 = phys_dot(p1 - q, n);
    if (h0 <= 0.0 && h1 <= 0.0) {
        return;
    }
    let a = phys_project(p0 - 2.0 * h0 * n, phys_eye_at(job.u0));
    let b = phys_project(p1 - 2.0 * h1 * n, phys_eye_at(job.u1));
    if (a.z < 0.01 || b.z < 0.01) {
        return;
    }
    let zm = (a.z + b.z) * 0.5;
    let rad = max(max(phys_view.light.y, job.diameter * 0.5 * phys_view.lens.x / zm), phys_view.light.x * 0.5 * abs(zm - phys_view.lens.w) / zm);
    let gap = max(min(2.0 * phys_view.step.x * rad, 2.0 * phys_view.step.y), 0.5);
    let steps = ceil(length(b.xy - a.xy) / max(gap, rad * 4.0));
    let ns = u32(clamp(select(1.0, steps, steps == steps), 1.0, PHYS_MIRROR_STEPS));
    let hc = phys_dot(eye.pos - q, n);
    if (hc <= 0.0) {
        return;
    }
    for (var i = 0u; i < ns; i = i + 1u) {
        let sa = f32(i) / f32(ns);
        let sb = f32(i + 1u) / f32(ns);
        let sm = (sa + sb) * 0.5;
        let qm = (p1 - p0) * sm + p0;
        let h = phys_dot(qm - q, n);
        if (h <= 0.0) {
            continue;
        }
        let image = qm - 2.0 * h * n;
        let x = eye.pos + (image - eye.pos) * (hc / (h + hc));
        if (card >= 0) {
            let c = phys_cards[u32(card)];
            let s = phys_dot(x - c.o, c.u) / c.w;
            let r = phys_dot(x - c.o, c.v) / c.h;
            if (s < 0.0 || s > 1.0 || r < 0.0 || r > 1.0 || phys_card_mask(c, s, r) <= 0.004) {
                continue;
            }
        }
        let cosv = abs(phys_dot(n, phys_normalize(x - eye.pos)));
        var w = 1.0;
        if (m.falloff > 0.0) {
            w = exp(-h / m.falloff);
        }
        var k = m.rough;
        if (card < 0 && phys_surface.kind != 0u) {
            let zx = max(phys_dot(x - eye.pos, eye.fwd), 1e-4);
            let fp = 2.0 * rad * (zx / phys_view.lens.x) / sqrt(max(cosv, 0.05));
            let v = phys_surface_at(x, fp);
            k = m.rough * v;
            if (phys_surface.mode == 1u) {
                w = w * (1.0 - 0.75 * v);
            }
        }
        w = w * (m.f0 + (m.f90 - m.f0) * pow(1.0 - cosv, 5.0));
        if (w <= 1e-4) {
            continue;
        }
        let pa = (p1 - p0) * sa + p0;
        let pb = (p1 - p0) * sb + p0;
        let qa = pa - 2.0 * phys_dot(pa - q, n) * n;
        let qb = pb - 2.0 * phys_dot(pb - q, n) * n;
        let share = vec2<f32>(sa, sb);
        let core = 0.4 * k * h * phys_view.lens.x / zm;
        let hazy = m.haze > 0.0 && k > 0.0 && core > max(rad, 0.75);
        let first = select(1u, select(1u, 0u, m.haze < 1.0), hazy);
        for (var lobe = first; lobe < 2u; lobe = lobe + 1u) {
            var kl = k;
            var wl = w;
            if (hazy) {
                kl = select(1.35 * k, 0.4 * k, lobe == 0u);
                wl = select(w * m.haze, w * (1.0 - m.haze), lobe == 0u);
            }
            phys_put(phys_mirror_lobe(job, n, qa, qb, h, kl, wl, cosv, share));
        }
    }
}

fn phys_mirror_job(job: PhysJob) {
    let sum = job.r + job.g + job.b;
    if (!(sum > 1e-12) || !phys_finite(sum) || !phys_finite(job.diameter) || !phys_finite(job.weight)) {
        return;
    }
    let m = phys_mirror;
    for (var i = select(0, -1, m.floor != 0u); i < i32(m.cards); i = i + 1) {
        var n = m.plane.xyz;
        var o = m.plane.xyz * m.plane.w;
        if (i >= 0) {
            let c = phys_cards[u32(i)];
            n = c.n;
            o = c.o;
        }
        phys_mirror_plane(job, n, o, i);
    }
}

@compute @workgroup_size(64)
fn phys_mirror_state(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k >= phys_pick.count) {
        return;
    }
    phys_mirror_job(phys_state_job(phys_pick.first + k));
}

@compute @workgroup_size(64)
fn phys_mirror_jobs(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k >= phys_mirror.count) {
        return;
    }
    phys_mirror_job(phys_mirror_in[k]);
}
