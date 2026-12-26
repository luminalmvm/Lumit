#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{shader_source, GpuGas};
use crate::own_shader::OwnShaders;
use bytemuck::Zeroable;
use wgpu::util::DeviceExt;

const MOST_STEPS: u32 = 3000;
const EDGE: &str = "    if (!(t < seg.y)) { break; }\n";
const HEAD: &str = "
struct Ray { start: vec4<f32>, way: vec4<f32> };
@group(0) @binding(30) var<storage, read> rays: array<Ray>;
@group(0) @binding(31) var<storage, read_write> found: array<f32>;
var<private> steps: u32 = 0u;
";
const ENTRIES: &str = "
@compute @workgroup_size(1)
fn jump(@builtin(global_invocation_id) id: vec3<u32>) {
  let ray = rays[id.x];
  found[id.x] = gas_bake_jump(ray.start.xyz, ray.way.xyz, ray.start.w);
}
@compute @workgroup_size(1)
fn fly(@builtin(global_invocation_id) id: vec3<u32>) {
  let ray = rays[id.x];
  var r: GasRng;
  let end = gas_bake_flight(ray.start.xyz, ray.way.xyz, &r);
  found[id.x] = select(-1.0, f32(steps), end < 0.0);
}
";

fn run(entry: &str, rays: &[[f32; 8]], extra: &[(u32, &[u8])]) -> Option<Vec<f32>> {
    let Some(shared) = crate::test_support::lease() else {
        crate::no_adapter();
        return None;
    };
    let ctx: &crate::GpuContext = &shared;
    let bake = include_str!("../../cloud_cache_bake.wgsl");
    assert_eq!(bake.matches(EDGE).count(), 1);
    let counted =
        format!("{EDGE}    steps += 1u;\n    if (steps > {MOST_STEPS}u) {{ return 0.0; }}\n");
    let tail = format!("{HEAD}{}{ENTRIES}", bake.replace(EDGE, &counted));
    let source = shader_source("", &tail).replace("@group(1)", "@group(0)");
    let device = &ctx.device;
    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
        label: Some("cloud-cache-ray"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("cloud-cache-ray"),
        layout: None,
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = 4 * rays.len() as u64;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    use wgpu::BufferUsages as U;
    let (output, staging) = (
        buffer(U::STORAGE | U::COPY_SRC),
        buffer(U::MAP_READ | U::COPY_DST),
    );
    let filled = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let mut bound = vec![
        (30, filled(bytemuck::cast_slice(rays), U::STORAGE)),
        (31, output),
    ];
    bound.extend(extra.iter().map(|&(k, contents)| {
        (
            k,
            filled(contents, if k == 0 { U::UNIFORM } else { U::STORAGE }),
        )
    }));
    let entries: Vec<_> = bound
        .iter()
        .map(|(binding, b)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: b.as_entire_binding(),
        })
        .collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    {
        let mut encoder = ctx.encoder("cloud-cache-ray");
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(rays.len() as u32, 1, 1);
        drop(pass);
        encoder.copy_buffer_to_buffer(&bound[1].1, 0, &staging, 0, size);
    }
    ctx.flush();
    Some(crate::device::read_buffer(ctx, "cloud-cache-ray", &staging).unwrap())
}

#[test]
fn a_level_ray_crosses_empty_sky_instead_of_standing_still() {
    let from = [12.5, 13.25, 35.75, 8.0];
    let rays = [
        [0.5, 0.0, 0.25],
        [0.5, -0.0, 0.25],
        [0.5, -1e-20, 0.25],
        [0.0, 0.5, 0.0],
        [-0.5, 0.0, -0.25],
    ]
    .map(|[x, y, z]| [from[0], from[1], from[2], from[3], x, y, z, 0.0]);
    let want = [15.004f32, 15.004, 15.004, 15.504, 15.004];
    let Some(got) = run("jump", &rays, &[]) else {
        return;
    };
    assert_eq!(got.len(), want.len());
    for (k, (got, want)) in got.iter().zip(want).enumerate() {
        assert!((got - want).abs() < 1e-3, "ray {k}: {got}, not {want}");
    }
}

