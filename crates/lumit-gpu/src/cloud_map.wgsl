@group(0) @binding(0) var gas_map_in: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> gas_map_out: array<u32>;

const GAS_MAP_SIDE: u32 = 1024u;

fn gas_map_luma(x: u32, y: u32) -> f32 {
  let n = textureDimensions(gas_map_in);
  let at = min(vec2<u32>(x, y) * n / vec2<u32>(GAS_MAP_SIDE), n - vec2<u32>(1u));
  let c = textureLoad(gas_map_in, vec2<i32>(at), 0);
  return clamp(dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
}

@compute @workgroup_size(8, 8, 1)
fn gas_map_pack(@builtin(global_invocation_id) id: vec3<u32>) {
  if (id.x >= GAS_MAP_SIDE / 2u || id.y >= GAS_MAP_SIDE) { return; }
  let a = gas_map_luma(2u * id.x, id.y);
  let b = gas_map_luma(2u * id.x + 1u, id.y);
  gas_map_out[id.y * (GAS_MAP_SIDE / 2u) + id.x] = pack2x16unorm(vec2<f32>(a, b));
}
