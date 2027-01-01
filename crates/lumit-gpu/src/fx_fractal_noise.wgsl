// Fractal noise (docs/08-EFFECTS.md §3.37): the seeded multi-octave generator.
// Mirrors lumit_core::fx::cpu::fractal_noise op-for-op (§1.6: the CPU is the
// oracle); the field itself comes from fx_noise_core.wgsl, which is prepended to
// this file at compile time and is the one WGSL twin of
// lumit_core::fx::noise — shared with fx_turbdisplace.wgsl so the generator and
// the displacer cannot drift apart.
//
// A generator: it replaces the frame edge to edge and writes opaque alpha, so
// nothing of the input's colour is read. The rotation arrives as a host-computed
// cosine/sine pair and every size as a reciprocal, so this kernel runs no
// trigonometry (WGSL's is not correctly rounded) and no division. Mix 0 is the
// bit-exact identity.

struct Params {
    cos_sin_offset: vec4<f32>,       // xy = (cos, sin) of Rotation, zw = offset (raster px)
    inv_scale_z_contrast: vec4<f32>, // xy = 1 ÷ cell size, z = depth, w = Contrast ÷ 100
    brightness: f32,                 // Brightness ÷ 100
    mix_amt: f32,                    // 0..1, blended against the unprocessed input
    gain: f32,                       // Sub influence ÷ 100
    lacunarity: f32,                 // 100 ÷ Sub scaling
    seed: u32,
    octaves: u32,                    // 1..10
    cycle: i32,                      // depth loop length in cells; 0 = no loop
    flags: u32,                      // bit 0 Perlin, bit 1 Turbulent, bit 2 Invert
    base: u32,                       // Noise type, lumit_core::fx::noise::NOISE_*
    kind: u32,                       // Fractal type, lumit_core::fx::noise::FRACTAL_*
    distortion: f32,                 // in cells of the base octave; 0 = none
    _pad1: u32,
};

const NT_ROWS: u32 = 10u;

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn field_at(at: vec2<f32>) -> vec2<f32> {
    let px = at.x - p.cos_sin_offset.z;
    let py = at.y - p.cos_sin_offset.w;
    // R(−rotation) applied to the pixel offset: the field turns, not the frame.
    let qx = px * p.cos_sin_offset.x + py * p.cos_sin_offset.y;
    let qy = py * p.cos_sin_offset.x - px * p.cos_sin_offset.y;
    return vec2<f32>(qx * p.inv_scale_z_contrast.x, qy * p.inv_scale_z_contrast.y);
}

fn lay(xy: vec2<i32>, n: f32) {
    let o = textureLoad(src, xy, 0);
    let n01 = n * 0.5 + 0.5;
    var v = clamp((n01 - 0.5) * p.inv_scale_z_contrast.w + 0.5 + p.brightness, 0.0, 1.0);
    if ((p.flags & 4u) != 0u) {
        v = 1.0 - v;
    }
    let shade = vec3<f32>(v, v, v);
    let outv = o.rgb * (1.0 - p.mix_amt) + shade * p.mix_amt;
    let outa = o.a * (1.0 - p.mix_amt) + p.mix_amt;
    textureStore(dst, xy, vec4<f32>(outv, outa));
}

// What an 8x8 block shares, worked out once: a corner worked out twice can round to two cells.
var<workgroup> fs_ends: array<vec2<f32>, 4>;
var<workgroup> fs_first: array<vec2<f32>, 4>;
var<workgroup> fs_corner: array<vec3<f32>, 64>;
var<workgroup> fs_ends_two: array<vec2<f32>, 4>;
var<workgroup> fs_corner_one: array<vec3<f32>, 64>;
var<workgroup> fs_corner_two: array<vec3<f32>, 64>;
var<workgroup> fs_point: array<vec2<f32>, 64>;
var<workgroup> fs_name: array<u32, 64>;

const FS_DRIFT: u32 = 2u;
const FS_NEAR: f32 = 1.5;
const FS_FAR: f32 = 6.0;

