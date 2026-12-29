struct Shape {
  width: u32,
  height: u32,
  stride: u32,
  across: u32,
  luma: vec4<i32>,
  blue: vec4<i32>,
  red: vec4<i32>,
}

@group(0) @binding(0) var<uniform> shape: Shape;
@group(0) @binding(1) var<storage, read> pixels: array<u32>;
@group(0) @binding(2) var<storage, read_write> planes: array<u32>;

fn pixel(x: u32, y: u32) -> vec3<i32> {
  let p = pixels[y * shape.stride + min(x, shape.width - 1u)];
  return vec3<i32>(vec3<u32>(p, p >> 8u, p >> 16u) & vec3<u32>(255u));
}

fn luma(p: vec3<i32>) -> u32 {
  let y = ((dot(shape.luma.xyz, p) + 524544) >> 9u) * 2;
  return u32(clamp((y + 64) >> 7u, 0, 255));
}

fn chroma(pair: vec3<i32>) -> vec2<i32> {
  let c = vec2<i32>(dot(shape.blue.xyz, pair), dot(shape.red.xyz, pair));
  return min(((c + vec2<i32>(8389120)) >> vec2<u32>(10u)) * 2, vec2<i32>(32767));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
  let rows = shape.height / 2u;
  if id.x >= shape.across || id.y >= rows {
    return;
  }
  let y = id.y * 2u;
  let first = id.y == 0u;
  let last = id.y + 1u == rows;
  let above = select(y - 1u, 0u, first);
  let below = select(y + 2u, y + 1u, last);
  let taps = vec4<i32>(
    select(512, 0, first),
    select(1536, 2048, first),
    select(1536, 2048, last),
    select(512, 0, last),
  );
  var top = vec2<u32>(0u);
  var bottom = vec2<u32>(0u);
  var blue = 0u;
  var red = 0u;
  for (var i = 0u; i < 4u; i += 1u) {
    let x = id.x * 8u + i * 2u;
    let a = pixel(x, y);
    let b = pixel(x + 1u, y);
    let c = pixel(x, y + 1u);
    let d = pixel(x + 1u, y + 1u);
    let at = (i & 1u) * 16u;
    let upper = (luma(a) | (luma(b) << 8u)) << at;
    let lower = (luma(c) | (luma(d) << 8u)) << at;
    if i < 2u {
      top.x |= upper;
      bottom.x |= lower;
    } else {
      top.y |= upper;
      bottom.y |= lower;
    }
    let r0 = chroma(pixel(x, above) + pixel(x + 1u, above)) * taps.x;
    let r1 = chroma(a + b) * taps.y;
    let r2 = chroma(c + d) * taps.z;
    let r3 = chroma(pixel(x, below) + pixel(x + 1u, below)) * taps.w;
    let s = vec2<u32>(16u);
    let quick = ((r0 >> s) + (r1 >> s) + (r2 >> s) + (r3 >> s) + 5) >> vec2<u32>(3u);
    let whole = (r0 + r1 + r2 + r3 + 262144) >> vec2<u32>(19u);
    let uv = vec2<u32>(clamp(select(quick, whole, last), vec2<i32>(0), vec2<i32>(255)));
    blue |= uv.x << (i * 8u);
    red |= uv.y << (i * 8u);
  }
  let row = shape.across * 2u;
  let at = y * row + id.x * 2u;
  planes[at] = top.x;
  planes[at + 1u] = top.y;
  planes[at + row] = bottom.x;
  planes[at + row + 1u] = bottom.y;
  let colour = row * shape.height + id.y * shape.across + id.x;
  planes[colour] = blue;
  planes[colour + shape.across * rows] = red;
}
