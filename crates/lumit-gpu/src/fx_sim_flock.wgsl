const CELLS_SIDE: i32 = 64;
const CELL_WORDS: u32 = 7u;
const CELL_PLACE: f32 = 1023.0;

fn sim_cell(c: vec3<i32>) -> u32 {
    let m = ((c % CELLS_SIDE) + CELLS_SIDE) % CELLS_SIDE;
    return (u32(m.x) + u32(m.y) * 64u + u32(m.z) * 4096u) * CELL_WORDS;
}

fn sim_cell_speed(vel: vec3<f32>, unit: f32) -> vec3<i32> {
    return vec3<i32>(clamp(vel * unit, vec3<f32>(-1023.0), vec3<f32>(1023.0)));
}

fn sim_flock_put(at: vec3<f32>, vel: vec3<f32>, r: f32, unit: f32) {
    let g = at / r;
    let f = floor(g);
    let c = sim_cell(vec3<i32>(f));
    let place = vec3<i32>((g - f) * CELL_PLACE);
    let speed = sim_cell_speed(vel, unit);
    atomicAdd(&cells[c], 1);
    atomicAdd(&cells[c + 1u], place.x);
    atomicAdd(&cells[c + 2u], place.y);
    atomicAdd(&cells[c + 3u], place.z);
    atomicAdd(&cells[c + 4u], speed.x);
    atomicAdd(&cells[c + 5u], speed.y);
    atomicAdd(&cells[c + 6u], speed.z);
}

fn sim_steer(at: vec3<f32>, vel: vec3<f32>, r: f32, unit: f32, ways: vec3<f32>) -> vec3<f32> {
    let home = vec3<i32>(floor(at / r));
    var push = vec3<f32>(0.0, 0.0, 0.0);
    var speed = vec3<f32>(0.0, 0.0, 0.0);
    var mid = vec3<f32>(0.0, 0.0, 0.0);
    var total = 0.0;
    for (var z = -1; z <= 1; z = z + 1) {
        for (var y = -1; y <= 1; y = y + 1) {
            for (var x = -1; x <= 1; x = x + 1) {
                let c = home + vec3<i32>(x, y, z);
                let w = sim_cell(c);
                var n = f32(atomicLoad(&cells[w]));
                var place = vec3<f32>(
                    f32(atomicLoad(&cells[w + 1u])),
                    f32(atomicLoad(&cells[w + 2u])),
                    f32(atomicLoad(&cells[w + 3u])),
                );
                var moving = vec3<f32>(
                    f32(atomicLoad(&cells[w + 4u])),
                    f32(atomicLoad(&cells[w + 5u])),
                    f32(atomicLoad(&cells[w + 6u])),
                );
                if (x == 0 && y == 0 && z == 0) {
                    let g = at / r;
                    let own = vec3<f32>(vec3<i32>((g - floor(g)) * CELL_PLACE));
                    n = n - 1.0;
                    place = place - own;
                    moving = moving - vec3<f32>(sim_cell_speed(vel, unit));
                }
                if (n <= 0.0) {
                    continue;
                }
                let middle = (vec3<f32>(c) + place / (n * CELL_PLACE)) * r;
                let d = at - middle;
                let len = length(d);
                if (len >= r * 1.5) {
                    continue;
                }
                if (len > 1e-3) {
                    push = push + d * n * max(1.0 - len / r, 0.0) / len;
                }
                speed = speed + moving / unit;
                mid = mid + middle * n;
                total = total + n;
            }
        }
    }
    if (total <= 0.0) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    const STEER: f32 = 4.0;
    return ways.x * STEER * STEER * r / total * push
        + ways.y * 2.0 * STEER * (speed / total - vel)
        + ways.z * 0.1 * STEER * STEER * (mid / total - at);
}
