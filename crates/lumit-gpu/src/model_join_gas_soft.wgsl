@group(1) @binding(0) var gas_soft: texture_2d<f32>;
@group(1) @binding(1) var<uniform> gas_front: array<vec4<f32>, 2>;

fn gas_ahead(at: vec2<f32>) -> vec4<f32> {
  let last = vec2<i32>(textureDimensions(gas_soft)) - 1;
  return textureLoad(gas_soft, clamp(vec2<i32>(at - gas_front[1].xy), vec2<i32>(0), last), 0);
}

@fragment
fn fs_join_gas(in: VsOut) -> Drawn {
  let c = shown(in.uv);
  let iw = inv_w_at(in.uv);
  if (iw <= 0.0) {
    discard;
  }
  let g = gas_ahead(in.pos.xy);
  return Drawn(vec4<f32>(g.a * c.rgb + c.a * g.rgb, c.a), min(u.params.y * iw, 1.0));
}

@fragment
fn fs_join_gas_veil(in: VsOut) -> @location(0) vec4<f32> {
  let c = shown(in.uv);
  if (inv_w_at(in.uv) >= 0.0) {
    discard;
  }
  let g = gas_ahead(in.pos.xy);
  return vec4<f32>(g.a * c.rgb + c.a * g.rgb, c.a);
}
