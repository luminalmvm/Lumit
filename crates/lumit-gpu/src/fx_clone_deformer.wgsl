struct Params {
    size: vec2<u32>,
    flags: u32,
    operation: u32,
    align: vec2<u32>,
    to: vec2<f32>,
    shift: vec2<f32>,
    other_at: vec2<i32>,
    radius: f32,
    mix: f32,
    other_size: vec2<u32>,
};

const EDGE: u32 = 1u;
const EDGE_GIVEN: u32 = 2u;
const EDGE_FINISHED: u32 = 4u;
const OTHER: u32 = 8u;
const OTHER_EDGE: u32 = 16u;
const ALIGN: u32 = 32u;
const SHIFT_GIVEN: u32 = 64u;
const ROUND: u32 = 128u;

const FAR: f32 = 1e30;
const FARTHEST: f32 = 1e20;
const NONE: u32 = 0xffffffffu;

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var other: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> edge: array<f32>;
@group(0) @binding(4) var<storage, read> other_edge: array<f32>;
@group(0) @binding(5) var<storage, read_write> near: array<f32>;
@group(0) @binding(6) var<storage, read_write> half_way: array<f32>;
@group(0) @binding(7) var<storage, read_write> hull: array<u32>;
@group(0) @binding(7) var<storage, read_write> widest: array<atomic<u32>>;
@group(0) @binding(8) var<storage, read_write> labels: array<atomic<u32>>;
@group(0) @binding(9) var<storage, read_write> bounds: array<atomic<u32>, 4>;
@group(0) @binding(10) var dst: texture_storage_2d<rgba16float, write>;

fn top_bit(bits: u32) -> u32 {
    return 31u - countLeadingZeros(bits);
}

fn has(flag: u32) -> bool {
    return (u.flags & flag) != 0u;
}

fn index_of(p: vec2<u32>) -> u32 {
    return p.y * u.size.x + p.x;
}

fn covered(p: vec2<u32>) -> f32 {
    if has(EDGE_GIVEN) {
        return edge[index_of(p)];
    }
    return textureLoad(src, p, 0).a;
}

var<workgroup> low_x: atomic<u32>;
var<workgroup> low_y: atomic<u32>;
var<workgroup> high_x: atomic<u32>;
var<workgroup> high_y: atomic<u32>;

@compute @workgroup_size(16, 16)
fn measure(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    if local == 0u {
        atomicStore(&low_x, NONE);
        atomicStore(&low_y, NONE);
        atomicStore(&high_x, 0u);
        atomicStore(&high_y, 0u);
    }
    workgroupBarrier();
    if all(id.xy < u.size) && textureLoad(src, id.xy, 0).a > 1.0 / 512.0 {
        atomicMin(&low_x, id.x);
        atomicMin(&low_y, id.y);
        atomicMax(&high_x, id.x + 1u);
        atomicMax(&high_y, id.y + 1u);
    }
    workgroupBarrier();
    if local == 0u && atomicLoad(&high_x) > 0u {
        atomicMin(&bounds[0], atomicLoad(&low_x));
        atomicMin(&bounds[1], atomicLoad(&low_y));
        atomicMax(&bounds[2], atomicLoad(&high_x));
        atomicMax(&bounds[3], atomicLoad(&high_y));
    }
}

var<workgroup> marks: array<atomic<u32>, 2>;

@compute @workgroup_size(2, 32)
fn seeds(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    if local.y == 0u {
        atomicStore(&marks[local.x], 0u);
    }
    workgroupBarrier();
    if all(id.xy < u.size) {
        let inside = covered(id.xy) >= 0.5;
        near[index_of(id.xy)] = select(0.0, FAR, inside);
        if !inside {
            atomicOr(&marks[local.x], 1u << local.y);
        }
    }
    workgroupBarrier();
    if local.y == 0u && all(id.xy < u.size) {
        atomicStore(&labels[id.y / 32u * u.size.x + id.x], atomicLoad(&marks[local.x]));
    }
}

fn value_at(rows: bool, i: u32) -> f32 {
    if rows {
        return half_way[i];
    }
    return near[i];
}

fn put_at(rows: bool, i: u32, v: f32) {
    if rows {
        near[i] = v;
    } else {
        half_way[i] = v;
    }
}

fn meet(q: u32, fq: f32, p: u32, fp: f32) -> f32 {
    return ((fq + f32(q * q)) - (fp + f32(p * p))) / (2.0 * (f32(q) - f32(p)));
}

