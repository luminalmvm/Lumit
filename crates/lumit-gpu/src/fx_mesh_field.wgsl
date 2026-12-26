@group(0) @binding(1) var dst: texture_storage_2d<rgba32float, write>;
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(8, 8)
fn mesh_field(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid.xy >= textureDimensions(dst))) { return; }
    let xy = vec2<i32>(gid.xy);
    textureStore(dst, xy, vec4<f32>(address(xy), 0.0, 0.0));
}
