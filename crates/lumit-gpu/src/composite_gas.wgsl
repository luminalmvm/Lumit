@fragment
fn fs_layer_gas(in: VsOut) -> @location(0) vec4<f32> {
  let c = layer_colour(in);
  if (c.a <= 0.0 && all(c.rgb == vec3<f32>(0.0))) {
    return c;
  }
  let g = gas_march(gas_pixel(in.pos.xy + layer.origin.xy), in.w);
  return vec4<f32>(g.left * c.rgb + c.a * g.light, c.a);
}

@fragment
fn fs_gas_base(in: VsOut) -> @location(0) vec4<f32> {
  let b = textureLoad(src, vec2<i32>(in.pos.xy), 0);
  let g = gas_march(gas_pixel(in.pos.xy + layer.origin.xy), 1e20);
  return vec4<f32>(g.light + g.left * b.rgb, 1.0 - g.left + g.left * b.a);
}
