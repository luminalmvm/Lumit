#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::fx::phys::forces::{self, Air, FORCE_TABLE};
use lumit_core::fx::phys::prepared::Prepared;
use lumit_core::fx::phys::settings::{ForceShape, ForceSlot, Settings};
use lumit_core::fx::phys::twin;
use wgpu::util::DeviceExt;

const COMMON: &str = include_str!("../../src/fx_phys_common.wgsl");
const AIR: &str = include_str!("../../src/fx_phys_air.wgsl");
const IN_WORDS: usize = 16;
const OUT_WORDS: usize = 20;
const DRAG: f32 = 3.0;
const GRAVITY: [f32; 3] = [0.0, -9.81, 0.0];
const DT: f32 = 1.0 / 1200.0;

const KERNEL: &str = r"
@group(0) @binding(0) var<storage, read> inputs: array<u32>;
@group(0) @binding(1) var<storage, read_write> outputs: array<u32>;
@group(0) @binding(2) var<storage, read> air: PhysAir;
@group(0) @binding(3) var<storage, read> tables: array<PhysForces>;
var<private> phys_forces: PhysForces;

fn get3(b: u32) -> vec3<f32> {
    return vec3<f32>(bitcast<f32>(inputs[b]), bitcast<f32>(inputs[b + 1u]), bitcast<f32>(inputs[b + 2u]));
}

fn put3(o: u32, v: vec3<f32>) {
    outputs[o] = bitcast<u32>(v.x);
    outputs[o + 1u] = bitcast<u32>(v.y);
    outputs[o + 2u] = bitcast<u32>(v.z);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&inputs) / 16u;
    if (id.x >= n) {
        return;
    }
    let b = id.x * 16u;
    let o = id.x * 20u;
    let p = get3(b);
    let t = bitcast<f32>(inputs[b + 3u]);
    let age = bitcast<f32>(inputs[b + 4u]);
    let v = get3(b + 5u);
    let at = get3(b + 8u);
    let axis = get3(b + 11u);
    phys_forces = tables[id.x & 1u];
    let fa = phys_forces_flow(p, t, air.churn_evolve);
    put3(o, fa.air);
    outputs[o + 3u] = bitcast<u32>(fa.grip);
    let amp = phys_turb_amp(air, age, t);
    outputs[o + 4u] = bitcast<u32>(amp);
    let sp = phys_air_speed(air, at, axis, p, t, amp, true);
    put3(o + 5u, sp.air);
    outputs[o + 8u] = bitcast<u32>(sp.grip);
    let brake = phys_force_drag(p);
    outputs[o + 9u] = bitcast<u32>(brake);
    let acc = phys_force_speedup(p);
    put3(o + 10u, acc);
    outputs[o + 13u] = select(0u, 1u, phys_force_removes(p));
    let g = vec3<f32>(0.0, -9.81, 0.0);
    put3(o + 14u, phys_speed_update(v, sp.air, 3.0, sp.grip, brake, g, acc, 1.0 / 1200.0));
}
";

type Row = (u32, [f32; 3], [f32; 3], f32, f32, ForceShape);

fn table(slots: [Row; 8]) -> Prepared {
    let mut s = Settings::default();
    for (i, (kind, pos, axis, strength, radius, shape)) in slots.into_iter().enumerate() {
        s.force_slots[i] = ForceSlot {
            what: kind,
            at: pos,
            towards: axis,
            power: strength,
            reach: radius,
        };
        s.force_forms[i] = shape;
    }
    Prepared::new(&s)
}

fn shape(length: f32, feather: f32, grip: f32, chaos: f32, p: [f32; 2], core: f32) -> ForceShape {
    ForceShape {
        span: length,
        fade: feather,
        hold: grip,
        jitter: chaos,
        first: p[0],
        second: p[1],
        centre: core,
    }
}

