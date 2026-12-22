@fragment
fn fs_layer_gas(in: VsOut) -> @location(0) vec4<f32> {
  let c = layer_colour(in);
  if (c.a <= 0.0 && all(c.rgb == vec3<f32>(0.0))) {
    return c;
  }
  let g = gas_march(gas_pixel(in.pos.xy), in.w);
  return vec4<f32>(g.left * c.rgb + c.a * g.light, c.a);
}

@fragment
fn fs_gas_base(in: VsOut) -> @location(0) vec4<f32> {
  let b = textureLoad(src, vec2<i32>(in.pos.xy), 0);
  let n = u32(gas.shutter.x);
  if (n == 0u) {
    let g = gas_march(gas_pixel(in.pos.xy), 1e20);
    return vec4<f32>(g.light + g.left * b.rgb, 1.0 - g.left + g.left * b.a);
  }
  var light = vec3<f32>(0.0);
  var left = 0.0;
  for (var s = 1u; s <= n; s = s + 1u) {
    gas_sample = s;
    let g = gas_march(gas_pixel(in.pos.xy), 1e20);
    light += g.light;
    left += g.left;
  }
  gas_sample = 0u;
  light /= f32(n);
  left /= f32(n);
  return vec4<f32>(light + left * b.rgb, 1.0 - left + left * b.a);
}
