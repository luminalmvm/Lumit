struct NcTiles {
    seed: u32,
    base: u32,
    octaves: u32,
    cycle: i32,
    z: f32,
    lacunarity: f32,
    shift: vec2<f32>,
};

const NT_SIDE: i32 = 4;
const NT_CORNERS: u32 = 16u;
var<workgroup> nt_first: array<vec3<i32>, NT_ROWS>;
var<workgroup> nt_corners: array<vec3<f32>, NT_ROWS * NT_CORNERS>;

fn nt_place(t: NcTiles, at: vec2<f32>, o: u32, freq: f32) -> vec2<f32> {
    return at * freq + f32(o) * t.shift;
}

fn nt_layer(base: u32, h: u32, dz: f32) -> vec3<f32> {
    if (base != NC_NOISE_PERLIN) {
        return vec3<f32>(0.0, 0.0, nc_unit(h));
    }
    let idx = h % 12u;
    let a = 1.0 - 2.0 * f32(idx & 1u);
    let b = 1.0 - f32(idx & 2u);
    if (idx < 4u) {
        return vec3<f32>(a, b, 0.0);
    }
    if (idx < 8u) {
        return vec3<f32>(a, 0.0, b * dz);
    }
    return vec3<f32>(0.0, a, b * dz);
}

fn nt_corner(t: NcTiles, o: u32, cell: vec2<i32>) -> vec3<f32> {
    let zf = floor(t.z);
    let fz = t.z - zf;
    let h = nc_fold(nc_fold(nc_splitmix32(t.seed ^ o), cell.x), cell.y);
    let near = nt_layer(t.base, nc_fold(h, nc_wrap_z(i32(zf), t.cycle)), fz);
    if (fz == 0.0) {
        return near;
    }
    let far = nt_layer(t.base, nc_fold(h, nc_wrap_z(i32(zf) + 1, t.cycle)), fz - 1.0);
    return near + (far - near) * select(nc_smooth3(fz), nc_fade5(fz), t.base == NC_NOISE_PERLIN);
}

fn nt_rate(t: NcTiles, o: u32) -> f32 {
    var freq = 1.0;
    for (var i = 0u; i < o; i = i + 1u) {
        freq = freq * t.lacunarity;
    }
    return freq;
}

fn nt_fill(t: NcTiles, slot: u32, lane: u32, least: vec2<f32>, most: vec2<f32>) {
    nt_fill_slots(t, t.seed, slot, 1u, lane, least, most);
}

fn nt_fill_slots(t: NcTiles, second: u32, slot: u32, slots: u32, lane: u32, least: vec2<f32>, most: vec2<f32>) {
    let octaves = clamp(t.octaves, 1u, 10u);
    if (lane < octaves) {
        let freq = nt_rate(t, lane);
        let start = floor(nt_place(t, least, lane, freq));
        let held = all(floor(nt_place(t, most, lane, freq)) - start < vec2<f32>(f32(NT_SIDE - 1)));
        for (var i = 0u; i < slots; i = i + 1u) {
            nt_first[(slot + i) * 10u + lane] = vec3<i32>(vec2<i32>(start), i32(held));
        }
    }
    var three = 0u;
    var wide = max(most.x - least.x, most.y - least.y);
    while (three < octaves && wide < 0.999) {
        three = three + 1u;
        wide = wide * t.lacunarity;
    }
    let few = three * slots * 9u;
    let all_of = few + (octaves - three) * slots * NT_CORNERS;
    for (var i = lane; i < all_of; i = i + 64u) {
        var row = i / 9u;
        var k = i - row * 9u;
        var step = vec2<u32>(k % 3u, k / 3u);
        var first = 0u;
        if (i >= few) {
            row = (i - few) / NT_CORNERS;
            k = (i - few) % NT_CORNERS;
            step = vec2<u32>(k % 4u, k / 4u);
            first = three;
        }
        let o = first + (row >> (slots - 1u));
        let i_slot = row & (slots - 1u);
        var mine = t;
        if (i_slot == 1u) {
            mine.seed = second;
        }
        let freq = nt_rate(t, o);
        let start = floor(nt_place(t, least, o, freq));
        let held = all(floor(nt_place(t, most, o, freq)) - start < vec2<f32>(f32(NT_SIDE - 1)));
        if (held) {
            nt_corners[((slot + i_slot) * 10u + o) * NT_CORNERS + step.y * u32(NT_SIDE) + step.x] = nt_corner(mine, o, vec2<i32>(start) + vec2<i32>(step));
        }
    }
}

