@group(1) @binding(0) var gas_soft: texture_2d<f32>;

@fragment
fn fs_join_gas(in: VsOut) -> Drawn {
  let c = shown(in.uv);
  let iw = inv_w_at(in.uv);
  if (iw <= 0.0) {
    discard;
  }
  let g = textureLoad(gas_soft, vec2<i32>(in.pos.xy), 0);
  return Drawn(vec4<f32>(g.a * c.rgb + c.a * g.rgb, c.a), min(u.params.y * iw, 1.0));
}

@fragment
fn fs_join_gas_veil(in: VsOut) -> @location(0) vec4<f32> {
  let c = shown(in.uv);
  if (inv_w_at(in.uv) >= 0.0) {
    discard;
  }
  let g = textureLoad(gas_soft, vec2<i32>(in.pos.xy), 0);
  return vec4<f32>(g.a * c.rgb + c.a * g.rgb, c.a);
}
