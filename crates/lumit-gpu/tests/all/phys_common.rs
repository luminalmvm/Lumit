#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::fx::phys::twin::{self, Turbulence};
use wgpu::util::DeviceExt;

const COMMON: &str = include_str!("../../src/fx_phys_common.wgsl");
const IN_WORDS: usize = 8;
const OUT_WORDS: usize = 32;
const FIXED_FINE: f32 = 1_099_511_627_776.0;
const FIXED_COARSE: f32 = 16_777_216.0;
const WIND: [f32; 3] = [1.5, 0.0, -0.4];

const KERNEL: &str = r"
@group(0) @binding(0) var<storage, read> inputs: array<u32>;
@group(0) @binding(1) var<storage, read_write> outputs: array<u32>;

fn put3(o: u32, v: vec3<f32>) {
    outputs[o] = bitcast<u32>(v.x);
    outputs[o + 1u] = bitcast<u32>(v.y);
    outputs[o + 2u] = bitcast<u32>(v.z);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&inputs) / 8u;
    if (id.x >= n) {
        return;
    }
    let b = id.x * 8u;
    let o = id.x * 32u;
    let p = vec3<f32>(bitcast<f32>(inputs[b]), bitcast<f32>(inputs[b + 1u]), bitcast<f32>(inputs[b + 2u]));
    let t = bitcast<f32>(inputs[b + 3u]);
    let seed = inputs[b + 4u];
    let i = bitcast<i32>(inputs[b + 5u]);
    let x1 = bitcast<f32>(inputs[b + 6u]);
    let fx = bitcast<f32>(inputs[b + 7u]);
    var st = seed;
    let g = phys_normal_draw(&st);
    let r = phys_random_direction(&st);
    outputs[o] = phys_mix32(seed);
    outputs[o + 1u] = st;
    outputs[o + 2u] = bitcast<u32>(phys_lattice01(i, seed));
    outputs[o + 3u] = bitcast<u32>(phys_hash_unit(i, seed));
    outputs[o + 4u] = bitcast<u32>(phys_lattice_noise(x1, seed));
    outputs[o + 5u] = bitcast<u32>(phys_wave_noise1(x1, seed));
    outputs[o + 6u] = bitcast<u32>(g);
    put3(o + 7u, r);
    put3(o + 10u, phys_perpendicular(p));
    let nd = phys_noise_slope(p, seed);
    outputs[o + 13u] = bitcast<u32>(nd.x);
    put3(o + 14u, nd.yzw);
    put3(o + 17u, phys_curl_field(p, t, seed));
    put3(o + 20u, phys_gust(p, t, vec3<f32>(1.5, 0.0, -0.4), 0.7, 1.3, seed));
    let k = PhysTurbulence(vec3<f32>(1.5, 0.0, -0.4), 2.0, vec3<f32>(0.0, 1.0, 0.0), 3.0, 0.4, 0.6, 0.55, 1.4, 4u, seed);
    put3(o + 23u, phys_turbulence(p, t, k, 0.8));
    let fine = phys_to_fixed(fx, 1099511627776.0);
    let coarse = phys_to_fixed(fx, 16777216.0);
    outputs[o + 26u] = fine.x;
    outputs[o + 27u] = fine.y;
    outputs[o + 28u] = coarse.x;
    outputs[o + 29u] = coarse.y;
    outputs[o + 30u] = bitcast<u32>(phys_from_fixed(fine, 1099511627776.0));
}
";

fn inputs() -> Vec<[u32; IN_WORDS]> {
    let mut st = 0x5EED_u32;
    let mut pick = |lo: f32, hi: f32| lo + (hi - lo) * twin::draw01(&mut st);
    let mut rows = Vec::new();
    let tie = 1.0 / FIXED_FINE;
    let fixed_edges = [
        0.0,
        2.5 * tie,
        3.5 * tie,
        -2.5 * tie,
        -tie,
        4_194_303.5,
        -4_194_304.0,
        1e9,
        -1e9,
        0.1,
        -0.1,
        1.0,
    ];
    for k in 0..256u32 {
        let far = if k % 5 == 0 { 2000.0 } else { 40.0 };
        let p = [pick(-far, far), pick(-far, far), pick(-far, far)];
        let t = pick(0.0, 20.0);
        let seed = twin::mix32(k ^ 0xA5A5);
        let i = pick(-1e6, 1e6) as i32;
        let x1 = pick(-200.0, 200.0);
        let fx = fixed_edges
            .get(k as usize)
            .copied()
            .unwrap_or_else(|| pick(-5e5, 5e5));
        rows.push([
            p[0].to_bits(),
            p[1].to_bits(),
            p[2].to_bits(),
            t.to_bits(),
            seed,
            i as u32,
            x1.to_bits(),
            fx.to_bits(),
        ]);
    }
    rows
}

