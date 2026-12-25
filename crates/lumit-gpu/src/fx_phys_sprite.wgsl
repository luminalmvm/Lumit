@group(0) @binding(0) var sprite_from: texture_2d<f32>;
@group(0) @binding(1) var sprite_to: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> sprite_step: vec4<u32>;

@compute @workgroup_size(8, 8)
fn phys_sprite_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(sprite_to);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let k = max(sprite_step.x, 1u);
    let last = vec2<i32>(textureDimensions(sprite_from)) - vec2<i32>(1);
    var sum = vec4<f32>(0.0);
    for (var y = 0u; y < k; y = y + 1u) {
        for (var x = 0u; x < k; x = x + 1u) {
            let p = min(vec2<i32>(gid.xy * k + vec2<u32>(x, y)), last);
            sum = sum + textureLoad(sprite_from, p, 0);
        }
    }
    textureStore(sprite_to, vec2<i32>(gid.xy), sum / f32(k * k));
}