fn tables() -> [Prepared; 2] {
    let up = [0.0, 1.0, 0.0];
    [
        table([
            (
                1,
                [1.0, 0.5, -0.5],
                up,
                4.0,
                3.0,
                shape(0.0, 0.5, 0.3, 0.4, [0.0; 2], 0.3),
            ),
            (
                2,
                [-1.5, 1.0, 0.5],
                [0.3, 0.8, 0.1],
                3.0,
                2.5,
                shape(1.5, 0.0, 0.6, 0.0, [0.0; 2], 0.3),
            ),
            (
                3,
                [0.0, -1.0, 0.5],
                [0.0, 1.0, 0.2],
                5.0,
                3.5,
                shape(2.0, 1.0, 0.2, 0.3, [0.4, 0.5], 0.25),
            ),
            (
                4,
                [0.5, 0.5, 0.5],
                up,
                2.0,
                3.0,
                shape(0.0, 0.7, 0.1, 0.5, [0.5, 0.0], 0.3),
            ),
            (
                5,
                [-0.5, 0.0, -1.0],
                [1.0, 0.2, 0.0],
                3.0,
                3.0,
                shape(3.0, 0.4, 0.2, 0.2, [0.6, 0.0], 0.3),
            ),
            (
                8,
                [0.0; 3],
                [0.0, 0.0, 1.0],
                4.0,
                1.5,
                shape(0.0, 1.0, 0.4, 0.3, [0.0; 2], 0.3),
            ),
            (
                9,
                [0.5, -2.0, 0.0],
                up,
                6.0,
                1.2,
                shape(4.0, 1.0, 0.5, 0.2, [0.0; 2], 0.3),
            ),
            (
                6,
                [0.0; 3],
                up,
                0.8,
                3.0,
                shape(0.0, 0.5, 0.0, 0.0, [0.0; 2], 0.3),
            ),
        ]),
        table([
            (0, [0.0; 3], up, 0.0, 1.0, ForceShape::DEFAULT),
            (
                7,
                [1.0, 1.0, 1.0],
                up,
                1.0,
                2.5,
                shape(2.0, 1.0, 0.0, 0.0, [0.0; 2], 0.3),
            ),
            (
                9,
                [-1.0, -1.0, 0.0],
                [0.2, 1.0, -0.1],
                4.0,
                1.0,
                shape(0.0, 1.0, 0.3, 0.0, [0.0; 2], 0.3),
            ),
            (
                3,
                [0.0; 3],
                up,
                3.0,
                4.0,
                shape(0.0, 0.6, 0.0, 0.0, [0.0, 0.7], 0.4),
            ),
            (
                8,
                [0.0, 1.0, 0.0],
                up,
                3.0,
                2.0,
                shape(0.0, 1.0, 0.0, 0.0, [0.0; 2], 0.3),
            ),
            (
                1,
                [0.0; 3],
                up,
                6.0,
                4.0,
                shape(0.0, 1.0, 0.9, 0.0, [0.0; 2], 0.3),
            ),
            (
                5,
                [0.0; 3],
                [0.0, 0.0, -1.0],
                2.0,
                4.0,
                shape(0.0, 0.0, 0.0, 0.0, [0.0; 2], 0.3),
            ),
            (
                6,
                [1.0, -1.0, 0.0],
                up,
                0.5,
                2.0,
                shape(2.0, 1.0, 0.0, 0.0, [0.0; 2], 0.3),
            ),
        ]),
    ]
}

fn air(seed: u32) -> Air {
    Air {
        wind: [1.5, 0.0, -0.4],
        gust: 0.7,
        up: [0.0, 1.0, 0.0],
        gust_hz: 1.3,
        churn: 2.0,
        churn_size: 3.0,
        churn_evolve: 0.4,
        churn_curl: 0.6,
        churn_roughness: 0.55,
        churn_vertical: 1.4,
        churn_detail: 4,
        seed,
        rise_speed: 1.2,
        rise_width: 2.0,
        emitter_swirl: 0.8,
        circle_radius: 0.7,
        age_ramp: 1.5,
        settle_secs: 2.0,
        start_agitation: 1.5,
        emit_on: 0.5,
    }
}

fn inputs() -> Vec<[u32; IN_WORDS]> {
    let mut st = 0xF0_4CE5_u32;
    let mut pick = |lo: f32, hi: f32| lo + (hi - lo) * twin::draw01(&mut st);
    let mut rows = Vec::new();
    for _ in 0..512 {
        let mut row = [0u32; IN_WORDS];
        let axis = twin::normalize([pick(-1.0, 1.0), pick(0.2, 1.0), pick(-1.0, 1.0)]);
        let vals = [
            pick(-4.0, 4.0),
            pick(-4.0, 4.0),
            pick(-4.0, 4.0),
            pick(0.0, 10.0),
            pick(0.0, 3.0),
            pick(-3.0, 3.0),
            pick(-3.0, 3.0),
            pick(-3.0, 3.0),
            pick(-1.0, 1.0),
            pick(-1.0, 1.0),
            pick(-1.0, 1.0),
            axis[0],
            axis[1],
            axis[2],
        ];
        for (w, v) in row.iter_mut().zip(vals) {
            *w = v.to_bits();
        }
        rows.push(row);
    }
    rows
}

