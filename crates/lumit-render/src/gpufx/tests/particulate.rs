use super::*;

#[test]
fn the_particulate_stream_agrees_with_the_cpu_reference() {
    stream_agrees_with_the_cpu_reference(None);
}

fn stream_agrees_with_the_cpu_reference(projection: Option<lumit_core::fx::points::Projection>) {
    stream_agrees_with_the_cpu_reference_of(2, projection);
}

fn stream_agrees_with_the_cpu_reference_of(
    shape: u32,
    projection: Option<lumit_core::fx::points::Projection>,
) {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (128u32, 96u32);
    let (mut inst, mut sched, mut carriage) = particulate_fixture_3d(0, 20_000, projection);

    sched.add_bursts(
        lumit_core::fx::points::Burst::Every,
        &|_| 40.0,
        &|_| 5.0,
        &|_| 0.0,
    );
    carriage.schedule = sched.clone();

    inst.motion.edge = 1;
    inst.motion.edge_margin = 0.0;

    inst.particle.size_by = 1;
    inst.emitter.shape = shape;
    if lumit_core::fx::points::emitter::EmitterShape::from_code(shape).is_outline() {
        inst.motion.turbulence_amount = 0.0;
    }
    let (packed, style, frames, curves) = particulate_pieces(inst, &carriage);
    let packed = packed.framed(w as f32, h as f32);

    let outline = lumit_core::fx::points::emitter::outline_polyline(&packed.emitter);
    let path: Vec<[f32; 4]> = outline
        .points
        .iter()
        .zip(outline.arc.iter())
        .map(|(pt, a)| [pt[0], pt[1], *a, 0.0])
        .collect();

    let density: Vec<f32> = (0..w * h)
        .flat_map(|i| {
            let v = (i % w) as f32 / w as f32;
            [v, v, v, 1.0]
        })
        .collect();
    let density_tex = lumit_gpu::fx::common::upload_linear_f32(&ctx, &density, w, h);
    let cpu = lumit_core::fx::points::closed::evaluate_dense(
        &packed,
        &sched,
        carriage.t,
        &lumit_core::mask::MaskPolyline::default(),
        0.0,
        Some(lumit_core::fx::points::closed::Density {
            rgba: &density,
            w,
            h,
        }),
    )
    .0;
    assert!(
        cpu.len() > 50,
        "the fixture made only {} particles",
        cpu.len()
    );

    let op = particulate_op(
        &packed,
        style,
        &carriage,
        &frames,
        &curves,
        &path,
        outline.length(),
        0,
        carriage.projection.map(|proj| proj.m),
        Some(&density_tex),
        0,
    );
    let tex =
        lumit_gpu::fx::common::upload_linear_f32(&ctx, &vec![0.0; (w * h * 4) as usize], w, h);
    let (count, words) = fx
        .particulate_stream(&ctx, &tex, w, h, &op)
        .expect("the stream reads back");
    assert_eq!(count as usize, cpu.len(), "live counts differ");

    let cap = op.cap as usize;
    let f = |i: usize| f32::from_bits(words[i]);

    for i in 0..cpu.len() {
        let id =
            u64::from(words[12 * cap + i * 2]) | (u64::from(words[12 * cap + i * 2 + 1]) << 32);
        assert_eq!(
            id, cpu.id[i],
            "id {i} — the compaction is not in birth order"
        );
    }
    let names = [
        "position x",
        "position y",
        "position z",
        "speed x",
        "speed y",
        "speed z",
        "age",
        "life",
        "size",
        "rotation",
    ];
    let mut worst_gap = [0.0f32; 10];
    let mut range = [0.0f32; 10];
    for i in 0..cpu.len() {
        for (k, (a, b)) in [
            (f(i * 3), cpu.position[i][0]),
            (f(i * 3 + 1), cpu.position[i][1]),
            (f(i * 3 + 2), cpu.position[i][2]),
            (f(3 * cap + i * 3), cpu.speed[i][0]),
            (f(3 * cap + i * 3 + 1), cpu.speed[i][1]),
            (f(3 * cap + i * 3 + 2), cpu.speed[i][2]),
            (f(6 * cap + i), cpu.age[i]),
            (f(7 * cap + i), cpu.life[i]),
            (f(8 * cap + i), cpu.size[i]),
            (f(9 * cap + i), cpu.rotation[i]),
        ]
        .into_iter()
        .enumerate()
        {
            worst_gap[k] = worst_gap[k].max((a - b).abs());
            range[k] = range[k].max(b.abs());
        }
    }

    for k in [0, 3] {
        let widest = range[k].max(range[k + 1]).max(range[k + 2]);
        range[k..k + 3].fill(widest);
    }
    let mut worst = 0.0f32;
    for k in 0..8 {
        let rel = worst_gap[k] / range[k].max(1e-3);
        eprintln!(
            "particulate stream: {} worst |Δ| {:.2e} over a range of {:.2e} — {rel:.2e}",
            names[k], worst_gap[k], range[k]
        );
        worst = worst.max(rel);
    }
    assert!(
        worst < 1e-5,
        "worst relative gap {worst:.2e} — the closed forms have parted"
    );
}

#[test]
fn the_particulate_draw_matches_the_cpu_reference_in_every_mode() {
    draw_matches_the_cpu_reference(None);
}

