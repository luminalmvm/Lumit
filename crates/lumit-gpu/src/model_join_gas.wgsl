@fragment
fn fs_join_gas(in: VsOut) -> Drawn {
  var c = textureSample(colour, samp, in.uv) * u.params.x;
  if (u.flags.z > 0.5) {
    c = display_premul(c);
  }
  let iw = inv_w_at(in.uv);
  if (iw <= 0.0) {
    discard;
  }
  let g = gas_march(gas_pixel(in.pos.xy), 1.0 / iw);
  return Drawn(vec4<f32>(g.left * c.rgb + c.a * g.light, c.a), min(u.params.y * iw, 1.0));
}