fn envelope(rows: bool, line: u32) {
    let n = select(u.size.y, u.size.x, rows);
    let lines = select(u.size.x, u.size.y, rows);
    if line >= lines {
        return;
    }
    var held = 0u;
    var top = 0u;
    var f_top = 0.0;
    var since = -FAR;
    for (var q = 0u; q < n; q++) {
        let fq = value_at(rows, q * lines + line);
        if fq > FARTHEST {
            continue;
        }
        var starts = -FAR;
        while held > 0u {
            starts = meet(q, fq, top, f_top);
            if starts > since || held == 1u {
                break;
            }
            held--;
            top = hull[(held - 1u) * lines + line];
            f_top = value_at(rows, top * lines + line);
            since = -FAR;
            if held > 1u {
                let under = hull[(held - 2u) * lines + line];
                since = meet(top, f_top, under, value_at(rows, under * lines + line));
            }
        }
        hull[held * lines + line] = q;
        held++;
        top = q;
        f_top = fq;
        since = starts;
    }
    if held == 0u {
        for (var q = 0u; q < n; q++) {
            put_at(rows, line * n + q, FAR);
        }
        return;
    }
    var at = 0u;
    var p = hull[line];
    var fp = value_at(rows, p * lines + line);
    var next = p;
    var f_next = fp;
    if held > 1u {
        next = hull[lines + line];
        f_next = value_at(rows, next * lines + line);
    }
    for (var q = 0u; q < n; q++) {
        var away = f32(q) - f32(p);
        var best = away * away + fp;
        while at + 1u < held {
            away = f32(q) - f32(next);
            let there = away * away + f_next;
            if there > best {
                break;
            }
            best = there;
            p = next;
            fp = f_next;
            at++;
            if at + 1u < held {
                next = hull[(at + 1u) * lines + line];
                f_next = value_at(rows, next * lines + line);
            }
        }
        put_at(rows, line * n + q, best);
    }
}

@compute @workgroup_size(64)
fn columns(@builtin(global_invocation_id) id: vec3<u32>) {
    envelope(false, id.x);
}

@compute @workgroup_size(64)
fn rows(@builtin(global_invocation_id) id: vec3<u32>) {
    envelope(true, id.x);
}

fn search(rows: bool, p: vec2<u32>, least: f32) {
    if any(p >= u.size) {
        return;
    }
    let n = select(u.size.y, u.size.x, rows);
    let lines = select(u.size.x, u.size.y, rows);
    let q = select(p.y, p.x, rows);
    let line = select(p.x, p.y, rows);
    let span = u32(ceil(u.radius)) + 2u;
    var best = value_at(rows, q * lines + line);
    for (var k = 1u; k <= span; k++) {
        let away = f32(k * k);
        if away + least >= best {
            break;
        }
        if q >= k {
            best = min(best, value_at(rows, (q - k) * lines + line) + away);
        }
        if q + k < n {
            best = min(best, value_at(rows, (q + k) * lines + line) + away);
        }
    }
    put_at(rows, line * n + q, best);
}

fn nearest_mark(x: u32, y: u32, span: u32) -> u32 {
    var best = NONE;
    var word = y / 32u;
    var bits = atomicLoad(&labels[word * u.size.x + x]) & ((2u << (y % 32u)) - 1u);
    while bits == 0u && word > 0u && y - word * 32u < span {
        word--;
        bits = atomicLoad(&labels[word * u.size.x + x]);
    }
    if bits != 0u {
        best = y - word * 32u - top_bit(bits);
    }
    word = y / 32u;
    bits = atomicLoad(&labels[word * u.size.x + x]) & ~((1u << (y % 32u)) - 1u);
    while bits == 0u && word * 32u + 32u < u.size.y && word * 32u + 31u < y + span {
        word++;
        bits = atomicLoad(&labels[word * u.size.x + x]);
    }
    if bits != 0u {
        best = min(best, word * 32u + firstTrailingBit(bits) - y);
    }
    return best;
}

@compute @workgroup_size(32, 2)
fn near_columns(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    if local.x == 0u {
        atomicStore(&marks[local.y], 0u);
    }
    workgroupBarrier();
    if all(id.xy < u.size) {
        let span = u32(ceil(u.radius)) + 2u;
        let away = nearest_mark(id.x, id.y, span);
        if away <= span {
            atomicOr(&marks[local.y], 1u << local.x);
        }
        half_way[id.x * u.size.y + id.y] = select(FAR, f32(away * away), away <= span);
    }
    workgroupBarrier();
    if local.x == 0u && all(id.xy < u.size) {
        let across = (u.size.x + 31u) / 32u;
        atomicStore(&widest[id.y * across + id.x / 32u], atomicLoad(&marks[local.y]));
    }
}

