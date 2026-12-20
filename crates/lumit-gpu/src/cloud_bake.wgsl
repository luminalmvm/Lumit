@group(0) @binding(20) var gas_grid_out: texture_storage_3d<rgba16float, write>;

@compute @workgroup_size(4, 4, 4)
fn gas_bake(@builtin(global_invocation_id) id: vec3<u32>) {
  let c = gas.clouds[0];
  let n = vec3<u32>(u32(c.grid_size.w), u32(c.grid_lo.w), u32(c.grid_size.w));
  if (any(id >= n)) { return; }
  let uvw = (vec3<f32>(id) + 0.5) / vec3<f32>(n);
  let p = c.grid_lo.xyz + uvw * c.grid_size.xyz;
  textureStore(gas_grid_out, vec3<i32>(id), vec4<f32>(gas_depths(0u, p), 0.0, 0.0));
}
