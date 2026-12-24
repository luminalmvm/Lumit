
struct Light {
    pos_x: f32,
    pos_y: f32,
    r: f32,
    g: f32,
    b: f32,
    ext_x: f32,
    ext_y: f32,
    fade: f32,
};

struct Shape {
    mid: vec2<f32>,
    half: vec2<f32>,
    map: u32,
    soft: bool,
};

struct Cell {
    rgb: vec3<f32>,
    at: vec2<f32>,
    blur: vec3<f32>,
};

const MAX_SOURCES: u32 = 16u;
const SHAPE_SIDE: u32 = 16u;
const SHAPE_ROW: u32 = 31u;
const SHAPE_CELLS: u32 = 961u;

fn light_dead(l: Light) -> bool {
    return l.r <= 0.0 && l.g <= 0.0 && l.b <= 0.0;
}

fn map_start(map: u32) -> u32 {
    return 2u * MAX_SOURCES + map * SHAPE_CELLS;
}

fn shape_of(k: u32) -> Shape {
    let r = lights[MAX_SOURCES + k];
    var s: Shape;
    s.mid = vec2<f32>(r.pos_x, r.pos_y);
    s.half = vec2<f32>(r.r, r.g);
    s.map = u32(r.b);
    s.soft = r.ext_x > 0.0;
    return s;
}

fn cell_of(s: Shape, n: vec2<u32>, at: vec2<u32>) -> Cell {
    let place = vec2<u32>(2u * SHAPE_SIDE) - 2u * n + at;
    let r = lights[map_start(s.map) + place.y * SHAPE_ROW + place.x];
    var c: Cell;
    c.rgb = vec3<f32>(r.pos_x, r.pos_y, r.r);
    c.at = vec2<f32>(r.g, r.b);
    c.blur = vec3<f32>(r.ext_x, r.ext_y, r.fade);
    return c;
}