fn fs_blend(base: u32, c: NtFour, f: vec2<f32>) -> vec3<f32> {
    if (base == NC_NOISE_PERLIN) {
        let u = nc_fade5(f.x);
        let v = nc_fade5(f.y);
        let a00 = c.c00.x * f.x + c.c00.y * f.y + c.c00.z;
        let a10 = c.c10.x * (f.x - 1.0) + c.c10.y * f.y + c.c10.z;
        let a01 = c.c01.x * f.x + c.c01.y * (f.y - 1.0) + c.c01.z;
        let a11 = c.c11.x * (f.x - 1.0) + c.c11.y * (f.y - 1.0) + c.c11.z;
        let x0 = nc_lerp1(a00, a10, u);
        let x1 = nc_lerp1(a01, a11, u);
        let g0 = c.c00.xy + (c.c10.xy - c.c00.xy) * u;
        let g1 = c.c01.xy + (c.c11.xy - c.c01.xy) * u;
        let turn = vec2<f32>(nc_fade_d(f.x) * nc_lerp1(a10 - a00, a11 - a01, v), nc_fade_d(f.y) * (x1 - x0));
        return vec3<f32>(nc_lerp1(x0, x1, v), g0 + (g1 - g0) * v + turn) * 1.1547005;
    }
    let s = f * f * (3.0 - 2.0 * f);
    var w = s;
    if (base == NC_NOISE_BLOCK) {
        w = vec2<f32>(0.0);
    } else if (base == NC_NOISE_LINEAR) {
        w = f;
    }
    let n = nc_lerp1(nc_lerp1(c.c00.z, c.c10.z, w.x), nc_lerp1(c.c01.z, c.c11.z, w.x), w.y) * 2.0 - 1.0;
    let across = nc_lerp1(c.c10.z - c.c00.z, c.c11.z - c.c01.z, s.y);
    let down = nc_lerp1(c.c01.z, c.c11.z, s.x) - nc_lerp1(c.c00.z, c.c10.z, s.x);
    return vec3<f32>(n, 2.0 * nc_smooth_d(f.x) * across, 2.0 * nc_smooth_d(f.y) * down);
}

fn fs_spline(first: u32, wide: u32, f: vec2<f32>) -> vec3<f32> {
    var rows: array<vec2<f32>, 4>;
    for (var j = 0u; j < 4u; j = j + 1u) {
        let k = first + j * wide;
        let r = vec4<f32>(fs_corner[k].z, fs_corner[k + 1u].z, fs_corner[k + 2u].z, fs_corner[k + 3u].z) * 2.0 - 1.0;
        rows[j] = vec2<f32>(nc_spline(r.x, r.y, r.z, r.w, f.x), nc_spline_d(r.x, r.y, r.z, r.w, f.x));
    }
    return vec3<f32>(nc_spline(rows[0].x, rows[1].x, rows[2].x, rows[3].x, f.y),
                     nc_spline(rows[0].y, rows[1].y, rows[2].y, rows[3].y, f.y),
                     nc_spline_d(rows[0].x, rows[1].x, rows[2].x, rows[3].x, f.y));
}

fn fs_lattice() -> u32 {
    if (p.base < NC_NOISE_CHIPS) {
        return p.base;
    }
    return select(NC_NOISE_PERLIN, NC_NOISE_LINEAR, p.base == NC_NOISE_BOX);
}

fn fs_tiles(o: u32, bend: bool) -> NcTiles {
    let z = p.inv_scale_z_contrast.z;
    if (bend) {
        return NcTiles(p.seed ^ (0x00d15700u + o) ^ o, NC_NOISE_PERLIN, 2u, p.cycle, z, 1.0, vec2<f32>(0.0));
    }
    var m = 1;
    if (p.kind == NC_DYNAMIC_PROGRESSIVE) {
        m = i32(o / 2u + 1u);
    }
    return NcTiles(p.seed, fs_lattice(), p.octaves, p.cycle * m, z * f32(m), p.lacunarity, vec2<f32>(0.7548777, 0.5698403));
}

fn fs_middle(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, d: vec2<f32>) -> vec2<f32> {
    return (min(min(a, b), min(c, d)) + max(max(a, b), max(c, d))) * 0.5;
}

fn fs_at_end(lane: u32) -> bool {
    return lane == 0u || lane == 7u || lane == 56u || lane == 63u;
}

