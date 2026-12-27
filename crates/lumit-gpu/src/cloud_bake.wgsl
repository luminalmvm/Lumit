@group(0) @binding(20) var gas_grid_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(21) var<storage, read_write> gas_air: array<u32>;

@compute @workgroup_size(4, 4, 4)
fn gas_bake(@builtin(global_invocation_id) at: vec3<u32>) {
  let id = vec3<u32>(at.xy, at.z + u32(gas.shutter.y));
  let c = gas.clouds[0];
  let n = vec3<u32>(u32(c.grid_size.w), u32(c.grid_lo.w), u32(c.grid_size.w));
  if (any(id >= n)) { return; }
  let uvw = (vec3<f32>(id) + 0.5) / vec3<f32>(n);
  let p = c.grid_lo.xyz + uvw * c.grid_size.xyz;
  textureStore(gas_grid_out, vec3<i32>(id), gas_shade(gas_depths(0u, p)));
}

fn gas_air_from(at: vec3<u32>) -> vec3<u32> {
  return vec3<u32>(at.xy, at.z + u32(gas.shutter.y));
}

fn gas_air_coarse() -> f32 {
  let c = gas.clouds[0];
  let cell = c.grid_size.xyz / vec3<f32>(GAS_AIR) * vec3<f32>(c.lay.z, 1.0, 1.0) / c.scale.x;
  return max(max(cell.x, cell.y), cell.z);
}

fn gas_air_at(b: vec3<u32>) -> u32 {
  return b.x + GAS_AIR.x * (b.y + GAS_AIR.y * b.z);
}

@compute @workgroup_size(4, 4, 4)
fn gas_air_fill(@builtin(global_invocation_id) at: vec3<u32>) {
  let id = gas_air_from(at);
  let c = gas.clouds[0];
  let cell = c.grid_size.xyz / vec3<f32>(GAS_AIR);
  var near = 0u;
  if (gas_air_coarse() <= 0.07) {
    let ch = gas_cover(0u, c.grid_lo.xyz + vec3<f32>(id) * cell);
    near = select(GAS_AIR_FAR, 0u, ch.x > 0.0 && ch.y > 1.0 - ch.x);
  }
  gas_air[gas_air_at(id)] = near;
}

fn gas_air_spread(id: vec3<u32>, axis: u32, held: u32) {
  let all_cells = GAS_AIR.x * GAS_AIR.y * GAS_AIR.z;
  let wraps = gas.clouds[0].extent.w > 0.5 && axis != 1u;
  let n = i32(GAS_AIR[axis]);
  var near = GAS_AIR_FAR;
  for (var o = 1 - i32(GAS_AIR_FAR); o <= i32(GAS_AIR_FAR); o = o + 1) {
    var at = i32(id[axis]) + o;
    if (wraps) { at = (at + n) % n; }
    if (at < 0 || at >= n) { continue; }
    var b = id;
    b[axis] = u32(at);
    near = min(near, max(u32(max(-o, o - 1)), gas_air[held * all_cells + gas_air_at(b)]));
  }
  gas_air[(1u - held) * all_cells + gas_air_at(id)] = near;
}

@compute @workgroup_size(4, 4, 4)
fn gas_air_x(@builtin(global_invocation_id) at: vec3<u32>) { gas_air_spread(gas_air_from(at), 0u, 0u); }

@compute @workgroup_size(4, 4, 4)
fn gas_air_y(@builtin(global_invocation_id) at: vec3<u32>) { gas_air_spread(gas_air_from(at), 1u, 1u); }

@compute @workgroup_size(4, 4, 4)
fn gas_air_z(@builtin(global_invocation_id) at: vec3<u32>) { gas_air_spread(gas_air_from(at), 2u, 0u); }

@compute @workgroup_size(4, 4, 4)
fn gas_air_keep(@builtin(global_invocation_id) at: vec3<u32>) {
  let id = gas_air_from(at);
  let c = gas.clouds[0];
  let across = u32(c.grid_size.w);
  let all_cells = GAS_AIR.x * GAS_AIR.y * GAS_AIR.z;
  let k = 4u * (id.x + across * (id.z + across * id.y));
  if (id.x >= across || id.z >= across || k >= all_cells) { return; }
  let near = vec4<f32>(f32(gas_air[all_cells + k]), f32(gas_air[all_cells + k + 1u]), f32(gas_air[all_cells + k + 2u]), f32(gas_air[all_cells + k + 3u]));
  let coarse = gas_air_coarse();
  let border = select(select(0.0, 1.0, coarse > 0.035), 2.0, coarse > 0.07);
  textureStore(gas_grid_out, vec3<i32>(vec3<u32>(id.x, u32(c.grid_lo.w) + id.y, id.z)), near - border);
}
