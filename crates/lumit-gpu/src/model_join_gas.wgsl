@fragment
fn fs_join_gas(in: VsOut) -> Drawn {
  let c = shown(in.uv);
  let iw = inv_w_at(in.uv);
  if (iw <= 0.0) {
    discard;
  }
  let g = gas_march(gas_pixel(in.pos.xy), 1.0 / iw);
  return Drawn(vec4<f32>(g.left * c.rgb + c.a * g.light, c.a), min(u.params.y * iw, 1.0));
}

@fragment
fn fs_join_gas_veil(in: VsOut) -> @location(0) vec4<f32> {
  let c = shown(in.uv);
  let iw = -inv_w_at(in.uv);
  if (iw <= 0.0) {
    discard;
  }
  let g = gas_march(gas_pixel(in.pos.xy), 1.0 / iw);
  return vec4<f32>(g.left * c.rgb + c.a * g.light, c.a);
}
