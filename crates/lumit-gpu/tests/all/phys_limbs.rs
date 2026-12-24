#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use wgpu::util::DeviceExt;

const LIMBS: &str = include_str!("../../src/fx_phys_limbs.wgsl");
const ADDS: usize = 1_000_000;
const SCALE: f32 = 1_099_511_627_776.0;

const KERNEL: &str = r"
@group(0) @binding(0) var<storage, read> values: array<f32>;
@group(0) @binding(1) var<storage, read> order: array<u32>;
@group(0) @binding(2) var<storage, read_write> phys_deposit: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> total: array<f32>;

@compute @workgroup_size(64)
fn add(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.y * 65535u * 64u + id.x;
    if (i >= arrayLength(&order)) {
        return;
    }
    phys_limb_add(0u, phys_limbs(values[order[i]] * 1099511627776.0));
}

@compute @workgroup_size(1)
fn read() {
    total[0] = phys_limbs_value(vec2<u32>(atomicLoad(&phys_deposit[0]), atomicLoad(&phys_deposit[1])));
}
";

fn storage(ctx: &lumit_gpu::GpuContext, words: &[u8], out: bool) -> wgpu::Buffer {
    use wgpu::BufferUsages as U;
    ctx.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("phys limbs"),
            contents: words,
            usage: if out {
                U::STORAGE | U::COPY_SRC
            } else {
                U::STORAGE
            },
        })
}

fn summed(ctx: &lumit_gpu::GpuContext, values: &[f32], order: &[u32]) -> (i64, f32) {
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("phys limbs"),
        source: wgpu::ShaderSource::Wgsl(format!("{LIMBS}{KERNEL}").into()),
    });
    let pipeline = |entry| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("phys limbs"),
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let (add, read) = (pipeline("add"), pipeline("read"));
    let values = storage(ctx, bytemuck::cast_slice(values), false);
    let order = storage(ctx, bytemuck::cast_slice(order), false);
    let deposit = storage(ctx, &[0u8; 8], true);
    let total = storage(ctx, &[0u8; 4], true);
    let group = |p: &wgpu::ComputePipeline, entries: &[(u32, &wgpu::Buffer)]| {
        let entries: Vec<_> = entries
            .iter()
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("phys limbs"),
            layout: &p.get_bind_group_layout(0),
            entries: &entries,
        })
    };
    let adding = group(&add, &[(0, &values), (1, &order), (2, &deposit)]);
    let reading = group(&read, &[(2, &deposit), (3, &total)]);
    let staging = |size| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("phys limbs read"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let (words, value) = (staging(8), staging(4));
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        let groups = (ADDS as u32).div_ceil(64);
        pass.set_pipeline(&add);
        pass.set_bind_group(0, &adding, &[]);
        pass.dispatch_workgroups(groups.min(65535), groups.div_ceil(65535), 1);
        pass.set_pipeline(&read);
        pass.set_bind_group(0, &reading, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    enc.copy_buffer_to_buffer(&deposit, 0, &words, 0, 8);
    enc.copy_buffer_to_buffer(&total, 0, &value, 0, 4);
    ctx.queue.submit([enc.finish()]);
    let w: Vec<u32> = lumit_gpu::device::read_buffer(ctx, "phys limbs", &words).unwrap();
    let v: Vec<f32> = lumit_gpu::device::read_buffer(ctx, "phys limbs", &value).unwrap();
    ((u64::from(w[0]) | (u64::from(w[1]) << 32)) as i64, v[0])
}

#[test]
fn adds_in_any_order_give_the_same_64_bit_sum() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut seed = 0x2545_f491_u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as u32
    };
    let values: Vec<f32> = (0..ADDS)
        .map(|_| {
            let u = next() as f32 / u32::MAX as f32;
            let big = 10f32.powi((next() % 9) as i32 - 6);
            (u - 0.6) * big
        })
        .collect();
    let want = values.iter().fold(0i64, |sum, v| {
        sum.wrapping_add((v * SCALE).round_ties_even() as i64)
    });
    assert!(
        want < -(1i64 << 40),
        "the sum is negative and needs both limbs"
    );
    let forward: Vec<u32> = (0..ADDS as u32).collect();
    let backward: Vec<u32> = forward.iter().rev().copied().collect();
    let mut shuffled = forward.clone();
    for i in (1..ADDS).rev() {
        shuffled.swap(i, next() as usize % (i + 1));
    }
    for order in [&forward, &backward, &shuffled] {
        let (sum, value) = summed(&ctx, &values, order);
        assert_eq!(sum, want);
        let close = (f64::from(value) - want as f64).abs() <= want.unsigned_abs() as f64 * 1e-6;
        assert!(close, "read back as {value}, summed to {want}");
    }
}
