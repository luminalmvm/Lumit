#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::shader_source;
use wgpu::util::DeviceExt;

const ENTRY: &str = "
struct Ray { q: vec4<f32>, pace: vec4<f32> };
@group(0) @binding(30) var<storage, read> rays: array<Ray>;
@group(0) @binding(31) var<storage, read_write> jumps: array<f32>;
@compute @workgroup_size(1)
fn jump(@builtin(global_invocation_id) id: vec3<u32>) {
  let ray = rays[id.x];
  jumps[id.x] = gas_bake_jump(ray.q.xyz, ray.pace.xyz, ray.q.w);
}
";

#[test]
fn a_level_ray_crosses_empty_sky_instead_of_standing_still() {
    let Some(shared) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let ctx: &crate::GpuContext = &shared;
    let q = [12.5, 13.25, 35.75, 8.0];
    let rays: [[f32; 8]; 5] = [
        [q[0], q[1], q[2], q[3], 0.5, 0.0, 0.25, 0.0],
        [q[0], q[1], q[2], q[3], 0.5, -0.0, 0.25, 0.0],
        [q[0], q[1], q[2], q[3], 0.5, -1e-20, 0.25, 0.0],
        [q[0], q[1], q[2], q[3], 0.0, 0.5, 0.0, 0.0],
        [q[0], q[1], q[2], q[3], -0.5, 0.0, -0.25, 0.0],
    ];
    let want = [15.0f32, 15.0, 15.0, 15.5, 15.0];
    let tail = format!("{}{ENTRY}", include_str!("../../cloud_cache_bake.wgsl"));
    let source = shader_source("", &tail).replace("@group(1)", "@group(0)");
    let module = ctx
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cloud-cache-jump"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
    let pipeline = ctx
        .device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloud-cache-jump"),
            layout: None,
            module: &module,
            entry_point: Some("jump"),
            compilation_options: Default::default(),
            cache: None,
        });
    let input = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&rays),
            usage: wgpu::BufferUsages::STORAGE,
        });
    let output = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 20,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 20,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 30,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 31,
                resource: output.as_entire_binding(),
            },
        ],
    });
    {
        let mut encoder = ctx.encoder("cloud-cache-jump");
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(5, 1, 1);
        drop(pass);
        encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, 20);
    }
    ctx.flush();
    let got: Vec<f32> = crate::device::read_buffer(ctx, "cloud-cache-jump", &staging).unwrap();
    assert_eq!(got.len(), want.len());
    for (k, (got, want)) in got.iter().zip(want).enumerate() {
        assert!((got - want).abs() < 1e-3, "ray {k}: {got}, not {want}");
    }
}