fn fs_gather(at: vec2<f32>, lane: u32) -> vec2<f32> {
    if (fs_at_end(lane)) {
        fs_ends[(lane & 1u) + (lane >> 5u) * 2u] = at;
    }
    workgroupBarrier();
    return fs_middle(fs_ends[0], fs_ends[1], fs_ends[2], fs_ends[3]);
}

fn fs_share(at: vec2<f32>, lane: u32, first: u32, n: u32, zoom: f32, side: u32, bend: bool) {
    let mid = fs_gather(at, lane);
    let row = lane / (side * side);
    if (row < n) {
        let o = first + row;
        let t = fs_tiles(o, bend);
        let start = floor(nt_place(t, mid, o, nt_rate(t, o)) * zoom - select(3.0, 1.0, side == 4u));
        if (lane == row * side * side) {
            fs_first[row] = start;
        }
        fs_corner[lane] = nt_corner(t, o, vec2<i32>(start) + vec2<i32>(vec2<u32>(lane % side, (lane / side) % side)));
    }
    workgroupBarrier();
}

fn fs_inside(rel: vec2<f32>, low: f32, high: f32) -> bool {
    return all(rel >= vec2<f32>(low)) && all(rel <= vec2<f32>(high));
}

fn fs_alone(t: NcTiles, o: u32, whole: vec2<f32>) -> NtFour {
    let cell = vec2<i32>(whole);
    return NtFour(nt_corner(t, o, cell), nt_corner(t, o, cell + vec2<i32>(1, 0)),
                  nt_corner(t, o, cell + vec2<i32>(0, 1)), nt_corner(t, o, cell + vec2<i32>(1, 1)));
}

fn fs_four(t: NcTiles, o: u32, whole: vec2<f32>, rel: vec2<f32>, first: u32, side: u32) -> NtFour {
    if (side == 0u || !fs_inside(rel, 0.0, f32(side) - 2.0)) {
        return fs_alone(t, o, whole);
    }
    let k = first + u32(rel.y) * side + u32(rel.x);
    return NtFour(fs_corner[k], fs_corner[k + 1u], fs_corner[k + side], fs_corner[k + side + 1u]);
}

fn fs_field(t: NcTiles, o: u32, q: vec2<f32>, start: vec2<f32>) -> f32 {
    let whole = floor(q);
    return nt_blend(t.base, fs_four(t, o, whole, whole - start, 0u, 8u), q - whole);
}

fn fs_field_one(t: NcTiles, o: u32, q: vec2<f32>, start: vec2<f32>) -> f32 {
    let whole = floor(q);
    let rel = whole - start;
    if (!fs_inside(rel, 0.0, 6.0)) {
        return nt_blend(t.base, fs_alone(t, o, whole), q - whole);
    }
    let k = u32(rel.y) * 8u + u32(rel.x);
    return nt_blend(t.base, NtFour(fs_corner_one[k], fs_corner_one[k + 1u], fs_corner_one[k + 8u], fs_corner_one[k + 9u]), q - whole);
}

fn fs_field_two(t: NcTiles, o: u32, q: vec2<f32>, start: vec2<f32>) -> f32 {
    let whole = floor(q);
    let rel = whole - start;
    if (!fs_inside(rel, 0.0, 6.0)) {
        return nt_blend(t.base, fs_alone(t, o, whole), q - whole);
    }
    let k = u32(rel.y) * 8u + u32(rel.x);
    return nt_blend(t.base, NtFour(fs_corner_two[k], fs_corner_two[k + 1u], fs_corner_two[k + 8u], fs_corner_two[k + 9u]), q - whole);
}

fn fs_cells(t: NcTiles, o: u32, q: vec2<f32>, start: vec2<f32>) -> NcCells {
    let whole = floor(q);
    let rel = whole - start;
    if (!fs_inside(rel, 1.0, 6.0)) {
        return nc_cells(t.seed, o, q.x, q.y, t.z, t.cycle);
    }
    let first = (u32(rel.y) - 1u) * 8u + u32(rel.x) - 1u;
    let f = q - whole + 1.0;
    var found = NcCells(81.0, 81.0, 0u);
    for (var i = 0u; i < 9u; i = i + 1u) {
        let step = vec2<u32>(i % 3u, i / 3u);
        let k = first + step.y * 8u + step.x;
        let d = f - vec2<f32>(step) - fs_point[k];
        found = nc_nearer(found, dot(d, d), k);
    }
    return NcCells(sqrt(found.f1), sqrt(found.f2), fs_name[found.near]);
}