fn draw_matches_the_cpu_reference(projection: Option<lumit_core::fx::points::Projection>) {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (128u32, 96u32);

    let sprite_px: Vec<f32> = vec![0.5; (8 * 8 * 4) as usize];
    let sprite_tex = lumit_gpu::fx::common::upload_linear_f32(&ctx, &sprite_px, 8, 8);
    for mode in [0u32, 1, 2] {
        let (mut inst, sched, carriage) = particulate_fixture_3d(mode, 4_000, projection);
        inst.motion.edge = 2;
        inst.motion.edge_margin = 0.0;
        inst.particle.opacity_by = 2;
        inst.particle.colour_by = 1;

        let stop = |at: f64, c: [f32; 4], opacity: f64| lumit_core::shape::GradientStop {
            position: lumit_core::anim::Property::fixed(at),
            colour: lumit_core::shape::colour::still(lumit_core::model::LinearColour(c)),
            opacity: lumit_core::anim::Property::fixed(opacity),
            midpoint: 50.0,
        };
        inst.particle.colour_over_life = lumit_core::fx::colour_stops::ColourStops::sanitised(
            &[
                stop(35.0, [0.1, 0.9, 0.2, 1.0], 100.0),
                stop(70.0, [1.0; 4], 30.0),
            ],
            0.0,
            lumit_core::oklab::RGB,
        );
        let (packed, style, frames, curves) = particulate_pieces(inst, &carriage);
        let packed = packed.framed(w as f32, h as f32);
        let (cpu_stream, tails) = lumit_core::fx::points::closed::evaluate_with_tail(
            &packed,
            &sched,
            carriage.t,
            &lumit_core::mask::MaskPolyline::default(),
            style.streak_seconds,
        );
        let mut cpu = vec![0.0f32; (w * h * 4) as usize];
        lumit_core::fx::points::raster::draw_stream(
            &mut cpu,
            w,
            h,
            &cpu_stream,
            &tails,
            &style,
            (mode == 1).then_some(lumit_core::fx::points::raster::Sprite {
                rgba: &sprite_px,
                w: 8,
                h: 8,
            }),
        );

        if projection.is_some() {
            let mut flat_stream = cpu_stream.clone();
            flat_stream.projection = lumit_core::fx::points::Projection::FLAT;
            let mut flat = vec![0.0f32; (w * h * 4) as usize];
            lumit_core::fx::points::raster::draw_stream(
                &mut flat,
                w,
                h,
                &flat_stream,
                &tails,
                &style,
                (mode == 1).then_some(lumit_core::fx::points::raster::Sprite {
                    rgba: &sprite_px,
                    w: 8,
                    h: 8,
                }),
            );
            assert_ne!(cpu, flat, "mode {mode}: the camera moved nothing at all");
        }

        let op = particulate_op(
            &packed,
            style,
            &carriage,
            &frames,
            &curves,
            &[],
            0.0,
            mode,
            carriage.projection.map(|proj| proj.m),
            None,
            0,
        );
        let tex =
            lumit_gpu::fx::common::upload_linear_f32(&ctx, &vec![0.0; (w * h * 4) as usize], w, h);
        let out = fx.particulate(&ctx, &tex, w, h, (mode == 1).then_some(&sprite_tex), &op);
        let gpu = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, w, h).expect("readback");

        let drawn: f32 = gpu.iter().sum();
        assert!(drawn > 1.0, "mode {mode} drew nothing ({drawn})");
        let worst = cpu
            .iter()
            .zip(&gpu)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        eprintln!("particulate mode {mode}: worst |Δ| {worst:.3e}");
        assert!(worst < 2e-2, "mode {mode}: worst |Δ| {worst}");

        let again = fx.particulate(&ctx, &tex, w, h, (mode == 1).then_some(&sprite_tex), &op);
        let twice =
            lumit_gpu::fx::common::readback_linear_f32(&ctx, &again, w, h).expect("readback");
        assert_eq!(gpu, twice, "mode {mode} is not bit-stable");
    }
}

#[test]
fn the_particulate_blend_modes_match_the_cpu_reference() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (128u32, 96u32);
    let (mut inst, sched, carriage) = particulate_fixture_3d(0, 4_000, None);
    let ground: Vec<f32> = (0..w * h).flat_map(|_| [0.2, 0.1, 0.05, 1.0]).collect();
    let tex = lumit_gpu::fx::common::upload_linear_f32(&ctx, &ground, w, h);
    for blend in [6u32, 2, 8, 11, 1, 25] {
        inst.render.particle_blend = blend;
        let (packed, style, frames, curves) = particulate_pieces(inst, &carriage);
        let (stream, tails) = lumit_core::fx::points::closed::evaluate_with_tail(
            &packed,
            &sched,
            carriage.t,
            &lumit_core::mask::MaskPolyline::default(),
            style.streak_seconds,
        );
        let mut cpu = ground.clone();
        lumit_core::fx::points::raster::draw_stream_blended(
            &mut cpu, w, h, &stream, &tails, &style, None, blend,
        );
        let op = particulate_op(
            &packed,
            style,
            &carriage,
            &frames,
            &curves,
            &[],
            0.0,
            0,
            carriage.projection.map(|proj| proj.m),
            None,
            blend,
        );
        let out = fx.particulate(&ctx, &tex, w, h, None, &op);
        let gpu = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, w, h).expect("readback");
        let worst = cpu
            .iter()
            .zip(&gpu)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        eprintln!("particulate blend {blend}: worst |Δ| {worst:.3e}");
        assert!(worst < 2e-2, "blend {blend}: worst |Δ| {worst}");
        assert_ne!(gpu, ground, "blend {blend} drew nothing");
        let again = fx.particulate(&ctx, &tex, w, h, None, &op);
        let twice =
            lumit_gpu::fx::common::readback_linear_f32(&ctx, &again, w, h).expect("readback");
        assert_eq!(gpu, twice, "blend {blend} is not bit-stable");
    }
}