struct NtSpot {
    cell: vec2<i32>,
    f: vec2<f32>,
    k: i32,
};

struct NtFour {
    c00: vec3<f32>,
    c10: vec3<f32>,
    c01: vec3<f32>,
    c11: vec3<f32>,
};

fn nt_spot(slot: u32, o: u32, q: vec2<f32>) -> NtSpot {
    let whole = floor(q);
    let cell = vec2<i32>(whole);
    let start = nt_first[slot * 10u + o];
    let rel = cell - start.xy;
    let held = start.z == 1 && all(rel >= vec2<i32>(0)) && all(rel < vec2<i32>(NT_SIDE - 1));
    return NtSpot(cell, q - whole, select(-1, rel.y * NT_SIDE + rel.x, held));
}

fn nt_four(t: NcTiles, slot: u32, o: u32, s: NtSpot) -> NtFour {
    if (s.k >= 0) {
        let k = (slot * 10u + o) * NT_CORNERS + u32(s.k);
        return NtFour(nt_corners[k], nt_corners[k + 1u], nt_corners[k + 4u], nt_corners[k + 5u]);
    }
    return NtFour(nt_corner(t, o, s.cell),
                  nt_corner(t, o, s.cell + vec2<i32>(1, 0)),
                  nt_corner(t, o, s.cell + vec2<i32>(0, 1)),
                  nt_corner(t, o, s.cell + vec2<i32>(1, 1)));
}

fn nt_blend(base: u32, c: NtFour, f: vec2<f32>) -> f32 {
    if (base == NC_NOISE_PERLIN) {
        let u = nc_fade5(f.x);
        let x0 = nc_lerp1(c.c00.x * f.x + c.c00.y * f.y + c.c00.z,
                          c.c10.x * (f.x - 1.0) + c.c10.y * f.y + c.c10.z, u);
        let x1 = nc_lerp1(c.c01.x * f.x + c.c01.y * (f.y - 1.0) + c.c01.z,
                          c.c11.x * (f.x - 1.0) + c.c11.y * (f.y - 1.0) + c.c11.z, u);
        return nc_lerp1(x0, x1, nc_fade5(f.y)) * 1.1547005;
    }
    var w = f * f * (3.0 - 2.0 * f);
    if (base == NC_NOISE_BLOCK) {
        w = vec2<f32>(0.0);
    } else if (base == NC_NOISE_LINEAR) {
        w = f;
    }
    return nc_lerp1(nc_lerp1(c.c00.z, c.c10.z, w.x), nc_lerp1(c.c01.z, c.c11.z, w.x), w.y) * 2.0 - 1.0;
}

fn nt_fractal(t: NcTiles, slot: u32, at: vec2<f32>, gain: f32, folded: bool) -> f32 {
    var n = 0.0;
    var norm = 0.0;
    var amp = 1.0;
    var freq = 1.0;
    let octaves = clamp(t.octaves, 1u, 10u);
    for (var o = 0u; o < octaves; o = o + 1u) {
        let spot = nt_spot(slot, o, nt_place(t, at, o, freq));
        let v = nt_blend(t.base, nt_four(t, slot, o, spot), spot.f);
        n = n + select(v, abs(v) * 2.0 - 1.0, folded) * amp;
        norm = norm + amp;
        amp = amp * gain;
        freq = freq * t.lacunarity;
    }
    return n / max(norm, 1e-6);
}