@compute @workgroup_size(8, 8)
fn near_rows(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.size) {
        return;
    }
    let span = u32(ceil(u.radius)) + 2u;
    let across = (u.size.x + 31u) / 32u;
    let last = min(id.x + span, u.size.x - 1u) / 32u;
    var some = 0u;
    for (var word = (id.x - min(id.x, span)) / 32u; word <= last; word++) {
        some |= atomicLoad(&widest[id.y * across + word]);
    }
    if some == 0u {
        near[index_of(id.xy)] = FAR;
        return;
    }
    search(true, id.xy, 0.0);
}

@compute @workgroup_size(8, 8)
fn disc_columns(@builtin(global_invocation_id) id: vec3<u32>) {
    search(false, id.xy, -(u.radius + 1.0) * (u.radius + 1.0));
}

@compute @workgroup_size(8, 8)
fn disc_rows(@builtin(global_invocation_id) id: vec3<u32>) {
    search(true, id.xy, -(u.radius + 1.0) * (u.radius + 1.0));
}

const RUN: u32 = 64u;

@compute @workgroup_size(64)
fn runs(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_index) local: u32) {
    if local < 2u {
        atomicStore(&marks[local], 0u);
    }
    workgroupBarrier();
    let i = index_of(id.xy);
    let inside = all(id.xy < u.size) && near[i] > 0.0;
    let word = local / 32u;
    let bit = local % 32u;
    if !inside {
        atomicOr(&marks[word], 1u << bit);
    }
    workgroupBarrier();
    if any(id.xy >= u.size) {
        return;
    }
    var start = 0u;
    let gaps = atomicLoad(&marks[word]) & ((1u << bit) - 1u);
    let before = atomicLoad(&marks[0]);
    if gaps != 0u {
        start = word * 32u + top_bit(gaps) + 1u;
    } else if word == 1u && before != 0u {
        start = top_bit(before) + 1u;
    }
    atomicStore(&labels[i], select(NONE, i - local + start, inside));
    atomicStore(&widest[i], 0u);
}

fn root(i: u32) -> u32 {
    var before = i;
    var at = atomicLoad(&labels[i]);
    loop {
        let next = atomicLoad(&labels[at]);
        if next == at {
            break;
        }
        atomicMin(&labels[before], next);
        before = at;
        at = next;
    }
    return at;
}

fn join(i: u32, j: u32) {
    var a = root(i);
    var b = root(j);
    while a != b {
        let high = max(a, b);
        let low = min(a, b);
        let was = atomicMin(&labels[high], low);
        if was == high {
            return;
        }
        a = root(was);
        b = root(low);
    }
}

@compute @workgroup_size(8, 8)
fn merge(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.size) {
        return;
    }
    let i = index_of(id.xy);
    if near[i] <= 0.0 {
        return;
    }
    let west = id.x > 0u;
    let east = id.x + 1u < u.size.x;
    let w = west && near[i - select(0u, 1u, west)] > 0.0;
    if w && id.x % RUN == 0u {
        join(i, i - 1u);
    }
    if id.y == 0u {
        return;
    }
    let above = i - u.size.x;
    let nw = west && near[above - select(0u, 1u, west)] > 0.0;
    if near[above] > 0.0 {
        if !(w && nw) {
            join(i, above);
        }
        return;
    }
    if nw && !w {
        join(i, above - 1u);
    }
    if east && near[above + 1u] > 0.0 && near[i + 1u] <= 0.0 {
        join(i, above + 1u);
    }
}

@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.size) {
        return;
    }
    let i = index_of(id.xy);
    let d = near[i];
    if d <= 0.0 {
        return;
    }
    let r = root(i);
    atomicStore(&labels[i], r);
    let further = (id.x > 0u && near[i - min(i, 1u)] > d)
        || (id.x + 1u < u.size.x && near[i + 1u] > d)
        || (id.y > 0u && near[i - min(i, u.size.x)] > d)
        || (id.y + 1u < u.size.y && near[i + u.size.x] > d);
    if !further {
        let far = u32(min(d, 4e9));
        if atomicLoad(&widest[r]) < far {
            atomicMax(&widest[r], far);
        }
    }
}

