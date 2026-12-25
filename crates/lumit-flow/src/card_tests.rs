use super::testutil::*;
use super::*;

fn picture(ctx: &lumit_gpu::GpuContext, g: &Gray) -> wgpu::Texture {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let texels: Vec<f32> = g
        .data
        .iter()
        .flat_map(|&v| [linear(v), linear(v), linear(v), 1.0])
        .collect();
    lumit_gpu::fx::common::upload_flow_texels(ctx, &texels, g.w as u32, g.h as u32)
}

fn read(ctx: &lumit_gpu::GpuContext, tex: &wgpu::Texture) -> Vec<[f32; 4]> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 16).next_multiple_of(256);
    let buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("card-test"),
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    ctx.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::Maintain::Wait);
    let data = buf.slice(..).get_mapped_range();
    (0..h as usize)
        .flat_map(|y| {
            let from = y * row as usize;
            bytemuck::cast_slice::<u8, [f32; 4]>(&data[from..from + w as usize * 16]).to_vec()
        })
        .collect()
}

fn apart(got: &[[f32; 4]], want: impl Fn(usize) -> [f32; 3]) -> f32 {
    let off = |(i, g): (usize, &[f32; 4])| {
        let w = want(i);
        f64::from((g[0] - w[0]).abs() + (g[1] - w[1]).abs() + (g[2] - w[2]).abs())
    };
    (got.iter().enumerate().map(off).sum::<f64>() / got.len() as f64) as f32
}

#[test]
fn a_measurement_kept_on_the_card_is_the_processors() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut engine = FlowEngine::with_context(&ctx);
    if !engine.on_card() {
        return;
    }
    let (w, h) = (213, 170);
    let scene = |dx: f32, dy: f32| {
        render(w, h, move |x, y| {
            let (sx, sy) = (x - 60.0 - dx, y - 50.0 - dy);
            if (0.0..70.0).contains(&sx) && (0.0..60.0).contains(&sy) {
                0.3 + 0.7 * detail(sx, sy, 5)
            } else {
                0.6 * perlin(x, y, 1)
            }
        })
    };
    let now = scene(0.0, 0.0);
    let (a, b) = (picture(&ctx, &now), picture(&ctx, &scene(17.0, 9.0)));
    for divisor in [1, 2] {
        let set = FlowSettings {
            divisor,
            ..FlowSettings::default()
        };
        let (on, back) = engine.flow_pair_textures(&a, &b, &set).unwrap();
        let halved = solver::downsample(&now);
        let (u, v, c) = onto::field_onto(&on, &confidence(&on, &back), &halved, &now);
        assert!(c.iter().any(|c| *c < 0.5), "some of it is uncertain");
        for turned in [false, true] {
            let sign = if turned { -1.0 } else { 1.0 };
            let field = engine.field_texture(&ctx, &a, &b, &set, turned).unwrap();
            let off = apart(&read(&ctx, &field), |i| [u[i] * sign, v[i] * sign, c[i]]);
            assert!(off < 1e-3, "the field is {off} from the processor's");
        }
        let (there, home) = engine.fields_both_ways(&ctx, [&a, &b], &set).unwrap();
        for (field, from, to) in [(there, &a, &b), (home, &b, &a)] {
            let alone = engine.field_texture(&ctx, from, to, &set, false).unwrap();
            assert!(read(&ctx, &field) == read(&ctx, &alone), "each way round");
        }
        let (f, g) = (borrow_uncertain(&on, &back), borrow_uncertain(&back, &on));
        let (cf, cg) = (confidence(&f, &g), confidence(&g, &f));
        let (tf, tg) = engine.settled_textures(&ctx, &a, &b, &set).unwrap();
        for (tex, field, conf) in [(tf, f, cf), (tg, g, cg)] {
            assert_eq!((tex.width() as usize, tex.height() as usize), (on.w, on.h));
            let off = apart(&read(&ctx, &tex), |i| [field.u[i], field.v[i], conf[i]]);
            assert!(off < 2e-3, "steadied it is {off} from the processor's");
        }
        let mut named = |b_name| {
            let names = Some([1, b_name]);
            let kept = engine.settled_between(&ctx, (&a, &b), names, &set);
            kept.unwrap()
        };
        let first = named(2);
        assert_eq!(named(2), first, "one pair is measured once");
        assert_ne!(named(3), first, "another pair is measured");
    }
    let still = engine
        .field_texture(&ctx, &a, &a, &FlowSettings::default(), false)
        .unwrap();
    assert_eq!(apart(&read(&ctx, &still), |_| [0.0, 0.0, 1.0]), 0.0);
}