fn fs_beside(q: vec2<f32>, k: u32) -> vec2<f32> {
    let e = select(NC_SLOPE_STEP, -NC_SLOPE_STEP, (k & 1u) == 0u);
    return q + vec2<f32>(select(0.0, e, k == 1u || k == 2u), select(0.0, e, k >= 3u));
}

fn fs_shaped(t: NcTiles, o: u32, q: vec2<f32>, lane: u32, slope: bool) -> vec3<f32> {
    let need = nc_needs(p.base);
    let box = p.base == NC_NOISE_BOX;
    let zero = (need & 1u) != 0u || box;
    let one = (need & 2u) != 0u;
    let two = (need & 4u) != 0u;
    let cells = nc_reads_cells(p.base);
    let name_one = select(o ^ 0x100000u, o, p.base >= 28u && p.base <= 30u);
    let name_two = o ^ 0x200000u;
    let step = vec2<f32>(vec2<u32>(lane % 8u, lane / 8u));
    var start_one = vec2<f32>(0.0);
    var start_two = vec2<f32>(0.0);
    var m = 0.0;
    var l = 0.0;
    if (one || two) {
        let mid = fs_gather(q, lane);
        start_one = floor(nc_sample_at(p.base, 1u, mid.x, mid.y, 0.0, 0.0)) - 3.0;
        start_two = floor(nc_sample_at(p.base, 2u, mid.x, mid.y, 0.0, 0.0)) - 3.0;
        if (one) {
            fs_corner_one[lane] = nt_corner(t, name_one, vec2<i32>(start_one + step));
        }
        if (two) {
            fs_corner_two[lane] = nt_corner(t, name_two, vec2<i32>(start_two + step));
        }
        workgroupBarrier();
    }
    var out = vec3<f32>(0.0);
    var start = vec2<f32>(0.0);
    var start_cells = vec2<f32>(0.0);
    let reads = select(1u, 5u, slope);
    for (var k = 0u; k < reads; k = k + 1u) {
        let at = fs_beside(q, k);
        if (one) {
            m = fs_field_one(t, name_one, nc_sample_at(p.base, 1u, at.x, at.y, 0.0, 0.0), start_one);
        }
        if (two) {
            l = fs_field_two(t, name_two, nc_sample_at(p.base, 2u, at.x, at.y, 0.0, 0.0), start_two);
        }
        var spot = nc_sample_at(p.base, 0u, at.x, at.y, m, l);
        if (box) {
            spot = nc_box(at.x, at.y);
        }
        let middle = nc_cells_at(p.base, at.x, at.y, m, l);
        if (k == 0u) {
            if (fs_at_end(lane)) {
                let end = (lane & 1u) + (lane >> 5u) * 2u;
                fs_ends[end] = spot;
                fs_ends_two[end] = middle;
            }
            workgroupBarrier();
            start = floor(fs_middle(fs_ends[0], fs_ends[1], fs_ends[2], fs_ends[3])) - 3.0;
            start_cells = floor(fs_middle(fs_ends_two[0], fs_ends_two[1], fs_ends_two[2], fs_ends_two[3])) - 3.0;
            if (zero) {
                fs_corner[lane] = nt_corner(t, o, vec2<i32>(start + step));
            }
            if (cells) {
                let cell = vec2<i32>(start_cells) + vec2<i32>(step);
                let h = nc_fold(nc_fold(nc_splitmix32(t.seed ^ o ^ 0x5bd1e995u), cell.x), cell.y);
                fs_name[lane] = h;
                fs_point[lane] = nc_point(h, 0.0, 0.0, nc_phase(t.z, t.cycle));
            }
            workgroupBarrier();
        }
        var n = 0.0;
        if (zero) {
            n = fs_field(t, o, spot, start);
        }
        var v = n;
        if (!box) {
            var near = NcCells(0.0, 0.0, 0u);
            if (cells) {
                near = fs_cells(t, o, middle, start_cells);
            }
            v = nc_shape(p.base, at.x, at.y, n, m, near);
        }
        let side = select(v, -v, (k & 1u) == 0u) * (0.5 / NC_SLOPE_STEP);
        out = out + select(select(vec3<f32>(0.0, 0.0, side), vec3<f32>(0.0, side, 0.0), k < 3u), vec3<f32>(v, 0.0, 0.0), k == 0u);
    }
    return out;
}

