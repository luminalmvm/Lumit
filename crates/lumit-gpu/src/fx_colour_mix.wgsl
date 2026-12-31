fn to_lab(c: vec3<f32>) -> vec3<f32> {
    let lms = vec3<f32>(
        0.41222146 * c.r + 0.53633254 * c.g + 0.051445995 * c.b,
        0.2119035 * c.r + 0.6806995 * c.g + 0.10739696 * c.b,
        0.08830246 * c.r + 0.28171885 * c.g + 0.6299787 * c.b,
    );
    let q = sign(lms) * pow(abs(lms), vec3<f32>(1.0 / 3.0));
    return vec3<f32>(
        0.21045426 * q.x + 0.7936178 * q.y - 0.004072047 * q.z,
        1.9779985 * q.x - 2.4285922 * q.y + 0.4505937 * q.z,
        0.025904037 * q.x + 0.78277177 * q.y - 0.80867577 * q.z,
    );
}

fn from_lab(c: vec3<f32>) -> vec3<f32> {
    let l = c.x + 0.39633778 * c.y + 0.21580376 * c.z;
    let m = c.x - 0.105561346 * c.y - 0.06385417 * c.z;
    let s = c.x - 0.08948418 * c.y - 1.2914855 * c.z;
    let q = vec3<f32>(l * l * l, m * m * m, s * s * s);
    return vec3<f32>(
        4.0767417 * q.x - 3.3077116 * q.y + 0.23096994 * q.z,
        -1.268438 * q.x + 2.6097574 * q.y - 0.34131938 * q.z,
        -0.0041960863 * q.x - 0.7034186 * q.y + 1.7076147 * q.z,
    );
}

fn polar(c: vec3<f32>) -> vec3<f32> {
    let lab = to_lab(c);
    return vec3<f32>(lab.x, length(lab.yz), atan2(lab.z, lab.y));
}

fn mix_colour(a: vec3<f32>, b: vec3<f32>, f: f32, mode: f32) -> vec3<f32> {
    if (f <= 0.0) { return a; }
    if (f >= 1.0) { return b; }
    if (mode >= 2.0) { return a + (b - a) * f; }
    if (mode == 1.0) {
        var x = polar(a);
        var y = polar(b);
        if (x.y < 1e-4) { x.z = y.z; }
        if (y.y < 1e-4) { y.z = x.z; }
        let d = y.z - x.z + 3.1415927;
        let turn = d - 6.2831855 * floor(d / 6.2831855) - 3.1415927;
        let lch = vec3<f32>(x.x + (y.x - x.x) * f, x.y + (y.y - x.y) * f, x.z + turn * f);
        return from_lab(vec3<f32>(lch.x, lch.y * cos(lch.z), lch.y * sin(lch.z)));
    }
    let x = to_lab(a);
    return from_lab(x + (to_lab(b) - x) * f);
}
