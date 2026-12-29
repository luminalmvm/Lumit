struct Shape {
  size: vec2<i32>,
  other_at: vec2<i32>,
  shift: vec2<f32>,
  operation: u32,
  edge: u32,
  cut: u32,
  copies: u32,
  mix_amt: f32,
  spare: u32,
}

@group(0) @binding(0) var<uniform> p: Shape;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var other: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> covers: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read> starts: array<u32>;
@group(0) @binding(5) var<storage, read> runs: array<vec2<f32>>;
@group(0) @binding(6) var dst: texture_storage_2d<rgba16float, write>;

const PICTURE: u32 = 1u;
const COVER: u32 = 2u;

fn covered(cover: vec4<u32>, at: vec2<i32>) -> f32 {
  let y = u32(at.y);
  let top = cover.x & 0xffffu;
  if y < top || y >= top + (cover.x >> 16u)
    || u32(at.x) < (cover.z & 0xffffu) || u32(at.x) >= cover.z >> 16u {
    return 0.0;
  }
  let x = f32(at.x);
  var sum = 0.0;
  for (var sub = 0u; sub < 4u; sub++) {
    let line = cover.y + (y - top) * 4u + sub;
    var i = starts[line];
    let end = starts[line + 1u];
    var count = end - i;
    while count > 0u {
      let half = count / 2u;
      if runs[i + half].y <= x {
        i += half + 1u;
        count -= half + 1u;
      } else {
        count = half;
      }
    }
    for (; i < end; i++) {
      let run = runs[i];
      if run.x >= x + 1.0 {
        break;
      }
      let l = max(run.x, x);
      let r = min(run.y, x + 1.0);
      if r > l {
        sum += (r - l) * 0.25;
      }
    }
  }
  return clamp(sum, 0.0, 1.0);
}

fn laid(first: u32, count: u32, at: vec2<i32>) -> f32 {
  var into = 0.0;
  for (var i = first; i < first + count; i++) {
    let c = covered(covers[i], at) * bitcast<f32>(covers[i].w);
    if c > 0.0 {
      into += c * (1.0 - into);
    }
  }
  return into;
}

fn picture(at: vec2<i32>) -> vec4<f32> {
  if any(at < vec2<i32>(0)) || any(at >= p.size) {
    return vec4<f32>(0.0);
  }
  return textureLoad(src, at, 0);
}

fn moved(at: vec2<i32>) -> vec4<f32> {
  if all(p.shift == vec2<f32>(0.0)) {
    return picture(at);
  }
  let whole = floor(p.shift);
  let part = p.shift - whole;
  let texel = at - vec2<i32>(whole);
  let top = picture(texel) * (1.0 - part.x) + picture(texel - vec2<i32>(1, 0)) * part.x;
  let bottom = picture(texel - vec2<i32>(0, 1)) * (1.0 - part.x)
    + picture(texel - vec2<i32>(1, 1)) * part.x;
  return top * (1.0 - part.y) + bottom * part.y;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
  let at = vec2<i32>(id.xy);
  if any(at >= p.size) {
    return;
  }
  var edge = 0.0;
  if p.edge == COVER {
    edge = laid(0u, p.copies, at);
    if edge == 0.0 && p.operation == 0u && p.mix_amt >= 1.0 {
      textureStore(dst, at, vec4<f32>(0.0));
      return;
    }
  }
  let a = moved(at);
  var c = a;
  if p.edge == PICTURE {
    edge = a.a;
  }
  if p.operation > 0u {
    var b = vec4<f32>(0.0);
    let texel = at - p.other_at;
    if all(texel >= vec2<i32>(0)) && all(texel < vec2<i32>(textureDimensions(other))) {
      b = textureLoad(other, texel, 0);
    }
    var o = b.a;
    if p.cut == COVER {
      o = laid(p.copies, 1u, at);
    }
    let cut = p.cut > 0u;
    switch p.operation {
      case 1u: {
        c = a + b * (1.0 - a.a);
        edge = select(edge, edge + o * (1.0 - edge), cut);
      }
      case 2u: {
        c = a * (1.0 - b.a);
        edge = select(edge, edge * (1.0 - o), cut);
      }
      case 3u: {
        c = a * b.a;
        edge = select(edge, edge * o, cut);
      }
      case 4u: {
        c = a * (1.0 - b.a) + b * (1.0 - a.a);
        edge = select(edge, edge + o - 2.0 * edge * o, cut);
      }
      default: {
        c = b * (1.0 - a.a);
        edge = select(edge, o * (1.0 - edge), cut);
      }
    }
  }
  if p.edge > 0u {
    let e = clamp(edge, 0.0, 1.0);
    if c.a > 1e-5 {
      c = vec4<f32>(c.rgb * (e / c.a), e);
    } else {
      c = vec4<f32>(0.0);
    }
  }
  if p.mix_amt < 1.0 {
    let before = picture(at);
    c = before + (c - before) * max(p.mix_amt, 0.0);
  }
  textureStore(dst, at, c);
}
