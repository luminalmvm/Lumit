struct Shape {
  width: u32,
  height: u32,
  stride: u32,
  spare: u32,
}

struct Packed {
  magic: u32,
  width: u32,
  height: u32,
  used: atomic<u32>,
  words: array<u32>,
}

@group(0) @binding(0) var<uniform> shape: Shape;
@group(0) @binding(1) var<storage, read> pixels: array<u32>;
@group(0) @binding(2) var<storage, read_write> frame: Packed;

fn pixel(at: vec2<u32>) -> u32 {
  return pixels[at.y * shape.stride + at.x];
}

fn split(pixel: u32) -> vec4<i32> {
  let p = vec4<i32>((vec4<u32>(pixel) >> vec4<u32>(0u, 8u, 16u, 24u)) & vec4<u32>(255u));
  return vec4<i32>((p.r - p.g + 128) & 255, p.g, (p.b - p.g + 128) & 255, p.a);
}

fn code(tile: vec2<u32>, i: u32) -> vec4<u32> {
  let inside = vec2<u32>(i & 7u, i >> 3u);
  let at = tile + inside;
  if at.x >= shape.width || at.y >= shape.height {
    return vec4<u32>(0u);
  }
  var near: vec4<i32>;
  if inside.y == 0u {
    near = split(pixel(at - vec2<u32>(1u, 0u)));
  } else if inside.x == 0u {
    near = split(pixel(at - vec2<u32>(0u, 1u)));
  } else {
    let left = split(pixel(at - vec2<u32>(1u, 0u)));
    let up = split(pixel(at - vec2<u32>(0u, 1u)));
    let corner = split(pixel(at - vec2<u32>(1u, 1u)));
    near = clamp(left + up - corner, min(left, up), max(left, up));
  }
  let d = ((split(pixel(at)) - near + 128) & vec4<i32>(255)) - 128;
  return vec4<u32>((d << vec4<u32>(1u)) ^ (d >> vec4<u32>(31u))) & vec4<u32>(255u);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
  let across = (shape.width + 7u) / 8u;
  let tiles = across * ((shape.height + 7u) / 8u);
  if id.x >= tiles {
    return;
  }
  if id.x == 0u {
    frame.magic = 0x314b504cu;
    frame.width = shape.width;
    frame.height = shape.height;
  }
  let tile = vec2<u32>(id.x % across, id.x / across) * 8u;

  var first = vec4<u32>(0u);
  var second = vec4<u32>(0u);
  for (var i = 1u; i < 32u; i++) {
    first |= code(tile, i);
  }
  for (var i = 32u; i < 64u; i++) {
    second |= code(tile, i);
  }
  first = 32u - countLeadingZeros(first);
  second = 32u - countLeadingZeros(second);
  let sums = vec2<u32>(
    first.x + first.y + first.z + first.w,
    second.x + second.y + second.z + second.w,
  );
  let need = 1u + (sums.x * 31u + sums.y * 32u + 31u) / 32u;
  let start = atomicAdd(&frame.used, need);
  let places = vec4<u32>(0u, 4u, 8u, 12u);
  let low = first << places;
  let high = second << (places + 16u);
  frame.words[id.x * 2u] = start;
  frame.words[id.x * 2u + 1u] =
    low.x | low.y | low.z | low.w | high.x | high.y | high.z | high.w;

  var next = tiles * 2u + start;
  frame.words[next] = pixel(tile);
  next += 1u;
  var held = 0u;
  var fill = 0u;
  for (var i = 1u; i < 64u; i++) {
    let bits = select(first, second, i >= 32u);
    let sum = select(sums.x, sums.y, i >= 32u);
    if sum == 0u {
      continue;
    }
    let shifts = vec4<u32>(0u, bits.x, bits.x + bits.y, bits.x + bits.y + bits.z);
    let parts = code(tile, i) << shifts;
    let field = parts.x | parts.y | parts.z | parts.w;
    held |= field << fill;
    if fill + sum >= 32u {
      frame.words[next] = held;
      next += 1u;
      held = select(field >> ((32u - fill) & 31u), 0u, fill == 0u);
      fill = fill + sum - 32u;
    } else {
      fill += sum;
    }
  }
  if fill > 0u {
    frame.words[next] = held;
  }
}
