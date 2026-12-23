use super::common::*;
use super::tests::corpus;
use super::tv_signal::{
    BlockBlurOp, GrainOp, JpegOp, Keeps, ShapeSetOp, ShapesOp, ShiftOp, SortOp, TilesOp, TvSignalOp,
};

use lumit_core::fx::effects::tv_signal::plan::{Moment, Plan};
use lumit_core::fx::effects::tv_signal::tiles::Tiles;
use lumit_core::fx::effects::tv_signal::{rows as tv, stages, TvSignal};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;

fn tiles(t: &Tiles) -> TilesOp {
    TilesOp {
        side: t.side,
        across: t.across,
        down: t.down,
        spans: t.spans.clone(),
        entries: t.entries.clone(),
    }
}

fn op(plan: &Plan) -> TvSignalOp {
    TvSignalOp {
        shift: plan.shift.as_ref().map(|s| ShiftOp {
            blocks: s.blocks.clone(),
            blend: s.blend,
            tiles: tiles(&s.tiles),
        }),
        sort: plan.sort.map(|s| {
            let on = s.stretches();
            SortOp {
                path: s.path,
                cos: s.cos,
                sin: s.sin,
                centre: s.centre,
                line_w: s.line_w,
                line_h: s.line_h,
                cell: s.cell,
                lines: s.lines,
                trigger: s.trigger,
                key: s.key,
                tie: s.tie,
                edge: s.edge,
                lower: s.lower,
                upper: s.upper,
                shortest: s.shortest,
                longest: s.longest,
                falling: s.falling,
                show: s.show,
                turn: s.turn,
                progress: s.progress,
                starts: on.starts,
                stretches: on
                    .list
                    .iter()
                    .map(|s| [s.line, s.first, s.count, s.at])
                    .collect(),
                cells: on.cells,
            }
        }),
        shapes: plan.shapes.as_ref().map(|s| ShapesOp {
            sets: s
                .layers
                .iter()
                .map(|l| ShapeSetOp {
                    shapes: l.shapes.clone(),
                    colour: l.colour,
                    blend: l.blend,
                })
                .collect(),
            tiles: tiles(&s.tiles),
        }),
        blur: plan.blur.as_ref().map(|b| BlockBlurOp {
            size: b.size,
            rects: b.rects.clone(),
            area: b.area,
            tiles: tiles(&b.tiles),
        }),
        jpeg: plan.jpeg.map(|j| JpegOp {
            size: j.size,
            key: j.key,
            step: j.step,
            damaged: j.damaged,
            detail: j.detail,
            levels: j.levels,
        }),
        grain: plan.grain.map(|g| GrainOp {
            seed: g.seed,
            scale: g.scale,
            layers: g.layers,
            roughness: g.roughness,
            colour: g.colour,
            depth: g.depth,
        }),
        warp: plan.warp.clone(),
        split: plan.split.map(|c| c.map(|c| [c.dx, c.dy, c.flags()])),
        keep: Keeps {
            shift: plan.keep.shift,
            sort: plan.keep.sort,
            blur: plan.keep.blur,
            jpeg: plan.keep.jpeg,
            warp: plan.keep.warp,
            split: plan.keep.split,
        },
    }
}

fn differing(a: &[f32], b: &[f32], tol: f32) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| (p - q).abs() > tol))
        .count()
}

fn base() -> TvSignal {
    TvSignal::read(Params::EMPTY)
}

fn off() -> TvSignal {
    TvSignal {
        shift_on: false,
        ..base()
    }
}