fn cpu(row: &[u32; IN_WORDS]) -> [u32; OUT_WORDS] {
    let f = |w: u32| f32::from_bits(w);
    let p = [f(row[0]), f(row[1]), f(row[2])];
    let t = f(row[3]);
    let seed = row[4];
    let i = row[5] as i32;
    let x1 = f(row[6]);
    let fx = f(row[7]);
    let mut st = seed;
    let g = twin::normal_draw(&mut st);
    let r = twin::random_direction(&mut st);
    let nd = twin::noise_slope(p, seed);
    let k = Turbulence {
        wind: WIND,
        up: [0.0, 1.0, 0.0],
        strength: 2.0,
        scale: 3.0,
        evolve: 0.4,
        warp: 0.6,
        roughness: 0.55,
        vertical: 1.4,
        octaves: 4,
        seed,
    };
    let fine = twin::to_fixed(fx, FIXED_FINE);
    let coarse = twin::to_fixed(fx, FIXED_COARSE);
    let mut out = [0u32; OUT_WORDS];
    let mut put = |at: usize, vals: &[f32]| {
        for (slot, v) in out.iter_mut().skip(at).zip(vals) {
            *slot = v.to_bits();
        }
    };
    put(2, &[twin::lattice01(i, seed), twin::hash_unit(i, seed)]);
    put(
        4,
        &[
            twin::lattice_noise(x1, seed),
            twin::wave_noise1(x1, seed),
            g,
        ],
    );
    put(7, &r);
    put(10, &twin::perpendicular(p));
    put(13, &nd);
    put(17, &twin::curl_field(p, t, seed));
    put(20, &twin::gust(p, t, WIND, 0.7, 1.3, seed));
    put(23, &twin::turbulence(p, t, &k, 0.8));
    put(30, &[twin::from_fixed(fine, FIXED_FINE)]);
    out[0] = twin::mix32(seed);
    out[1] = st;
    out[26] = fine[0];
    out[27] = fine[1];
    out[28] = coarse[0];
    out[29] = coarse[1];
    out
}

fn gpu(ctx: &lumit_gpu::GpuContext, rows: &[[u32; IN_WORDS]]) -> Vec<u32> {
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("phys common twin"),
        source: wgpu::ShaderSource::Wgsl(format!("{COMMON}{KERNEL}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("phys common twin"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let words: Vec<u32> = rows.iter().flatten().copied().collect();
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("phys inputs"),
        contents: bytemuck::cast_slice(&words),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let size = (rows.len() * OUT_WORDS * 4) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("phys outputs"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("phys staging"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("phys common twin"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((rows.len() as u32).div_ceil(64), 1, 1);
    }
    enc.copy_buffer_to_buffer(&output, 0, &staging, 0, size);
    ctx.queue.submit([enc.finish()]);
    lumit_gpu::device::read_buffer::<u32>(ctx, "phys common twin", &staging).expect("readback")
}

#[test]
fn wgsl_phys_common_matches_its_twin() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let rows = inputs();
    let out = gpu(&ctx, &rows);
    let exact = [0usize, 1, 2, 3, 26, 27, 28, 29];
    let bands: [(std::ops::Range<usize>, f32, &str); 8] = [
        (4..6, 1e-5, "value noise"),
        (6..10, 1e-4, "normal_draw and sphere draws"),
        (10..13, 1e-5, "perpendicular"),
        (13..17, 1e-4, "gradient noise"),
        (17..20, 5e-3, "curl noise"),
        (20..23, 5e-3, "gusts"),
        (23..26, 5e-3, "turbulence"),
        (30..31, 1e-6, "fixed point back"),
    ];
    let mut worst = [(0.0f32, 0usize); 8];
    for (k, row) in rows.iter().enumerate() {
        let want = cpu(row);
        let got = &out[k * OUT_WORDS..(k + 1) * OUT_WORDS];
        for &w in &exact {
            assert_eq!(
                got[w], want[w],
                "item {k} word {w}: integer results must match bit for bit"
            );
        }
        for (b, (range, _, _)) in bands.iter().enumerate() {
            for w in range.clone() {
                let (g, c) = (f32::from_bits(got[w]), f32::from_bits(want[w]));
                let err = (g - c).abs() / c.abs().max(1.0);
                if err > worst[b].0 {
                    worst[b] = (err, k);
                }
            }
        }
    }
    for ((_, tol, name), (err, k)) in bands.iter().zip(worst) {
        assert!(
            err <= *tol,
            "{name}: off by {err} at item {k}, allowed {tol}"
        );
    }
}