#[test]
fn a_near_level_ray_gets_out_of_a_thin_cloud_layer() {
    let across = |size: f32| size * 8.0;
    for (size, height) in [(3000.0f32, 64.0f32), (20_000.0, 1080.0), (20_000.0, 200.0)] {
        let rays: Vec<[f32; 8]> = (0..256)
            .map(|k| {
                let turn = k as f32 * 2.399_963;
                let rise = [0.0, 1.0, 0.1, 0.001][k % 4] * height / (128.0 * size);
                let rise = if k % 8 < 4 { rise } else { -rise };
                let along = |by: usize| ((k * by) % 256) as f32 / 256.0 * across(size);
                let up = [16.0, 0.5 + (k % 32) as f32, (k % 31 + 1) as f32][k / 4 % 3];
                let y = up * height / 32.0;
                [
                    along(37),
                    y,
                    along(91),
                    0.0,
                    turn.cos(),
                    rise,
                    turn.sin(),
                    0.0,
                ]
            })
            .collect();
        for clear in [1u32, 8] {
            let mut gas = GpuGas::zeroed();
            let c = &mut gas.clouds[0];
            c.extent = [1920.0, height, 1080.0, 1.0];
            c.shape[3] = 0.04;
            c.light[2] = 64.0 * size;
            c.cache_lo[3] = 32.0;
            c.cache_size = [across(size), height, across(size), 128.0];
            let sky = vec![clear; 3 * 128 * 32 * 128];
            let extra: [(u32, &[u8]); 3] = [
                (0, bytemuck::bytes_of(&gas)),
                (22, bytemuck::cast_slice(&sky)),
                (26, &[0; 16]),
            ];
            let Some(steps) = run("fly", &rays, &extra) else {
                return;
            };
            let lost = steps.iter().filter(|s| **s < 0.0).count();
            assert_eq!(lost, 0, "{lost} rays never left a {height} px layer");
        }
    }
}

fn turns_to_split(
    thick: f32,
    limit: f32,
    least: f32,
    most: f32,
    share: impl Fn(f32) -> f32,
) -> u32 {
    let (mut parts, mut part) = (1, 0);
    for turn in 1..=100 {
        if parts == 1 && thick > limit {
            parts = share(thick).ceil().min(most).max(least) as u32;
            continue;
        }
        part += 1;
        if part >= parts {
            return turn;
        }
    }
    u32::MAX
}

#[test]
fn a_thick_step_always_splits_however_the_card_rounds() {
    let core = include_str!("../../cloud_core.wgsl");
    let number = |name: &str| -> f32 {
        let (_, rest) = core.split_once(&format!("const {name}: f32 = ")).unwrap();
        rest.split_once(';').unwrap().0.parse().unwrap()
    };
    let (limit, most) = (number("GAS_THICK"), number("GAS_PARTS"));
    assert!(core.contains("parts = u32(clamp(ceil(seen.w * dt / GAS_THICK), 2.0, GAS_PARTS));"));
    assert!(core.contains("for (var turn = 0u; turn <= u32(GAS_PARTS); turn = turn + 1u) {"));
    let mut stuck = 0;
    for step in -300i32..=300 {
        let thick = f32::from_bits(limit.to_bits().wrapping_add_signed(step));
        for low in 0..=3 {
            for inverted in [false, true] {
                let share = |thick: f32| {
                    let even = if inverted {
                        thick * (1.0 / limit)
                    } else {
                        thick / limit
                    };
                    f32::from_bits(even.to_bits() - low)
                };
                let turns = turns_to_split(thick, limit, 2.0, most, share);
                assert_eq!(turns, if step > 0 { 3 } else { 1 }, "{thick} {low}");
                stuck += u32::from(turns_to_split(thick, limit, 1.0, most, share) == u32::MAX);
            }
        }
    }
    assert!(stuck > 0);
    for k in 1..=4000 {
        let thick = k as f32 * 0.01;
        let turns = turns_to_split(thick, limit, 2.0, most, |t| t / limit);
        assert!(turns <= most as u32 + 1);
        assert_eq!(
            turns,
            turns_to_split(thick, limit, 1.0, most, |t| t / limit)
        );
    }
}