fn cases() -> Vec<(&'static str, TvSignal)> {
    let small = TvSignal {
        shift_count: 12,
        shift_across: 9.0,
        shift_down: 4.0,
        shift_width: 6.0,
        shift_width_vary: 10.0,
        shift_height: 3.0,
        shift_height_vary: 6.0,
        ..base()
    };
    let sort = TvSignal {
        sort_on: true,
        sort_lower: 10.0,
        sort_upper: 90.0,
        ..off()
    };
    vec![
        (
            "blocks screen",
            TvSignal {
                shift_blend: 8,
                ..small
            },
        ),
        (
            "blocks either way",
            TvSignal {
                shift_direction: 2,
                ..small
            },
        ),
        ("sort lines", sort),
        (
            "sort whole lines rising",
            TvSignal {
                sort_lower: 0.0,
                sort_upper: 100.0,
                sort_order: 0,
                sort_key: 4,
                sort_tie: 6,
                ..sort
            },
        ),
        (
            "sort angled cells",
            TvSignal {
                sort_angle: 30.0,
                sort_cell: 3.0,
                sort_show: tv::SHOW_RUNS,
                ..sort
            },
        ),
        (
            "sort edges capped mask",
            TvSignal {
                sort_finder: tv::FINDER_EDGES,
                sort_show: tv::SHOW_MASK,
                sort_cap: true,
                sort_longest: 6,
                sort_shortest: 2,
                ..sort
            },
        ),
        (
            "sort rays",
            TvSignal {
                sort_path: tv::PATH_RAYS,
                sort_centre_x: 20.0,
                sort_centre_y: 12.0,
                sort_show: tv::SHOW_SORTED_MAP,
                ..sort
            },
        ),
        (
            "sort circles",
            TvSignal {
                sort_path: tv::PATH_CIRCLES,
                sort_centre_x: 30.0,
                sort_centre_y: 22.0,
                sort_show: tv::SHOW_MAP,
                ..sort
            },
        ),
        (
            "sort rays, centre far off",
            TvSignal {
                sort_path: tv::PATH_RAYS,
                sort_centre_x: -5_000.0,
                sort_centre_y: 900.0,
                ..sort
            },
        ),
        (
            "sort circles, centre far off",
            TvSignal {
                sort_path: tv::PATH_CIRCLES,
                sort_centre_x: 40.0,
                sort_centre_y: -1e7,
                ..sort
            },
        ),
        (
            "shapes",
            TvSignal {
                s1_on: true,
                s1_kind: 4,
                s1_size: 12.0,
                s1_count: 20,
                s1_blend: 6,
                s2_on: true,
                s2_kind: 0,
                s2_size: 9.0,
                s2_vary: 6.0,
                s2_count: 25,
                s3_on: true,
                s3_size: 3.0,
                s3_gap: 2.0,
                s3_dashes: 4,
                s3_line: 2.0,
                ..off()
            },
        ),
        (
            "plus and cross",
            TvSignal {
                s1_on: true,
                s1_kind: 2,
                s1_size: 10.0,
                s1_count: 30,
                s2_on: true,
                s2_kind: 3,
                s2_size: 11.0,
                s2_line: 3.0,
                s2_count: 30,
                ..off()
            },
        ),
        (
            "block blur",
            TvSignal {
                blur_on: true,
                blur_size: 4.0,
                blur_width: 20.0,
                blur_height: 12.0,
                ..off()
            },
        ),
        (
            "grain",
            TvSignal {
                grain_on: true,
                grain_size: 2.0,
                grain_layers: 3,
                grain_strength: 60.0,
                ..off()
            },
        ),
        (
            "warp and split",
            TvSignal {
                warp_on: true,
                warp_waves: 3.0,
                warp_distance: 6.0,
                split_on: true,
                green_mirror_across: true,
                blue_invert: true,
                ..off()
            },
        ),
        (
            "compression",
            TvSignal {
                jpeg_on: true,
                jpeg_size: 8.0,
                jpeg_amount: 70.0,
                ..off()
            },
        ),
        (
            "compression, odd blocks with detail",
            TvSignal {
                jpeg_on: true,
                jpeg_size: 12.0,
                jpeg_amount: 60.0,
                jpeg_detail: 30.0,
                jpeg_levels: 3,
                jpeg_mix: 70.0,
                ..off()
            },
        ),
        (
            "sort half way, mixed",
            TvSignal {
                sort_progress: 50.0,
                sort_mix: 60.0,
                ..sort
            },
        ),
        (
            "half the glitch, every mix",
            TvSignal {
                amount: 50.0,
                shift_mix: 40.0,
                blur_on: true,
                blur_mix: 50.0,
                warp_on: true,
                warp_distance: 6.0,
                warp_mix: 30.0,
                split_on: true,
                split_mix: 80.0,
                ..small
            },
        ),
        (
            "in a burst",
            TvSignal {
                time_on: true,
                time_mode: tv::BURSTS,
                burst_chance: 100.0,
                jpeg_on: true,
                ..small
            },
        ),
        (
            "everything, changing by itself",
            TvSignal {
                time_on: true,
                sort_on: true,
                s1_on: true,
                blur_on: true,
                grain_on: true,
                warp_on: true,
                warp_speed: 1.5,
                split_on: true,
                ..small
            },
        ),
    ]
}

