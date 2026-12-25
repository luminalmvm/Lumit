@group(1) @binding(0) var gas_soft: texture_2d<f32>;
@group(1) @binding(1) var<uniform> gas_front: array<vec4<f32>, 2>;

fn gas_ahead(at: vec2<f32>) -> vec4<f32> {
  let last = vec2<i32>(textureDimensions(gas_soft)) - 1;
  return textureLoad(gas_soft, clamp(vec2<i32>(at - gas_front[1].xy), vec2<i32>(0), last), 0);
}

@fragment
fn fs_layer_gas(in: VsOut) -> @location(0) vec4<f32> {
  let c = layer_colour(in);
  if (c.a <= 0.0 && all(c.rgb == vec3<f32>(0.0))) {
    return c;
  }
  let g = gas_ahead(in.pos.xy + layer.origin.xy);
  return vec4<f32>(g.a * c.rgb + c.a * g.rgb, c.a);
}

@fragment
fn fs_gas_base(in: VsOut) -> @location(0) vec4<f32> {
  let b = textureLoad(src, vec2<i32>(in.pos.xy), 0);
  let g = gas_ahead(in.pos.xy + layer.origin.xy);
  return vec4<f32>(g.rgb + g.a * b.rgb, 1.0 - g.a + g.a * b.a);
}
