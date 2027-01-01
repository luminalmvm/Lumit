struct Front {
  over_w: vec4<f32>,
  corner: vec4<f32>,
  turn: vec4<f32>,
};

@group(0) @binding(0) var<uniform> front: Front;
@group(0) @binding(1) var front_depth: texture_2d<f32>;
@group(0) @binding(2) var front_sum: texture_2d<f32>;
@group(0) @binding(3) var front_middle: texture_2d<f32>;

struct Fronted {
  @location(0) seen: vec4<f32>,
  @location(1) middle: vec4<f32>,
};

@vertex
fn vs_front(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  return vec4<f32>(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}

@fragment
fn fs_front(@builtin(position) pos: vec4<f32>) -> Fronted {
  let at = pos.xy + front.corner.xy;
  let q = gas_pixel(at);
  var over_w = dot(front.over_w.xyz, vec3<f32>(at, 1.0));
  if (front.over_w.w > 1.5) {
    let size = vec2<f32>(textureDimensions(front_depth));
    let texel = q / vec2<f32>(gas.right.w, gas.down.w) * size;
    over_w = abs(textureLoad(front_depth, clamp(vec2<i32>(texel), vec2<i32>(0), vec2<i32>(size) - 1), 0).r);
  }
  let far = select(1e20, 1.0 / max(over_w, 1e-20), over_w > 1e-20);
  let blurred = gas.shutter.x > 0.5;
  let n = select(1u, u32(gas.shutter.x), blurred);
  var sum = vec4<f32>(0.0);
  var middle = 0.0;
  let start = u32(front.turn.x);
  let end = min(u32(front.turn.y), n);
  if (start > 0u) {
    let kept = vec2<i32>(pos.xy - front.turn.zw);
    sum = textureLoad(front_sum, kept, 0);
    middle = textureLoad(front_middle, kept, 0).r;
  }
  for (var s = start + 1u; s <= end; s = s + 1u) {
    gas_sample = select(0u, s, blurred);
    let g = gas_march(q, far);
    sum += vec4<f32>(g.light, g.left);
    middle += g.middle;
  }
  if (end < n) { return Fronted(sum, vec4<f32>(middle, 0.0, 0.0, 1.0)); }
  sum /= f32(n);
  let some = 1.0 - sum.a;
  return Fronted(sum, vec4<f32>(select(0.0, middle / (f32(n) * some), some > 1e-4), 0.0, 0.0, 1.0));
}