@compute @workgroup_size(8, 8)
fn centres(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.size) {
        return;
    }
    let i = index_of(id.xy);
    let d = near[i];
    var r = u.radius;
    var reach = FAR;
    if d > 0.0 {
        let most = f32(atomicLoad(&widest[atomicLoad(&labels[i])]));
        let inside = sqrt(min(d, most));
        r = min(u.radius, sqrt(most) - 0.5);
        if inside - 0.5 >= r {
            reach = -(r + 1.0) * (r + 1.0);
        }
    }
    near[i] = reach;
    atomicStore(&labels[i], bitcast<u32>(r));
}

fn picture(p: vec2<i32>) -> vec4<f32> {
    if any(p < vec2<i32>(0)) || any(p >= vec2<i32>(u.size)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(src, p, 0);
}

fn shifted(p: vec2<i32>, d: vec2<f32>) -> vec4<f32> {
    let whole = floor(d);
    let a = d - whole;
    let s = p - vec2<i32>(whole);
    let top = picture(s) * (1.0 - a.x) + picture(s - vec2<i32>(1, 0)) * a.x;
    let bottom =
        picture(s - vec2<i32>(0, 1)) * (1.0 - a.x) + picture(s - vec2<i32>(1, 1)) * a.x;
    return top * (1.0 - a.y) + bottom * a.y;
}

fn side(choice: u32, low: f32, high: f32, to: f32) -> f32 {
    if choice == 1u {
        return to - low;
    }
    if choice == 2u {
        return to - (low + high) * 0.5;
    }
    return select(0.0, to - high, choice == 3u);
}

fn moved_by() -> vec2<f32> {
    if has(SHIFT_GIVEN) {
        return u.shift;
    }
    let low = vec2<u32>(atomicLoad(&bounds[0]), atomicLoad(&bounds[1]));
    let high = vec2<u32>(atomicLoad(&bounds[2]), atomicLoad(&bounds[3]));
    if high.x == 0u {
        return vec2<f32>(0.0);
    }
    let l = vec2<f32>(low);
    let h = vec2<f32>(high);
    return vec2<f32>(
        side(u.align.x, l.x, h.x, u.to.x),
        side(u.align.y, l.y, h.y, u.to.y),
    );
}

fn rounded(i: u32, a: f32) -> f32 {
    if u.radius <= 0.5 {
        return a;
    }
    let r = max(bitcast<f32>(atomicLoad(&labels[i])), 0.5);
    return min(a, clamp(0.5 - near[i] / (2.0 * (r + 1.0)), 0.0, 1.0));
}

@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.size) {
        return;
    }
    let i = index_of(id.xy);
    let p = vec2<i32>(id.xy);
    let before = textureLoad(src, id.xy, 0);
    var px = before;
    if has(ALIGN) {
        let d = moved_by();
        if any(d != vec2<f32>(0.0)) {
            px = shifted(p, d);
        }
    }
    var c = px.a;
    if has(EDGE_GIVEN) {
        c = edge[i];
    }
    if has(ROUND) {
        let r = rounded(i, c);
        if !has(EDGE) {
            px *= select(0.0, r / max(c, 1e-6), c > 1e-5);
        }
        c = r;
    }
    if has(OTHER) {
        let q = p - u.other_at;
        var y = vec4<f32>(0.0);
        if all(q >= vec2<i32>(0)) && all(q < vec2<i32>(u.other_size)) {
            y = textureLoad(other, q, 0);
        }
        var o = y.a;
        if has(OTHER_EDGE) {
            o = other_edge[i];
        }
        let x = px;
        switch u.operation {
            case 0u: {
                px = x + y * (1.0 - x.a);
                c = c + o * (1.0 - c);
            }
            case 1u: {
                px = x * (1.0 - y.a);
                c = c * (1.0 - o);
            }
            case 2u: {
                px = x * y.a;
                c = c * o;
            }
            case 3u: {
                px = x * (1.0 - y.a) + y * (1.0 - x.a);
                c = c + o - 2.0 * c * o;
            }
            default: {
                px = y * (1.0 - x.a);
                c = o * (1.0 - c);
            }
        }
    }
    if has(EDGE) {
        if has(EDGE_FINISHED) {
            c = edge[i];
        }
        let a = px.a;
        if a > 1e-5 {
            let to = clamp(c, 0.0, 1.0);
            px = vec4<f32>(px.rgb * (to / a), to);
        } else {
            px = vec4<f32>(0.0);
        }
    }
    if u.mix < 1.0 {
        px = before + (px - before) * u.mix;
    }
    textureStore(dst, p, px);
}
