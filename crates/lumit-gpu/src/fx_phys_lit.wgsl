@group(0) @binding(29) var<storage, read> phys_lit_words: array<f32>;

const PHYS_LIT_HEAD: u32 = 20u;

fn phys_lit_hg(g: f32, c: f32) -> f32 {
    return (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * c, 1e-4), 1.5);
}

fn phys_lit_phase(look: PhysLook, p: PhysShine, g: f32, v: vec3<f32>, l: vec3<f32>) -> f32 {
    if (look.flake.x == 0u) {
        return phys_lit_hg(g, phys_dot(v, l));
    }
    var ph = abs(phys_dot(p.plate, l)) * 1.8 + 0.1;
    if (look.sheen.x > 0.0) {
        ph = ph + look.sheen.x * (look.sheen.y + 2.0) * 0.125 * pow(abs(phys_dot(p.plate, phys_normalize(v - l))), look.sheen.y);
    }
    return ph;
}

fn phys_lit(i: u32) -> vec4<f32> {
    let k = i * 4u;
    return vec4<f32>(phys_lit_words[k], phys_lit_words[k + 1u], phys_lit_words[k + 2u], phys_lit_words[k + 3u]);
}

fn phys_lit_value(k: u32) -> f32 {
    return phys_lit_words[PHYS_LIT_HEAD * 4u + k];
}

fn phys_lit_shadow(volume: u32, p: vec3<f32>) -> f32 {
    if (phys_lit(4).w == 0.0) {
        return 1.0;
    }
    let o = phys_lit(17);
    let d = vec3<i32>(phys_lit(18).xyz);
    if (d.x < 1 || d.y < 1 || d.z < 1) {
        return 1.0;
    }
    let g = (p - o.xyz) * o.w - 0.5;
    let c = vec3<i32>(floor(g));
    let f = g - vec3<f32>(c);
    let base = volume * u32(d.x * d.y * d.z);
    var t = 0.0;
    for (var k = 0u; k < 8u; k = k + 1u) {
        let at = c + vec3<i32>(i32(k & 1u), i32((k >> 1u) & 1u), i32(k >> 2u));
        let w = select(1.0 - f.x, f.x, (k & 1u) != 0u) * select(1.0 - f.y, f.y, (k & 2u) != 0u) * select(1.0 - f.z, f.z, (k & 4u) != 0u);
        var v = 1.0;
        if (all(at >= vec3<i32>(0)) && all(at < d)) {
            v = phys_lit_value(base + u32((at.z * d.y + at.y) * d.x + at.x));
        }
        t = t + w * v;
    }
    return t;
}

fn phys_lit_beam(look: PhysLook, p: PhysShine) -> f32 {
    let l0 = look.sun.xyz;
    let b = phys_lit(2);
    let q = p.mid - phys_lit(3).xyz;
    var a = vec3<f32>(0.0, 1.0, 0.0);
    if (abs(l0.y) >= 0.9) {
        a = vec3<f32>(1.0, 0.0, 0.0);
    }
    let t1 = phys_normalize(cross(l0, a));
    let x = phys_dot(q, t1);
    let y = phys_dot(q, cross(l0, t1));
    var r = b.x * 0.5;
    var fall = 1.0;
    if (b.w > 0.0) {
        let z = phys_dot(q, l0) + b.w;
        if (z <= 0.0) {
            return 0.0;
        }
        let s = max(z, 0.05 * b.w) / b.w;
        r = r * s;
        fall = 1.0 / (s * s);
    }
    let soft = max(r * b.y, 1e-4);
    let e = min(max((r + soft * 0.5 - sqrt(x * x + y * y)) / soft, 0.0), 1.0);
    var m = e * e * (3.0 - (e + e));
    if (b.z > 0.0 && m > 0.0) {
        var c = cross(l0, phys_lit(4).xyz);
        if (phys_dot(c, c) > 1e-6) {
            c = phys_normalize(c);
        } else {
            c = t1;
        }
        let k = 7.0 / max(b.x, 0.001);
        let n = phys_noise_slope(vec3<f32>(phys_dot(q, c) * k, phys_dot(q, cross(l0, c)) * k * 0.15, p.clock * 0.05), bitcast<u32>(phys_lit(3).w)).x;
        let gr = min(max(n * 1.6 + 0.5, 0.0), 1.0);
        m = m * (2.0 * b.z * gr * gr + (1.0 - b.z));
    }
    return fall * m;
}

fn phys_lit_dust(look: PhysLook, p: PhysShine) -> vec3<f32> {
    let fade = min(p.age / 0.3, 1.0) * min(max(p.life - p.age, 0.0) / 0.5, 1.0);
    let g = look.lit_albedo.w;
    let v = -p.view;
    let count = u32(phys_lit(0).w);
    var sum = vec3<f32>(0.0);
    var sun = 0.0;
    for (var i = 0u; i < max(min(count, 4u), 1u); i = i + 1u) {
        let pos = phys_lit(5u + i * 3u);
        let dir = phys_lit(6u + i * 3u);
        let col = phys_lit(7u + i * 3u);
        let t = phys_lit_shadow(i, p.mid);
        let kind = select(u32(pos.w), 0u, count == 0u);
        if (kind == 3u) {
            sum = sum + col.xyz * t;
            continue;
        }
        var l = select(dir.xyz, look.sun.xyz, count == 0u);
        var w = 1.0;
        if (kind == 1u || kind == 2u) {
            l = phys_normalize(p.mid - pos.xyz);
        }
        if (kind == 1u) {
            let c = phys_dot(l, dir.xyz);
            if (col.w > dir.w) {
                w = min(max((c - dir.w) / (col.w - dir.w), 0.0), 1.0);
            } else {
                w = select(0.0, 1.0, c > dir.w);
            }
        }
        let phase = phys_lit_phase(look, p, g, v, l);
        if (count == 0u) {
            sun = fade * phase * look.sun.w * t;
        } else {
            sum = sum + col.xyz * (w * phase * t);
        }
    }
    if (count == 0u) {
        var c = look.lit_albedo.xyz * phys_lit(0).xyz * sun;
        if (phys_lit(2).x > 0.0) {
            c = c * phys_lit_beam(look, p);
        }
        return c;
    }
    return look.lit_albedo.xyz * fade * sum;
}