fn fs_read(at: vec2<f32>, o: u32, freq: f32, row: u32, zoom: f32, side: u32, bend: bool) -> vec3<f32> {
    let t = fs_tiles(o, bend);
    var q = nt_place(t, at, o, freq) * zoom;
    if (p.base == NC_NOISE_BOX && !bend) {
        q = nc_box(q.x, q.y);
    }
    let whole = floor(q);
    let f = q - whole;
    let rel = whole - fs_first[row];
    if (t.base == NC_NOISE_SPLINE) {
        if (side == 8u && fs_inside(rel, 1.0, 5.0)) {
            let c = vec2<u32>(rel) - 1u;
            return fs_spline(c.y * 8u + c.x, 8u, f);
        }
        return nc_octave(NC_NOISE_SPLINE, t.seed, o, q.x, q.y, t.z, t.cycle, nc_warps(p.kind));
    }
    let c = fs_four(t, o, whole, rel, row * 16u, side);
    if (!nc_warps(p.kind)) {
        return vec3<f32>(nt_blend(t.base, c, f), 0.0, 0.0);
    }
    return fs_blend(t.base, c, f);
}

fn draw(xy: vec2<i32>, lane: u32, shaped: bool) {
    let size = vec2<i32>(textureDimensions(src));
    var at = field_at(vec2<f32>(xy) + 0.5);
    let fz = p.inv_scale_z_contrast.z;
    let turn = abs(p.cos_sin_offset.x) + abs(p.cos_sin_offset.y);
    let across = 7.0 * turn * max(p.inv_scale_z_contrast.x, p.inv_scale_z_contrast.y);
    if (p.distortion != 0.0) {
        var bend = vec2<f32>(0.0);
        if (across <= FS_NEAR) {
            fs_share(at, lane, 0u, 2u, 1.0, 4u, true);
            bend = vec2<f32>(fs_read(at, 0u, 1.0, 0u, 1.0, 4u, true).x,
                             fs_read(at, 1u, 1.0, 1u, 1.0, 4u, true).x);
        } else {
            bend = vec2<f32>(nc_perlin3(p.seed, 0x00d15700u, at.x, at.y, fz, p.cycle),
                             nc_perlin3(p.seed, 0x00d15701u, at.x, at.y, fz, p.cycle));
        }
        at = at + p.distortion * bend;
    }
    var sum = NcSum(0.0, 0.0, 0.0, 1.0);
    let octaves = clamp(p.octaves, 1u, 10u);
    let warping = nc_warps(p.kind);
    var zoom = 1.0;
    var many = false;
    if (shaped) {
        zoom = nc_sample_at(p.base, 0u, 1.0, 0.0, 0.0, 0.0).x;
        many = warping || nc_reads_cells(p.base) || (nc_needs(p.base) != 1u && p.base != NC_NOISE_BOX);
        zoom = select(zoom, 1.0, many || p.base == NC_NOISE_BOX);
    }
    let wide = across * zoom * (1.0 + p.distortion);
    var most = 4u;
    if (p.base == NC_NOISE_SPLINE || many) {
        most = 0u;
    } else if (warping) {
        most = FS_DRIFT;
    }
    var amp = 1.0;
    var freq = 1.0;
    for (var o = 0u; o < octaves;) {
        var n = 0u;
        for (var f = freq; n < min(most, octaves - o) && wide * f <= FS_NEAR; f = f * p.lacunarity) {
            n = n + 1u;
        }
        var side = 4u;
        if (n == 0u) {
            n = 1u;
            side = select(0u, 8u, wide * freq <= FS_FAR);
        }
        if (side != 0u && !many) {
            fs_share(at, lane, o, n, zoom, side, false);
        }
        for (var i = 0u; i < n; i = i + 1u) {
            var v: vec3<f32>;
            if (many) {
                let t = fs_tiles(o, false);
                let q = nt_place(t, at, o, freq);
                if (side == 0u) {
                    v = nc_octave(p.base, t.seed, o, q.x, q.y, t.z, t.cycle, warping);
                } else {
                    v = fs_shaped(t, o, q, lane, warping);
                }
            } else {
                v = fs_read(at, o, freq, i, zoom, side, false);
                if (shaped && p.base != NC_NOISE_BOX) {
                    v.x = nc_shape(p.base, 0.0, 0.0, v.x, 0.0, NcCells(0.0, 0.0, 0u));
                }
            }
            nc_add(&sum, p.kind, v.x, amp);
            if (warping) {
                let s = amp / freq;
                let turned = vec2<f32>(-v.z, v.y);
                if (p.kind == NC_DYNAMIC_TWIST) {
                    at = at + NC_WARP_TWIST * turned * s;
                } else if (p.kind == NC_SWIRLY) {
                    at = at + NC_WARP_SWIRLY * turned * s;
                } else if (p.kind == NC_SMEARY) {
                    if (o == 0u) {
                        at = at + NC_WARP_SMEARY * v.yz;
                    }
                } else {
                    at = at + NC_WARP_DYNAMIC * v.yz * s;
                }
            }
            amp = amp * p.gain;
            freq = freq * p.lacunarity;
            o = o + 1u;
        }
    }
    if (xy.x < size.x && xy.y < size.y) {
        lay(xy, nc_total(sum, p.kind));
    }
}

