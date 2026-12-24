// Mesh warp: the picture bent by a grid of points, as After Effects' Mesh Warp.
// Mirrors lumit_core::fx::effects::mesh_warp (§1.6: the CPU is the
// oracle).
//
// The crossings are fractions of the frame, row by row, each with its row and
// column handle. Each cell is a bicubic Bezier patch, solved backwards by
// Newton's method: one place in every 8 by 8 first, and the pixels between four
// that agree from there. Any other pixel starts from its own place, then from the
// crossing nearest it and the two beside that. Off the grid is transparent.

struct Params {
    rows: u32,
    cols: u32,
    steps: u32,          // Newton steps a pixel, 1..12
    count: u32,          // crossings, (rows + 1) * (cols + 1)
    mix_amt: f32,        // 0..1, blended against the unprocessed input
    matte_on: f32,       // bound by the layout, unused: the matte dissolves
    _pad0: u32,
    _pad1: u32,
    frame: vec4<f32>,    // where the frame sits on the raster: x, y, width, height
    edges: array<vec4<f32>, 16>, // across x, y, and the furthest the grid reaches each way
    pts: array<vec4<f32>, 2048>, // a crossing and its row handle, then its column handle
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var solved: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;

const MIN_DET: f32 = 1e-12;
const MAX_RESIDUAL_PX: f32 = 1.0;
const SNAP_PX: f32 = 1e-3;
const SETTLED: f32 = 1e-5;
const NEARLY: f32 = 5e-4;
const AGREE: f32 = 0.01;
const APART: i32 = 8;
const UNSOLVED: f32 = -9.0;

fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let inside = x >= 0 && x < size.x && y >= 0 && y < size.y;
    let c = clamp(vec2<i32>(x, y), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return select(vec4<f32>(0.0, 0.0, 0.0, 0.0), textureLoad(src, c, 0), inside);
}

fn bilinear_transparent(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    let c00 = tap(x0i, y0i, size);
    let c10 = tap(x0i + 1, y0i, size);
    let c01 = tap(x0i, y0i + 1, size);
    let c11 = tap(x0i + 1, y0i + 1, size);
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

fn pt(i: i32) -> vec2<f32> {
    return p.pts[i * 2].xy;
}

fn weights(t: f32) -> vec4<f32> {
    let s = 1.0 - t;
    return vec4<f32>(s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
}

fn slopes(t: f32) -> vec4<f32> {
    let s = 1.0 - t;
    return vec4<f32>(-3.0 * s * s, 3.0 * s * s - 6.0 * s * t, 6.0 * s * t - 3.0 * t * t, 3.0 * t * t);
}

struct Surface {
    s: vec2<f32>,
    su: vec2<f32>,
    sv: vec2<f32>,
};

fn surface(u: f32, v: f32) -> Surface {
    let cols = f32(p.cols);
    let rows = f32(p.rows);
    let gu = u * cols;
    let gv = v * rows;
    let i = clamp(i32(floor(gu)), 0, i32(p.cols) - 1);
    let j = clamp(i32(floor(gv)), 0, i32(p.rows) - 1);
    let wu = weights(gu - f32(i));
    let du = slopes(gu - f32(i));
    let wv = weights(gv - f32(j));
    let dv = slopes(gv - f32(j));
    let per_row = i32(p.cols) + 1;
    let a = j * per_row + i;
    let b = a + 1;
    let c = a + per_row;
    let d = c + 1;
    let pa = p.pts[a * 2]; let pb = p.pts[b * 2]; let pc = p.pts[c * 2]; let pd = p.pts[d * 2];
    let va = p.pts[a * 2 + 1]; let vb = p.pts[b * 2 + 1];
    let vc = p.pts[c * 2 + 1]; let vd = p.pts[d * 2 + 1];
    let top_x = vec4<f32>(pa.x, pa.x + pa.z, pb.x - pb.z, pb.x);
    let top_y = vec4<f32>(pa.y, pa.y + pa.w, pb.y - pb.w, pb.y);
    let low_x = vec4<f32>(pc.x, pc.x + pc.z, pd.x - pd.z, pd.x);
    let low_y = vec4<f32>(pc.y, pc.y + pc.w, pd.y - pd.w, pd.y);
    let net_x = mat4x4<f32>(top_x, top_x + vec4<f32>(va.xx, vb.xx), low_x - vec4<f32>(vc.xx, vd.xx), low_x);
    let net_y = mat4x4<f32>(top_y, top_y + vec4<f32>(va.yy, vb.yy), low_y - vec4<f32>(vc.yy, vd.yy), low_y);
    let across_x = wu * net_x;
    let across_y = wu * net_y;
    var out: Surface;
    out.s = vec2<f32>(dot(across_x, wv), dot(across_y, wv));
    out.su = vec2<f32>(dot(du * net_x, wv), dot(du * net_y, wv)) * cols;
    out.sv = vec2<f32>(dot(across_x, dv), dot(across_y, dv)) * rows;
    return out;
}

fn step_to(sf: Surface, t: vec2<f32>) -> vec3<f32> {
    let f = sf.s - t;
    let det = sf.su.x * sf.sv.y - sf.su.y * sf.sv.x;
    let inv = 1.0 / det;
    return vec3<f32>(
        (f.x * sf.sv.y - f.y * sf.sv.x) * inv,
        (sf.su.x * f.y - sf.su.y * f.x) * inv,
        det);
}

fn solve(start: vec2<f32>, t: vec2<f32>) -> vec2<f32> {
    var uv = start;
    for (var k = 0u; k < p.steps; k = k + 1u) {
        let d = step_to(surface(uv.x, uv.y), t);
        if (abs(d.z) < MIN_DET) {
            break;
        }
        uv = uv - d.xy;
        if (max(abs(d.x), abs(d.y)) < SETTLED) {
            break;
        }
    }
    return uv;
}

fn past_the_grid(t: vec2<f32>) -> bool {
    for (var k = 0; k < 16; k = k + 1) {
        let e = p.edges[k];
        let at = dot(e.xy, t);
        if (at < e.z || at > e.w) {
            return true;
        }
    }
    return false;
}

fn misses(uv: vec2<f32>, t: vec2<f32>) -> f32 {
    let off = abs(surface(uv.x, uv.y).s - t) * p.frame.zw;
    return max(off.x, off.y);
}

fn on_grid(uv: vec2<f32>) -> bool {
    return uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0;
}

fn lands(uv: vec2<f32>, t: vec2<f32>) -> bool {
    return on_grid(uv) && misses(uv, t) <= MAX_RESIDUAL_PX;
}

@compute @workgroup_size(8, 8)
fn mesh_places(@builtin(global_invocation_id) gid: vec3<u32>) {
    let at = vec2<i32>(gid.xy);
    if (any(at >= vec2<i32>(textureDimensions(dst)))) {
        return;
    }
    let t = (vec2<f32>(at * APART) - p.frame.xy) / p.frame.zw;
    let uv = solve(t, t);
    var kept = vec4<f32>(UNSOLVED);
    if (all(abs(uv - 0.5) < vec2<f32>(1.0)) && misses(uv, t) <= MAX_RESIDUAL_PX) {
        let whole = round(uv * 1024.0) / 1024.0;
        kept = vec4<f32>(whole, uv - whole);
    }
    textureStore(dst, at, kept);
}

fn from_neighbours(xy: vec2<i32>, t: vec2<f32>) -> vec3<f32> {
    let c = xy / APART;
    let part = (vec2<f32>(xy - c * APART) + 0.5) / f32(APART);
    let a = textureLoad(solved, c, 0);
    let b = textureLoad(solved, c + vec2<i32>(1, 0), 0);
    let d = textureLoad(solved, c + vec2<i32>(0, 1), 0);
    let e = textureLoad(solved, c + vec2<i32>(1, 1), 0);
    if (min(min(a.x, b.x), min(d.x, e.x)) < -1.0) {
        return vec3<f32>(0.0);
    }
    let kept = mix(mix(a, b, part.x), mix(d, e, part.x), part.y);
    var uv = kept.xy + kept.zw;
    for (var k = 0; k < 3; k = k + 1) {
        let by = step_to(surface(uv.x, uv.y), t);
        let far = max(abs(by.x), abs(by.y));
        if (abs(by.z) < MIN_DET || !(far < AGREE)) {
            break;
        }
        uv = uv - by.xy;
        if (far < NEARLY) {
            return vec3<f32>(uv, select(0.0, 1.0, on_grid(uv)));
        }
    }
    return vec3<f32>(0.0);
}

@compute @workgroup_size(8, 8)
fn mesh_warp(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let ox = p.frame.x;
    let oy = p.frame.y;
    let fw = p.frame.z;
    let fh = p.frame.w;
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    let t = vec2<f32>((px - ox) / fw, (py - oy) / fh);
    let near = from_neighbours(xy, t);
    var uv = near.xy;
    var found = near.z > 0.0;
    if (!found && past_the_grid(t)) {
        textureStore(dst, xy, o * (1.0 - p.mix_amt));
        return;
    }
    if (!found) {
        uv = solve(t, t);
        found = lands(uv, t);
    }
    if (!found) {
        // From the crossing nearest the pixel, for a point dragged far.
        var best = 3.4e38;
        var bi = 0;
        for (var i = 0; i < i32(p.count); i = i + 1) {
            let q = pt(i);
            let dx = (q.x - t.x) * fw;
            let dy = (q.y - t.y) * fh;
            let d = dx * dx + dy * dy;
            if (d < best) {
                best = d;
                bi = i;
            }
        }
        let per_row = i32(p.cols) + 1;
        let c = bi % per_row;
        let r = bi / per_row;
        // Then from the crossing beside it toward the pixel, along its row
        // and along its column, for a cell squeezed until it folds.
        let q = pt(bi);
        let sc = select(-1, 1, t.x > q.x);
        let sr = select(-1, 1, t.y > q.y);
        for (var k = 0; k < 3 && !found; k = k + 1) {
            let dc = select(0, sc, k == 1);
            let dr = select(0, sr, k == 2);
            let start = vec2<f32>(
                f32(clamp(c + dc, 0, i32(p.cols))) / f32(p.cols),
                f32(clamp(r + dr, 0, i32(p.rows))) / f32(p.rows));
            uv = solve(start, t);
            found = lands(uv, t);
        }
    }
    var v4 = vec4<f32>(0.0);
    if (found) {
        var sx = ox + uv.x * fw;
        var sy = oy + uv.y * fh;
        if (abs(sx - px) < SNAP_PX && abs(sy - py) < SNAP_PX) {
            sx = px;
            sy = py;
        }
        v4 = bilinear_transparent(sx, sy, size);
    }
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v4 * p.mix_amt);
}
