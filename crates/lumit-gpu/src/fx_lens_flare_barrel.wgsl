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

@compute @workgroup_size(64)
fn trace_barrel(@builtin(global_invocation_id) gid: vec3<u32>) {
    let ray_count = tp.grid * tp.grid;
    if (gid.x >= ray_count || gid.y >= tp.combo_count || gid.z >= tp.light_count) {
        return;
    }
    let slot = (gid.z * tp.combo_count + gid.y) * tp.ray_stride + gid.x;
    var dead: Ray;
    dead.weight = -1.0;
    let light = lights[tp.light_offset + gid.z];
    let combo = combos[tp.combo_offset + gid.y];
    let wall = combo.bounce_a;
    if (light_dead(light) || tp.surface_count < 3u || wall >= tp.surface_count) {
        rays[slot] = dead;
        return;
    }
    let gi = gid.x % tp.grid;
    let gj = gid.x / tp.grid;
    let g1 = f32(max(tp.grid, 2u) - 1u);
    let u = (f32(gi) / g1) * 2.0 - 1.0;
    let v = (f32(gj) / g1) * 2.0 - 1.0;
    let lim = 1.0 + 1.5 * (2.0 / g1);
    if (u * u + v * v > lim * lim) {
        rays[slot] = dead;
        return;
    }
    let jit = source_jitter(gi, gj, combo.band, vec2<f32>(light.ext_x, light.ext_y));
    var dir = dir_of(light.pos_x + jit.x, light.pos_y + jit.y);
    let front = surfaces[0].semi_ap_mm;
    var pos = vec3<f32>(u * front, v * front, tp.start_z_mm);
    var thru = array<f32, 8u>(1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0);
    var current = 1.0;
    var rrel2 = 0.0;
    let lambda = combo.lambda_nm;
    for (var s_idx = 0u; s_idx < tp.surface_count; s_idx = s_idx + 1u) {
        let s = surfaces[s_idx];
        if (s_idx == wall) {
            let w = bore_of(s);
            let a = dir.x * dir.x + dir.y * dir.y;
            let b = pos.x * dir.x + pos.y * dir.y;
            let c = pos.x * pos.x + pos.y * pos.y - w * w;
            if (!(c < 0.0) || !(a > 1e-12)) {
                rays[slot] = dead;
                return;
            }
            let t = (-b + sqrt(b * b - a * c)) / a;
            let at = pos + dir * t;
            let along = (at.z - pos.z) / (rim_z(s, w) - pos.z);
            if (!(along >= 0.0 && along < 1.0)) {
                rays[slot] = dead;
                return;
            }
            let n = vec3<f32>(-at.x / w, -at.y / w, 0.0);
            let m = 1.0 - abs(dir.x * n.x + dir.y * n.y);
            let r = wall_fade(along) * wall_fade(1.0 - along) * WALL_BLACK
                * (WALL_R0 + (1.0 - WALL_R0) * m * m * m * m * m);
            pos = at;
            dir = reflect_dir(dir, n);
            for (var k = 0u; k < SPECTRAL_SUB; k = k + 1u) {
                thru[k] = thru[k] * r;
            }
        }
        let hit = intersect(pos, dir, s.radius_mm, s.z_mm);
        if (!hit.ok) {
            rays[slot] = dead;
            return;
        }
        pos = hit.pos;
        if (hit.missed) {
            rrel2 = max(rrel2, 4.0);
        }
        var semi_r = max(semi_of(s), 1e-6);
        if (abs(s.radius_mm) >= 1e-6) {
            semi_r = max(min(semi_r, abs(s.radius_mm)), 1e-6);
        }
        rrel2 = max(rrel2, (pos.x * pos.x + pos.y * pos.y) / (semi_r * semi_r));
        let n2 = cauchy_ior(s.cauchy_a, s.cauchy_b, lambda);
        let cos_i = abs(dot(hit.normal, dir));
        let plain = fresnel_cos(cos_i, current, n2);
        surface_event(&thru, combo.band, s_idx, 0u, cos_i, plain, false);
        let refr = refract_dir(dir, hit.normal, current / n2);
        if (refr.w < 0.5) {
            rrel2 = max(rrel2, 4.0);
        } else {
            dir = refr.xyz;
        }
        current = n2;
    }
    if (abs(dir.z) < 1e-12) {
        rays[slot] = dead;
        return;
    }
    let t = (tp.sensor_z_mm + tp.sensor_shift_mm - pos.z) / dir.z;
    if (!(t > -1e-3)) {
        rays[slot] = dead;
        return;
    }
    let land = pos + dir * t;
    let px = land.x * tp.screen_transform + tp.raster_w / 2.0;
    let py = tp.raster_h / 2.0 - land.y * tp.screen_transform;
    if (!(abs(px) < 1e9) || !(abs(py) < 1e9)) {
        rays[slot] = dead;
        return;
    }
    var rgb = vec3<f32>(0.0);
    for (var k = 0u; k < SPECTRAL_SUB; k = k + 1u) {
        if (!(abs(thru[k]) < 3.4e38)) {
            rays[slot] = dead;
            return;
        }
        let sub = band_subs[combo.band * SPECTRAL_SUB + k];
        rgb = rgb + thru[k] * vec3<f32>(sub.r, sub.g, sub.b);
    }
    let ft = clamp((1.0 - sqrt(rrel2)) / 0.05, 0.0, 1.0);
    let ratio = front / tp.pupil_mm;
    var out: Ray;
    out.pos_x = px;
    out.pos_y = py;
    out.weight = ft * ft * (3.0 - 2.0 * ft) * (combo.barrel * ratio * ratio);
    out.r = rgb.x;
    out.g = rgb.y;
    out.b = rgb.z;
    rays[slot] = out;
}