@compute @workgroup_size(8, 8)
fn fractal_noise(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    draw(vec2<i32>(gid.xy), lane, false);
}

@compute @workgroup_size(8, 8)
fn fractal_shaped(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    draw(vec2<i32>(gid.xy), lane, true);
}

@compute @workgroup_size(8, 8)
fn fractal_alone(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let field = FractalField(p.seed, p.octaves, p.gain, p.lacunarity, p.flags & 3u, p.cycle);
    var at = field_at(vec2<f32>(xy) + 0.5);
    let fz = p.inv_scale_z_contrast.z;
    if (p.distortion != 0.0) {
        let dx = nc_perlin3(p.seed, 0x00d15700u, at.x, at.y, fz, p.cycle);
        let dy = nc_perlin3(p.seed, 0x00d15701u, at.x, at.y, fz, p.cycle);
        at = at + p.distortion * vec2<f32>(dx, dy);
    }
    lay(xy, nc_fractal_typed(field, p.base, p.kind, at.x, at.y, fz));
}

@compute @workgroup_size(8, 8)
fn fractal_tiles(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let tiles = NcTiles(p.seed, p.base, p.octaves, p.cycle, p.inv_scale_z_contrast.z, p.lacunarity,
                        vec2<f32>(0.7548777, 0.5698403));
    let low = vec2<f32>(tile.xy * 8u) + 0.5;
    let a = field_at(low);
    let b = field_at(low + vec2<f32>(7.0, 0.0));
    let c = field_at(low + vec2<f32>(0.0, 7.0));
    let d = field_at(low + 7.0);
    nt_fill(tiles, 0u, lane, min(min(a, b), min(c, d)), max(max(a, b), max(c, d)));
    workgroupBarrier();
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let at = field_at(vec2<f32>(xy) + 0.5);
    var sum = NcSum(0.0, 0.0, 0.0, 1.0);
    var amp = 1.0;
    var freq = 1.0;
    let octaves = clamp(p.octaves, 1u, 10u);
    for (var o = 0u; o < octaves; o = o + 1u) {
        let spot = nt_spot(0u, o, nt_place(tiles, at, o, freq));
        nc_add(&sum, p.kind, nt_blend(p.base, nt_four(tiles, 0u, o, spot), spot.f), amp);
        amp = amp * p.gain;
        freq = freq * p.lacunarity;
    }
    lay(xy, nc_total(sum, p.kind));
}
