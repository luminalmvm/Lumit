use std::time::Instant;
fn main() {
    let ctx = own();
    let mut e = lumit_flow::FlowEngine::with_context(&ctx);
    let (w, h) = (1920usize, 1080usize);
    let img = |dx: usize| -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let (x, y) = ((i % w + dx) as f32, (i / w) as f32);
                let n = ((i % w + dx) as u32).wrapping_mul(374761393)
                    ^ ((i / w) as u32).wrapping_mul(668265263);
                let n = ((n ^ (n >> 13)).wrapping_mul(1274126177) >> 24) as f32;
                let block = if ((x as u32 / 97) + (y as u32 / 61)) % 3 == 0 {
                    35.0
                } else {
                    0.0
                };
                let v = 90.0
                    + block
                    + 40.0 * (x * 0.05).sin()
                    + 40.0 * (y * 0.07 + x * 0.011).cos()
                    + n * 0.08;
                [v as u8, (v * 0.8) as u8, (v * 0.5) as u8, 255]
            })
            .collect()
    };
    let (a, b) = (img(0), img(3));
    let mut set = lumit_flow::FlowSettings::default();
    if let Ok(v) = std::env::var("REFINE") {
        set.refine_iters = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("ITERS") {
        set.iterations = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("DIV") {
        set.divisor = v.parse().unwrap();
    }
    println!("{} divisor {}", e.backend(), set.divisor);
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    if std::env::var("DEEP").is_ok() {
        use lumit_flow::synth::Samples;
        let deep = |v: &[u8]| -> Vec<u8> {
            v.iter()
                .flat_map(|c| (f32::from(*c) / 255.0).to_le_bytes())
                .collect()
        };
        let wide = |v: &[u8]| -> Vec<u8> {
            v.iter()
                .flat_map(|c| (u16::from(*c) * 257).to_le_bytes())
                .collect()
        };
        let (fa, fb, wa, wb) = (deep(&a), deep(&b), wide(&a), wide(&b));
        let (ga, gb, _) = lumit_flow::flow_grays(&a, &b, w, h, &set);
        let (f, r) = e.flow_pair_with(&ga, &gb, &set);
        let (sf, sr) = (
            lumit_flow::borrow_uncertain(&f, &r),
            lumit_flow::borrow_uncertain(&r, &f),
        );
        let pair = e.steadied_pair(&ga, &gb, &set).unwrap();
        let engine = lumit_gpu::ColourEngine::new(&ctx);
        let (ta, tb) = (
            engine.upload_float_frame(&ctx, &fa, w as u32, h as u32),
            engine.upload_float_frame(&ctx, &fb, w as u32, h as u32),
        );
        for _ in 0..4 {
            let t = Instant::now();
            let cpu = e.synthesize_at_f32(&fa, &fb, w, h, &sf, &sr, 0.4, &set);
            let c = ms(t);
            let t = Instant::now();
            let _ = e
                .paint(&wa, &wb, w, h, Samples::Wide, &pair, 0.4, &set)
                .unwrap();
            let d = ms(t);
            let t = Instant::now();
            let _ = e
                .paint(&fa, &fb, w, h, Samples::Float, &pair, 0.4, &set)
                .unwrap();
            let g = ms(t);
            let t = Instant::now();
            let (f, r) = e.flow_pair_textures(&ta, &tb, &set).unwrap();
            let (sf, sr) = (
                lumit_flow::borrow_uncertain(&f, &r),
                lumit_flow::borrow_uncertain(&r, &f),
            );
            let bytes = |t: &wgpu::Texture| -> Vec<u8> {
                engine
                    .readback_linear_f32(&ctx, t)
                    .unwrap()
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect()
            };
            let (pa, pb) = (bytes(&ta), bytes(&tb));
            let px = e.synthesize_at_f32(&pa, &pb, w, h, &sf, &sr, 0.4, &set);
            let _ = engine.upload_float_frame(&ctx, &px, w as u32, h as u32);
            ctx.device.poll(wgpu::Maintain::Wait);
            let old = ms(t);
            let t = Instant::now();
            let _ = e.picture_between(&ta, &tb, 0.4, &set).unwrap();
            ctx.device.poll(wgpu::Maintain::Wait);
            let half = lumit_flow::FlowSettings { divisor: 2, ..set };
            let t2 = Instant::now();
            let (f, r) = e.flow_pair_textures(&ta, &tb, &half).unwrap();
            let conf = lumit_flow::confidence(&f, &r);
            let (u, v, c2) = lumit_flow::field_to_size(&f, &conf, w, h);
            let _ = lumit_gpu::fx::common::upload_flow_field(&ctx, &u, &v, &c2, w as u32, h as u32);
            ctx.queue.submit([]);
            ctx.device.poll(wgpu::Maintain::Wait);
            let mb = ms(t2);
            let t2 = Instant::now();
            let _ = e.measured_texture(&ta, &tb, &half, false).unwrap();
            ctx.device.poll(wgpu::Maintain::Wait);
            println!("motion for an effect: before {mb:.1} after {:.1}", ms(t2));
            println!("processor {c:.1}, sixteen bit {d:.1}, float {g:.1}, picture before {old:.1} after {:.1} ({})", ms(t), cpu.len());
        }
        return;
    }
    for _ in 0..5 {
        let t = Instant::now();
        let (ga, gb, _) = lumit_flow::flow_grays(&a, &b, w, h, &set);
        let g = ms(t);
        let t = Instant::now();
        let (f, r) = e.flow_pair_with(&ga, &gb, &set);
        let m = ms(t);
        let t = Instant::now();
        let (sf, sr) = (
            lumit_flow::borrow_uncertain(&f, &r),
            lumit_flow::borrow_uncertain(&r, &f),
        );
        let s = ms(t);
        if let Ok(p) = std::env::var("DUMP") {
            let mut o = Vec::new();
            for x in [&f, &r] {
                for v in x.u.iter().chain(&x.v) {
                    o.extend(v.to_le_bytes());
                }
                o.extend(&x.valid);
            }
            std::fs::write(p, o).unwrap();
        }
        let t = Instant::now();
        let o = e.synthesize_at(&a, &b, w, h, &sf, &sr, 0.4, &set);
        let y = ms(t);
        let t = Instant::now();
        let pair = e.steadied_pair(&ga, &gb, &set).unwrap();
        let c = e
            .paint(
                &a,
                &b,
                w,
                h,
                lumit_flow::synth::Samples::Byte,
                &pair,
                0.4,
                &set,
            )
            .unwrap();
        let c1 = ms(t);
        let t = Instant::now();
        let _ = e
            .paint(
                &a,
                &b,
                w,
                h,
                lumit_flow::synth::Samples::Byte,
                &pair,
                0.7,
                &set,
            )
            .unwrap();
        let c2 = ms(t);
        let diff = o.iter().zip(&c).filter(|(x, y)| x != y).count();
        let most = o.iter().zip(&c).map(|(x, y)| x.abs_diff(*y)).max();
        println!("on card {c1:.1}, second phase {c2:.1}, differ {diff} most {most:?}");
        println!(
            "grays {g:.1} solve+readback {m:.1} steady {s:.1} synth {y:.1} ({} {}x{})",
            o.len(),
            f.w,
            f.h
        );
    }
}

fn own() -> lumit_gpu::GpuContext {
    let i = wgpu::Instance::default();
    let a = pollster::block_on(i.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
    let t = if std::env::var("TIMED").is_ok() {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    let c = a.limits();
    let big = std::env::var("BIG").is_ok();
    let (d, q) = pollster::block_on(a.request_device(
        &wgpu::DeviceDescriptor {
            required_features: t,
            required_limits: wgpu::Limits {
                max_buffer_size: c.max_buffer_size,
                max_storage_buffer_binding_size: c.max_storage_buffer_binding_size,
                max_compute_invocations_per_workgroup: if big {
                    c.max_compute_invocations_per_workgroup
                } else {
                    256
                },
                max_compute_workgroup_storage_size: if big {
                    c.max_compute_workgroup_storage_size
                } else {
                    16384
                },
                ..Default::default()
            },
            ..Default::default()
        },
        None,
    ))
    .unwrap();
    lumit_gpu::GpuContext::from_parts(d, q)
}
