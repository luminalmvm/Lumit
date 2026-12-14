struct F {
    dims: vec4<u32>,
    ext: vec4<u32>,
    scale: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var ker: texture_2d<f32>;
@group(0) @binding(2) var spectrum: texture_storage_2d<rgba32float, write>;
@group(0) @binding(3) var<uniform> f: F;
@group(0) @binding(4) var<storage, read> twiddle: array<vec2<f32>>;

fn cmul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

fn texel(i: u32, line: u32) -> vec2<i32> {
    if (f.dims.z == 0u) {
        return vec2<i32>(i32(i), i32(line));
    }
    return vec2<i32>(i32(line), i32(i));
}

@compute @workgroup_size(64, 1)
fn fft_stage(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = f.dims.x;
    let ns = f.dims.y;
    let half = n / 2u;
    var j = gid.x;
    var line = gid.y;
    if (f.dims.z != 0u) {
        j = gid.y;
        line = gid.x;
    }
    if (j >= half || line >= f.ext.x) {
        return;
    }
    let k = j & (ns - 1u);
    var w = twiddle[k * f.ext.y];
    if (f.dims.w != 0u) {
        w.y = -w.y;
    }
    let a = textureLoad(src, texel(j, line), 0);
    let b = textureLoad(src, texel(j + half, line), 0);
    let bw = vec4<f32>(cmul(b.xy, w), cmul(b.zw, w));
    let o = (j - k) * 2u + k;
    textureStore(spectrum, texel(o, line), a + bw);
    textureStore(spectrum, texel(o + ns, line), a - bw);
}

const LINE_MAX: u32 = 1024u;
const LINE_GROUP: u32 = 256u;

var<workgroup> row: array<vec4<f32>, LINE_MAX>;

@compute @workgroup_size(256, 1)
fn fft_line(@builtin(local_invocation_id) lid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>) {
    let n = f.dims.x;
    let line = wid.x;
    if (line >= f.ext.x) {
        return;
    }
    for (var i = lid.x; i < n; i = i + LINE_GROUP) {
        let r = reverseBits(i) >> (32u - f.dims.y);
        row[r] = textureLoad(src, texel(i, line), 0);
    }
    workgroupBarrier();
    var len = 2u;
    loop {
        if (len > n) {
            break;
        }
        let half = len / 2u;
        for (var b = lid.x; b < n / 2u; b = b + LINE_GROUP) {
            let k = b & (half - 1u);
            let i = (b / half) * len + k;
            var w = twiddle[k * (f.ext.y / len)];
            if (f.dims.w != 0u) {
                w.y = -w.y;
            }
            let a = row[i];
            let c = row[i + half];
            let cw = vec4<f32>(cmul(c.xy, w), cmul(c.zw, w));
            row[i] = a + cw;
            row[i + half] = a - cw;
        }
        workgroupBarrier();
        len = len * 2u;
    }
    for (var i = lid.x; i < n; i = i + LINE_GROUP) {
        textureStore(spectrum, texel(i, line), row[i]);
    }
}

fn even(z: vec2<f32>, zn: vec2<f32>) -> vec2<f32> {
    return 0.5 * vec2<f32>(z.x + zn.x, z.y - zn.y);
}

fn odd(z: vec2<f32>, zn: vec2<f32>) -> vec2<f32> {
    return 0.5 * vec2<f32>(z.y + zn.y, zn.x - z.x);
}

fn unit(v: f32) -> f32 {
    if (abs(v) > 1e-30) {
        return 1.0 / v;
    }
    return 0.0;
}

@compute @workgroup_size(8, 8)
fn fft_mul(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = f.dims.x;
    let m = f.dims.y;
    if (gid.x >= n || gid.y >= m) {
        return;
    }
    let k = vec2<i32>(gid.xy);
    let nk = vec2<i32>(i32((n - gid.x) % n), i32((m - gid.y) % m));
    let a = textureLoad(src, k, 0);
    let an = textureLoad(src, nk, 0);
    let q = textureLoad(ker, k, 0);
    let qn = textureLoad(ker, nk, 0);
    let dc = textureLoad(ker, vec2<i32>(0), 0);
    let kr = even(q.xy, qn.xy) * unit(dc.x);
    let kg = odd(q.xy, qn.xy) * unit(dc.y);
    let kb = even(q.zw, qn.zw) * unit(dc.z);
    let r = cmul(even(a.xy, an.xy), kr);
    let g = cmul(odd(a.xy, an.xy), kg);
    let b = cmul(even(a.zw, an.zw), kb);
    let al = cmul(odd(a.zw, an.zw), kg);
    textureStore(spectrum, k, f.scale.x * vec4<f32>(r.x - g.y, r.y + g.x, b.x - al.y, b.y + al.x));
}