fn cpu(row: &[u32; IN_WORDS], d: &Prepared, air: &Air) -> [u32; OUT_WORDS] {
    let f = |w: usize| f32::from_bits(row[w]);
    let p = [f(0), f(1), f(2)];
    let (t, age) = (f(3), f(4));
    let v = [f(5), f(6), f(7)];
    let pose = ([f(8), f(9), f(10)], [f(11), f(12), f(13)]);
    let (fa, fg) = forces::forces_flow(d, p, t, air.churn_evolve);
    let amp = forces::turb_amp(air, age, t);
    let (sp, sg) = forces::air_speed(air, d, pose, p, t, amp);
    let brake = forces::brake(d, p);
    let acc = forces::accel(d, p);
    let next = forces::speed_update(v, sp, DRAG, sg, brake, (GRAVITY, acc), DT);
    let mut out = [0u32; OUT_WORDS];
    let vals = [
        fa[0], fa[1], fa[2], fg, amp, sp[0], sp[1], sp[2], sg, brake, acc[0], acc[1], acc[2],
    ];
    for (w, v) in out.iter_mut().zip(vals) {
        *w = v.to_bits();
    }
    out[13] = u32::from(forces::kills(d, p));
    for (w, v) in out.iter_mut().skip(14).zip(next) {
        *w = v.to_bits();
    }
    out
}

fn storage(device: &wgpu::Device, label: &str, bytes: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytes,
        usage: wgpu::BufferUsages::STORAGE,
    })
}

fn gpu(
    ctx: &lumit_gpu::GpuContext,
    rows: &[[u32; IN_WORDS]],
    d: &[Prepared; 2],
    air: &Air,
) -> Vec<u32> {
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("phys air twin"),
        source: wgpu::ShaderSource::Wgsl(format!("{COMMON}{AIR}{KERNEL}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("phys air twin"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let words: Vec<u32> = rows.iter().flatten().copied().collect();
    let mut heads = Vec::new();
    for t in d {
        heads.extend_from_slice(bytemuck::bytes_of(t).get(..FORCE_TABLE).expect("head"));
    }
    let input = storage(device, "phys air inputs", bytemuck::cast_slice(&words));
    let air_buf = storage(device, "phys air", bytemuck::bytes_of(air));
    let table_buf = storage(device, "phys forces", &heads);
    let size = (rows.len() * OUT_WORDS * 4) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("phys air outputs"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("phys air staging"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let entries = [&input, &output, &air_buf, &table_buf];
    let entries: Vec<wgpu::BindGroupEntry<'_>> = entries
        .iter()
        .enumerate()
        .map(|(i, b)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("phys air twin"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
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
    lumit_gpu::device::read_buffer::<u32>(ctx, "phys air twin", &staging).expect("readback")
}

#[test]
fn wgsl_phys_air_matches_its_twin() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let d = tables();
    let air = air(d[0].seed_hash);
    let rows = inputs();
    let out = gpu(&ctx, &rows, &d, &air);
    let bands: [(std::ops::Range<usize>, f32, &str); 6] = [
        (0..4, 5e-3, "forces"),
        (4..5, 1e-4, "turbulence ramp"),
        (5..9, 5e-3, "air speed"),
        (9..10, 1e-4, "slowing"),
        (10..13, 1e-4, "pull and push"),
        (14..17, 5e-3, "speed update"),
    ];
    let mut worst = [(0.0f32, 0usize); 6];
    let mut inside = [0usize; 3];
    for (k, row) in rows.iter().enumerate() {
        let want = cpu(row, &d[k & 1], &air);
        let got = &out[k * OUT_WORDS..(k + 1) * OUT_WORDS];
        assert_eq!(got[13], want[13], "item {k}: kill must match");
        inside[0] += usize::from(f32::from_bits(want[3]) > 0.0);
        inside[1] += usize::from(f32::from_bits(want[9]) > 0.0);
        inside[2] += want[13] as usize;
        for (b, (range, _, _)) in bands.iter().enumerate() {
            for w in range.clone() {
                let (g, c) = (f32::from_bits(got[w]), f32::from_bits(want[w]));
                let err = (g - c).abs() / c.abs().max(1.0);
                if err > worst[b].0 || err.is_nan() {
                    worst[b] = (if err.is_nan() { f32::INFINITY } else { err }, k);
                }
            }
        }
    }
    assert!(
        inside.iter().all(|&n| n > 8),
        "too few samples inside a force: {inside:?}"
    );
    for ((_, tol, name), (err, k)) in bands.iter().zip(worst) {
        assert!(
            err <= *tol,
            "{name}: off by {err} at item {k}, allowed {tol}"
        );
    }
}
