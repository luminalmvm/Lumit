@group(0) @binding(20) var gas_shade_out: texture_storage_2d_array<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn gas_shade_bake(@builtin(global_invocation_id) at: vec3<u32>) {
  let id = at.xy + vec2<u32>(gas.px.xy);
  if (f32(max(id.x, id.y)) >= gas.px.w) { return; }
  let c = gas.clouds[0];
  let uv = (vec2<f32>(id) + 0.5) / gas.px.w;
  let a = gas_point(0u, vec4<f32>(gas.eye.xyz + gas.right.xyz * uv.x + gas.down.xyz * uv.y, 1.0));
  let b = gas_point(0u, vec4<f32>(gas.forward.xyz, 0.0));
  let hi_box = vec3<f32>(c.extent.x, (mix(0.3, 1.0, c.shape.x) + 1e-3) * c.extent.y, c.extent.z);
  let safe = select(vec3<f32>(-1.0), vec3<f32>(1.0), b >= vec3<f32>(0.0)) * max(abs(b), vec3<f32>(1e-6, select(1e-6, 0.02, c.extent.w > 0.5), 1e-6));
  let t0 = -a / safe;
  let t1 = (hi_box - a) / safe;
  let lo = min(t0, t1);
  let hi = max(t0, t1);
  var s = vec2<f32>(lo.y, hi.y);
  if (c.extent.w < 0.5) {
    s = vec2<f32>(max(s.x, max(lo.x, lo.z)), min(s.y, min(hi.x, hi.z)));
  }
  var out = vec4<f32>(0.0);
  if (s.y > s.x) {
    let n = u32(clamp(ceil((s.y - s.x) / (16.0 * c.light.x)), 8.0, 32.0));
    let len = (s.y - s.x) / f32(4u * n);
    var tau = 0.0;
    for (var k = 0u; k < 4u * n; k = k + 1u) {
      let p = a + safe * (s.y - (f32(k) + 0.5) * len);
      tau += gas_full(0u, p, gas_base(0u, p)) * len;
      if ((k + 1u) % n == 0u) { out[4u - (k + 1u) / n] = min(tau, 1000.0); }
    }
  }
  textureStore(gas_shade_out, vec2<i32>(id), i32(gas.px.z), out);
}
