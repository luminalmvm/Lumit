@group(0) @binding(1) var flow: texture_2d<f32>;
@group(0) @binding(2) var halved: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn flow_in_half_floats(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (all(gid.xy < textureDimensions(flow))) {
        textureStore(halved, vec2<i32>(gid.xy), textureLoad(flow, vec2<i32>(gid.xy), 0));
    }
}
