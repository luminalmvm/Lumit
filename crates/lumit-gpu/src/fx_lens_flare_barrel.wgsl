const WALL_R0: f32 = 0.04;
const WALL_FADE: f32 = 0.1;
const WALL_BLACK: f32 = 0.1;

fn bore_of(s: Surface) -> f32 {
    var r = max(s.semi_ap_mm, 1e-6);
    if (abs(s.radius_mm) >= 1e-6) {
        r = max(min(r, abs(s.radius_mm)), 1e-6);
    }
    return r;
}

fn rim_z(s: Surface, r: f32) -> f32 {
    if (abs(s.radius_mm) < 1e-6) {
        return s.z_mm;
    }
    let rr = s.radius_mm * s.radius_mm - r * r;
    return s.z_mm + s.radius_mm - sign(s.radius_mm) * sqrt(max(rr, 0.0));
}

fn wall_fade(x: f32) -> f32 {
    let t = clamp(x / WALL_FADE, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn along_wall(combo: Combo, a: Aimed, shape: Shape, leans: bool) -> Walk {
    let wall = combo.bounce_a;
    let front = surfaces[0].semi_ap_mm;
    var w = ray_from(a.u, dir_of(a.light.x, a.light.y));
    w.pos = vec3<f32>(a.u * front, tp.start_z_mm);
    if (leans) {
        w = lean_across(w, shape, vec4<f32>(0.0));
    }
    w.thru.lo = vec4<f32>(1.0);
    w.thru.hi = vec4<f32>(1.0);
    var current = 1.0;
    let lambda = combo.lambda_nm;
    for (var s_idx = 0u; s_idx < tp.surface_count; s_idx = s_idx + 1u) {
        let s = surfaces[s_idx];
        if (s_idx == wall) {
            let bore = bore_of(s);
            let k = w.dir.x * w.dir.x + w.dir.y * w.dir.y;
            let b = w.pos.x * w.dir.x + w.pos.y * w.dir.y;
            let c = w.pos.x * w.pos.x + w.pos.y * w.pos.y - bore * bore;
            if (!(c < 0.0) || !(k > 1e-12)) {
                return w;
            }
            let t = (-b + sqrt(b * b - k * c)) / k;
            let at = w.pos + w.dir * t;
            let up = (at.z - w.pos.z) / (rim_z(s, bore) - w.pos.z);
            if (!(up >= 0.0 && up < 1.0)) {
                return w;
            }
            let n = vec3<f32>(-at.x / bore, -at.y / bore, 0.0);
            let m = 1.0 - abs(w.dir.x * n.x + w.dir.y * n.y);
            let r = wall_fade(up) * wall_fade(1.0 - up) * WALL_BLACK
                * (WALL_R0 + (1.0 - WALL_R0) * m * m * m * m * m);
            if (leans) {
                w.across.pos = lean_to(w.across, t, w.dir, n);
                w.across.dir = lean_reflect(w.across, w.dir, n, vec3<f32>(-w.across.pos.xy / bore, 0.0));
                w.down.pos = lean_to(w.down, t, w.dir, n);
                w.down.dir = lean_reflect(w.down, w.dir, n, vec3<f32>(-w.down.pos.xy / bore, 0.0));
            }
            w.pos = at;
            w.dir = reflect_dir(w.dir, n);
            w.thru.lo = w.thru.lo * r;
            w.thru.hi = w.thru.hi * r;
        }
        let hit = intersect(w.pos, w.dir, s.radius_mm, s.z_mm);
        if (!hit.ok) {
            return w;
        }
        w.pos = hit.pos;
        let semi_r = clear_radius(s);
        let full = max(
            dot(w.pos.xy, w.pos.xy) / (semi_r * semi_r),
            select(0.0, GONE, hit.missed),
        );
        let nearest = full > w.rrel2;
        w.rrel2 = max(w.rrel2, full);
        let n2 = cauchy_ior(s.cauchy_a, s.cauchy_b, lambda);
        let cos_i = abs(dot(hit.normal, w.dir));
        let plain = fresnel_cos(cos_i, current, n2);
        w.thru = surface_event(w.thru, combo.band, s_idx, 0u, cos_i, plain, false);
        let was = w.dir;
        let o = current / n2;
        let refr = refract_dir(w.dir, hit.normal, o);
        var bend = REFRACT;
        if (refr.w < 0.5) {
            w.rrel2 = max(w.rrel2, BENT_BACK);
            bend = STRAIGHT;
        } else {
            w.dir = refr.xyz;
        }
        current = n2;
        if (leans) {
            w.across = lean_past(w.across, hit.t, was, hit.normal, hit.curve, bend, o);
            w.down = lean_past(w.down, hit.t, was, hit.normal, hit.curve, bend, o);
            if (nearest) {
                let k = w.pos.xy / (semi_r * semi_r);
                w.near = vec2<f32>(dot(k, w.across.pos.xy), dot(k, w.down.pos.xy));
            }
        }
    }
    w.ok = true;
    return w;
}

fn barrel_live(a: Aimed, wall: u32) -> bool {
    return a.live && tp.surface_count >= 3u && wall < tp.surface_count;
}

@compute @workgroup_size(64)
fn trace_barrel(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= tp.grid * tp.grid || gid.y >= tp.combo_count || gid.z >= tp.light_count) {
        return;
    }
    let slot = (gid.z * tp.combo_count + gid.y) * tp.ray_stride + gid.x;
    let shape = shape_of(tp.light_offset + gid.z);
    let combo = combos[tp.combo_offset + gid.y];
    let win = windows[window_of(gid.z, gid.y)];
    let a = aimed(win, lights[tp.light_offset + gid.z], shape, gid.x % tp.grid, gid.x / tp.grid);
    if (!barrel_live(a, combo.bounce_a) || (shape.soft && lost(gid.z, gid.y, gid.x))) {
        rays[slot] = dead_ray();
        return;
    }
    let ratio = surfaces[0].semi_ap_mm / tp.pupil_mm;
    let mask = combo.barrel * ratio * ratio;
    write_ray(slot, along_wall(combo, a, shape, false), combo.band, shape.soft, mask, NO_IRIS);
}

@compute @workgroup_size(64)
fn lean_barrel(@builtin(global_invocation_id) gid: vec3<u32>) {
    let shape = shape_of(tp.light_offset + gid.z);
    if (gid.x >= tp.grid * tp.grid || gid.y >= ghosts_in_batch() || gid.z >= tp.light_count
        || !shape.soft) {
        return;
    }
    let ghost = tp.combo_offset / tp.bands + gid.y;
    let combo = combos[ghost * tp.bands + tp.bands / 2u];
    let win = windows[(tp.light_offset + gid.z) * tp.windows + ghost];
    let a = aimed(win, lights[tp.light_offset + gid.z], shape, gid.x % tp.grid, gid.x / tp.grid);
    let slot = lean_slot(gid.z, gid.y, gid.x);
    if (!barrel_live(a, combo.bounce_a)) {
        rays[slot] = lost_ray();
        return;
    }
    write_lean(slot, along_wall(combo, a, shape, true), a, vec2<f32>(0.0));
}