#[test]
fn wgsl_tv_signal_matches_the_cpu_oracle() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (64u32, 40u32);
    let img = corpus(w, h);
    let at = Moment { step: 5, time: 0.7 };
    for (name, case) in cases() {
        let plan = case.plan(w, h, at);
        assert!(!plan.is_identity(), "{name}");
        let mut cpu = img.clone();
        stages::run(&mut cpu, w, h, &plan);
        let tex = upload_linear_f32(&ctx, &img, w, h);
        let out = fx.tv_signal(&ctx, &tex, w, h, &op(&plan));
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let bad = differing(&cpu, &gpu, 4e-3);
        let rounds = case.jpeg_on || (case.sort_on && case.sort_progress < 100.0);
        let allowed = match case.sort_path {
            tv::PATH_RAYS | tv::PATH_CIRCLES if case.sort_on => (w * h / 100) as usize,
            _ if rounds => (w * h / 100) as usize,
            _ => 0,
        };
        assert!(bad <= allowed, "{name}: {bad} pixels differ");
        let again =
            readback_linear_f32(&ctx, &fx.tv_signal(&ctx, &tex, w, h, &op(&plan)), w, h).unwrap();
        assert_eq!(
            gpu, again,
            "{name}: the card must give the same frame twice"
        );
    }
}

#[test]
fn wgsl_tv_signal_long_lines_match_the_cpu_oracle() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (1300u32, 220u32);
    let img = corpus(w, h);
    let sort = TvSignal {
        sort_on: true,
        sort_lower: 0.0,
        sort_upper: 100.0,
        ..off()
    };
    let cases = [
        ("whole lines", sort),
        (
            "capped runs",
            TvSignal {
                sort_lower: 20.0,
                sort_upper: 80.0,
                sort_cap: true,
                sort_longest: 40,
                sort_shortest: 5,
                ..sort
            },
        ),
        (
            "rays",
            TvSignal {
                sort_path: tv::PATH_RAYS,
                sort_centre_x: 200.0,
                sort_centre_y: 120.0,
                ..sort
            },
        ),
        (
            "circles",
            TvSignal {
                sort_path: tv::PATH_CIRCLES,
                sort_centre_x: 300.0,
                sort_centre_y: 160.0,
                ..sort
            },
        ),
        (
            "compression, large blocks",
            TvSignal {
                jpeg_on: true,
                jpeg_size: 40.0,
                jpeg_amount: 80.0,
                ..off()
            },
        ),
    ];
    for (name, case) in cases {
        let plan = case.plan(w, h, Moment::default());
        let mut cpu = img.clone();
        stages::run(&mut cpu, w, h, &plan);
        let tex = upload_linear_f32(&ctx, &img, w, h);
        let gpu =
            readback_linear_f32(&ctx, &fx.tv_signal(&ctx, &tex, w, h, &op(&plan)), w, h).unwrap();
        let bad = differing(&cpu, &gpu, 4e-3);
        let allowed = match case.sort_path {
            tv::PATH_RAYS | tv::PATH_CIRCLES => (w * h / 100) as usize,
            _ if case.jpeg_on => (w * h / 100) as usize,
            _ => 0,
        };
        assert!(bad <= allowed, "{name}: {bad} pixels differ");
    }
}

