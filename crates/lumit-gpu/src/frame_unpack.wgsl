struct Shape {
  width: u32,
  height: u32,
  stride: u32,
  spare: u32,
}

@group(0) @binding(0) var<uniform> shape: Shape;
@group(0) @binding(1) var<storage, read> frame: array<u32>;
@group(0) @binding(2) var<storage, read_write> pixels: array<u32>;

const HEADER: u32 = 4u;

var<workgroup> row: array<array<u32, 8>, 64>;

fn bytes(word: u32) -> vec4<i32> {
  return vec4<i32>((vec4<u32>(word) >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u));
}

fn word(v: vec4<i32>) -> u32 {
  let b = vec4<u32>(v & vec4<i32>(255)) << vec4<u32>(0u, 8u, 16u, 24u);
  return b.x | b.y | b.z | b.w;
}

fn split(p: vec4<i32>) -> vec4<i32> {
  return vec4<i32>((p.r - p.g + 128) & 255, p.g, (p.b - p.g + 128) & 255, p.a);
}

fn join(v: vec4<i32>) -> vec4<i32> {
  return vec4<i32>(v.x + v.y - 128, v.y, v.z + v.y - 128, v.w);
}

@compute @workgroup_size(64)
fn main(
  @builtin(global_invocation_id) id: vec3<u32>,
  @builtin(local_invocation_index) lane: u32,
) {
  let across = (shape.width + 7u) / 8u;
  let tiles = across * ((shape.height + 7u) / 8u);
  if id.x >= tiles {
    return;
  }
  let tile = vec2<u32>(id.x % across, id.x / across) * 8u;
  let start = HEADER + tiles * 2u + frame[HEADER + id.x * 2u];
  let widths = frame[HEADER + id.x * 2u + 1u];
  let places = vec4<u32>(0u, 4u, 8u, 12u);
  let first = (vec4<u32>(widths) >> places) & vec4<u32>(15u);
  let second = (vec4<u32>(widths) >> (places + 16u)) & vec4<u32>(15u);

  var at = start * 32u + 32u;
  var before = vec4<i32>(0);
  var corner = vec4<i32>(0);
  for (var i = 0u; i < 64u; i++) {
    let x = i & 7u;
    let y = i >> 3u;
    let up = bytes(row[lane][x]);
    var value: vec4<i32>;
    if i == 0u {
      value = split(bytes(frame[start]));
    } else {
      let bits = select(first, second, i >= 32u);
      let sum = bits.x + bits.y + bits.z + bits.w;
      let shift = at & 31u;
      var field = 0u;
      if sum > 0u {
        field = frame[at >> 5u] >> shift;
        if shift + sum > 32u {
          field |= frame[(at >> 5u) + 1u] << (32u - shift);
        }
      }
      at += sum;
      let shifts = vec4<u32>(0u, bits.x, bits.x + bits.y, bits.x + bits.y + bits.z);
      let code = (vec4<u32>(field) >> (shifts & vec4<u32>(31u)))
        & ((vec4<u32>(1u) << bits) - vec4<u32>(1u));
      var near: vec4<i32>;
      if y == 0u {
        near = before;
      } else if x == 0u {
        near = up;
      } else {
        near = clamp(before + up - corner, min(before, up), max(before, up));
      }
      let half = vec4<i32>(code >> vec4<u32>(1u));
      value = (near + (half ^ -vec4<i32>(code & vec4<u32>(1u)))) & vec4<i32>(255);
    }
    row[lane][x] = word(value);
    before = value;
    corner = up;
    let to = tile + vec2<u32>(x, y);
    if to.x < shape.width && to.y < shape.height {
      pixels[to.y * shape.stride + to.x] = word(join(value));
    }
  }
}