#[test]
#[ignore = "timing, by hand"]
fn tv_signal_timings_at_4k() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (3840u32, 2160u32);
    let img = corpus(w, h);
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let time = |f: &dyn Fn() -> wgpu::Texture| {
        let mut best = f64::MAX;
        for _ in 0..4 {
            let t = std::time::Instant::now();
            let out = f();
            let _ = readback_linear_f32(&ctx, &out, w, h).unwrap();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        best
    };
    let floor = time(&|| tex.clone());
    eprintln!("readback alone: {floor:.1} ms");
    let heavy: Vec<(&str, TvSignal)> = vec![
        ("defaults (block shift)", base()),
        (
            "block shift, 2000 blocks",
            TvSignal {
                shift_count: 2000,
                ..base()
            },
        ),
        (
            "pixel sort, lines",
            TvSignal {
                sort_on: true,
                ..off()
            },
        ),
        (
            "pixel sort, whole lines",
            TvSignal {
                sort_on: true,
                sort_lower: 0.0,
                sort_upper: 100.0,
                ..off()
            },
        ),
        (
            "pixel sort, rays",
            TvSignal {
                sort_on: true,
                sort_path: tv::PATH_RAYS,
                sort_centre_x: 1920.0,
                sort_centre_y: 1080.0,
                ..off()
            },
        ),
        (
            "pixel sort, circles",
            TvSignal {
                sort_on: true,
                sort_path: tv::PATH_CIRCLES,
                sort_centre_x: 1920.0,
                sort_centre_y: 1080.0,
                ..off()
            },
        ),
        (
            "shapes, 3 × 3000",
            TvSignal {
                s1_on: true,
                s1_count: 3000,
                s1_size: 80.0,
                s2_on: true,
                s2_count: 3000,
                s2_size: 80.0,
                s3_on: true,
                s3_count: 3000,
                ..off()
            },
        ),
        (
            "shapes, 3 × 10000 big",
            TvSignal {
                s1_on: true,
                s1_count: 10_000,
                s1_size: 600.0,
                s2_on: true,
                s2_count: 10_000,
                s2_size: 600.0,
                s3_on: true,
                s3_count: 10_000,
                s3_size: 60.0,
                ..off()
            },
        ),
        (
            "block blur, 8 blocks",
            TvSignal {
                blur_on: true,
                blur_size: 40.0,
                ..off()
            },
        ),
        (
            "grain, 4 layers",
            TvSignal {
                grain_on: true,
                grain_layers: 4,
                ..off()
            },
        ),
        (
            "line warp and split",
            TvSignal {
                warp_on: true,
                split_on: true,
                ..off()
            },
        ),
        (
            "pixel sort, lines, no runs",
            TvSignal {
                sort_on: true,
                sort_lower: 100.0,
                sort_upper: 100.0,
                ..off()
            },
        ),
        (
            "pixel sort, rays, no runs",
            TvSignal {
                sort_on: true,
                sort_path: tv::PATH_RAYS,
                sort_lower: 100.0,
                sort_upper: 100.0,
                ..off()
            },
        ),
        (
            "compression, 8 px, every block",
            TvSignal {
                jpeg_on: true,
                jpeg_amount: 100.0,
                ..off()
            },
        ),
        (
            "compression, 64 px, every block",
            TvSignal {
                jpeg_on: true,
                jpeg_size: 64.0,
                jpeg_amount: 100.0,
                ..off()
            },
        ),
        (
            "every stage, every mix at half",
            TvSignal {
                shift_mix: 50.0,
                sort_on: true,
                sort_progress: 50.0,
                sort_mix: 50.0,
                blur_on: true,
                blur_mix: 50.0,
                jpeg_on: true,
                jpeg_mix: 50.0,
                warp_on: true,
                warp_mix: 50.0,
                split_on: true,
                split_mix: 50.0,
                ..base()
            },
        ),
    ];
    for (name, case) in heavy {
        let t0 = std::time::Instant::now();
        let plan = case.plan(w, h, Moment::default());
        let o = op(&plan);
        let plan_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ms = time(&|| fx.tv_signal(&ctx, &tex, w, h, &o));
        eprintln!(
            "{name}: {:.1} ms on the card, {plan_ms:.1} ms planning",
            (ms - floor).max(0.0)
        );
    }
}
