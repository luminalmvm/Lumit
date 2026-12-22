use super::*;
use crate::fx::presets::PresetValue::Choice;

fn corpus(w: u32, h: u32) -> Vec<f32> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let a = if (x + y) % 7 == 0 { 0.5 } else { 1.0 };
            let r = (x as f32 / w as f32).powf(1.5);
            let g = (y as f32 / h as f32) * 0.8;
            let b = ((x * 13 + y * 7) % 29) as f32 / 28.0;
            v.extend_from_slice(&[r * a, g * a, b * a, a]);
        }
    }
    v
}

fn defaults() -> Pixfrantu {
    Pixfrantu::read(crate::fx::params::Params::EMPTY)
}

fn off() -> Pixfrantu {
    Pixfrantu {
        shift_on: false,
        ..defaults()
    }
}

const STILL: Moment = Moment { step: 0, time: 0.0 };

#[test]
fn nothing_enabled_leaves_the_picture_alone() {
    let (w, h) = (24, 16);
    let src = corpus(w, h);
    let mut out = src.clone();
    let plan = off().plan(w, h, STILL);
    assert!(plan.is_identity());
    pixfrantu(&mut out, w, h, &plan);
    assert_eq!(out, src);
}

#[test]
fn transparent_barcode_layers_leave_the_picture_unchanged() {
    let p = Pixfrantu {
        s1_on: true,
        s1_kind: CENTRE_LINE,
        s1_opacity: 0.0,
        s2_on: true,
        s2_kind: DASH as u32,
        s2_opacity: 0.0,
        ..off()
    };
    let plan = p.plan(24, 16, STILL);
    assert!(plan.is_identity());
    let src = corpus(24, 16);
    let mut out = src.clone();
    pixfrantu(&mut out, 24, 16, &plan);
    assert_eq!(out, src);
}

#[test]
fn only_block_shift_is_on_by_default() {
    let p = defaults();
    assert!(p.shift_on);
    assert!(!p.time_on, "changing by itself must be asked for");
    let plan = p.plan(64, 32, STILL);
    assert!(plan.blocks.is_some());
    assert!(plan.sort.is_none() && plan.shapes.is_none() && plan.blur.is_none());
    assert!(plan.grain.is_none() && plan.warp.is_none() && plan.split.is_none());
}

#[test]
fn blocks_move_toward_the_middle_by_default() {
    let p = defaults();
    let blocks = p.blocks(1920, 1080, 0);
    assert_eq!(blocks.len(), 40);
    for b in &blocks {
        let centre = b.x + b.w / 2;
        if centre > 961 {
            assert!(b.dx <= 0, "{b:?}");
        }
        if centre < 959 {
            assert!(b.dx >= 0, "{b:?}");
        }
        assert_eq!(b.dy, 0);
        assert!(b.w >= 60 && b.w <= 300, "{b:?}");
        assert!(b.h >= 20 && b.h <= 50, "{b:?}");
    }
    let away = Pixfrantu {
        shift_direction: AWAY,
        ..p
    }
    .blocks(1920, 1080, 0);
    for (a, b) in away.iter().zip(&blocks) {
        assert_eq!(a.dx, -b.dx);
    }
}

#[test]
fn a_block_moves_its_own_pixels() {
    let (w, h) = (8, 4);
    let src = corpus(w, h);
    let b = Block {
        x: 1,
        y: 1,
        w: 2,
        h: 2,
        dx: 3,
        dy: 0,
    };
    let mut out = src.clone();
    shift_blocks(&mut out, w, h, &[b], 0);
    assert_eq!(
        px(&out, w, 4, 1),
        composite(px(&src, w, 4, 1), px(&src, w, 1, 1), 0)
    );
    assert_eq!(px(&out, w, 0, 0), px(&src, w, 0, 0));
}

#[test]
fn a_stage_seed_moves_only_its_stage() {
    let p = Pixfrantu {
        s1_on: true,
        blur_on: true,
        ..defaults()
    };
    let a = p.plan(320, 200, STILL);
    let b = Pixfrantu {
        shift_seed: p.shift_seed.wrapping_add(1),
        ..p
    }
    .plan(320, 200, STILL);
    assert_ne!(a.blocks, b.blocks);
    assert_eq!(a.shapes, b.shapes);
    assert_eq!(a.blur, b.blur);
    // The effect's own Seed moves them all.
    let c = Pixfrantu {
        seed: p.seed.wrapping_add(1),
        ..p
    }
    .plan(320, 200, STILL);
    assert_ne!(a.blocks, c.blocks);
    assert_ne!(a.shapes, c.shapes);
}

#[test]
fn time_changes_the_glitch_only_when_asked() {
    let p = defaults();
    let later = Moment { step: 7, time: 0.9 };
    assert_eq!(p.plan(320, 200, STILL), p.plan(320, 200, later));
    let on = Pixfrantu { time_on: true, ..p };
    assert_ne!(on.plan(320, 200, STILL), on.plan(320, 200, later));
    // Every moment is clean at 100 %.
    let calm = Pixfrantu {
        time_calm: 100.0,
        ..on
    };
    assert!(calm.plan(320, 200, later).is_identity());
}

#[test]
fn shapes_hit_where_they_are_drawn() {
    let ring = [RING, 10, 10, 5, 3, 0, 0, 0];
    assert!(hit(&ring, 14, 10));
    assert!(!hit(&ring, 11, 10));
    assert!(!hit(&ring, 16, 10));
    let filled = [RING, 10, 10, 5, 0, 0, 0, 0];
    assert!(hit(&filled, 10, 10));
    let boxed_outline = [BOX, 10, 10, 4, 2, 0, 0, 0];
    assert!(hit(&boxed_outline, 13, 10));
    assert!(!hit(&boxed_outline, 10, 10));
    assert!(!hit(&boxed_outline, 15, 10));
    let plus = [PLUS, 10, 10, 5, 1, 0, 0, 0];
    assert!(hit(&plus, 10, 13));
    assert!(hit(&plus, 13, 10));
    assert!(!hit(&plus, 13, 13));
    let cross = [CROSS, 10, 10, 5, 1, 0, 0, 0];
    assert!(hit(&cross, 13, 13));
    assert!(!hit(&cross, 13, 10));
    let boxed = [BOXED, 10, 10, 5, 3, 1, 0, 0];
    assert!(hit(&boxed, 12, 12));
    assert!(hit(&boxed, 15, 10));
    assert!(!hit(&boxed, 12, 10));
    let dash = [DASH, 0, 0, 30, 4, 10, 5, 0];
    assert!(hit(&dash, 3, 2));
    assert!(!hit(&dash, 7, 2));
    assert!(hit(&dash, 12, 2));
    assert!(!hit(&dash, 12, 4));
}

#[test]
fn every_shape_lies_inside_its_reach() {
    for s in [
        [RING, 10, 10, 5, 3, 0, 0, 0],
        [BOX, 10, 10, 4, 2, 0, 0, 0],
        [PLUS, 10, 10, 5, 3, 0, 0, 0],
        [CROSS, 10, 10, 5, 3, 0, 0, 0],
        [BOXED, 10, 10, 5, 3, 2, 0, 0],
        [DASH, 2, 3, 20, 6, 7, 4, 0],
    ] {
        let r = reach(&s);
        for y in -5..30 {
            for x in -5..30 {
                if hit(&s, x, y) {
                    assert!(
                        x >= r[0] && x < r[2] && y >= r[1] && y < r[3],
                        "{s:?} {x},{y}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_tiles_find_every_shape() {
    let (w, h) = (300, 170);
    let p = Pixfrantu {
        s1_on: true,
        s1_count: 300,
        s1_vary: 60.0,
        s2_on: true,
        s2_count: 200,
        s3_on: true,
        s3_count: 40,
        ..off()
    };
    let plan = p.plan(w, h, STILL).shapes.unwrap();
    assert_eq!(plan.layers.len(), 3);
    for (l, layer) in plan.layers.iter().enumerate() {
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let any = layer.shapes.iter().any(|s| hit(s, x, y));
                let found = shape_pixel(&plan, l, x, y)[3] > 0.0;
                assert_eq!(any, found, "set {l} at {x},{y}");
            }
        }
    }
}

#[test]
fn big_shapes_grow_the_tiles() {
    let p = Pixfrantu {
        s1_on: true,
        s1_count: 10_000,
        s1_size: 30_000.0,
        ..off()
    };
    let plan = p.plan(3840, 2160, STILL).shapes.unwrap();
    assert!(
        plan.entries.len() <= TILE_ENTRY_LIMIT,
        "{}",
        plan.entries.len()
    );
    assert!(plan.tile > TILE_START);
}

fn sorted(p: Pixfrantu, src: &[f32], w: u32, h: u32) -> (SortPlan, Vec<[f32; 4]>, Vec<u32>) {
    let sp = p.plan(w, h, STILL).sort.unwrap();
    let m = measures(src, w, h, &sp);
    let order = line_orders(&m, w, h, &sp);
    (sp, m, order)
}

#[test]
fn a_whole_line_run_sorts_by_its_key() {
    let (w, h) = (16, 1);
    let mut src = Vec::new();
    for x in 0..w {
        let v = ((x * 5) % 16) as f32 / 16.0 * 0.5 + 0.3;
        src.extend_from_slice(&[v, v, v, 1.0]);
    }
    let p = Pixfrantu {
        sort_on: true,
        sort_lower: 0.0,
        sort_upper: 100.0,
        sort_order: 0,
        ..off()
    };
    let (_, m, order) = sorted(p, &src, w, h);
    assert!(order.iter().all(|e| e & IN_RUN != 0));
    let keys: Vec<f32> = order.iter().map(|e| m[(e & INDEX) as usize][1]).collect();
    assert!(keys.windows(2).all(|k| k[0] <= k[1]), "{keys:?}");
    // Every cell is still there once.
    let mut seen: Vec<u32> = order.iter().map(|e| e & INDEX).collect();
    seen.sort_unstable();
    assert_eq!(seen, (0..w).collect::<Vec<_>>());
}

#[test]
fn bounds_split_the_runs_and_the_cap_shortens_them() {
    let (w, h) = (12, 1);
    let mut src = Vec::new();
    for x in 0..w {
        let v = if x == 6 { 0.05 } else { 0.5 };
        src.extend_from_slice(&[v, v, v, 1.0]);
    }
    let p = Pixfrantu {
        sort_on: true,
        sort_lower: 25.0,
        sort_upper: 80.0,
        ..off()
    };
    let (_, _, order) = sorted(p, &src, w, h);
    assert_eq!(order[6], 6, "a dark cell stays out of the runs");
    assert!(order[..6]
        .iter()
        .all(|e| e & IN_RUN != 0 && (e & INDEX) < 6));
    let capped = Pixfrantu {
        sort_cap: true,
        sort_longest: 2,
        ..p
    };
    let (_, _, order) = sorted(capped, &src, w, h);
    for pair in [0usize, 2, 4] {
        let mut got = [order[pair] & INDEX, order[pair + 1] & INDEX];
        got.sort_unstable();
        assert_eq!(got, [pair as u32, pair as u32 + 1]);
    }
}

#[test]
fn line_space_round_trips() {
    for path in [PATH_LINES, PATH_RAYS, PATH_CIRCLES] {
        let p = Pixfrantu {
            sort_on: true,
            sort_path: path,
            sort_angle: 30.0,
            sort_centre_x: 10.0,
            sort_centre_y: 8.0,
            ..off()
        }
        .plan(40, 30, STILL)
        .sort
        .unwrap();
        let mut back = 0;
        for y in 0..30 {
            for x in 0..40 {
                if let Some((u, v)) = p.inverse(x, y, 40, 30) {
                    if p.forward(u, v, 40, 30) == Some((x, y)) {
                        back += 1;
                    }
                }
            }
        }
        assert!(back > 40 * 30 * 3 / 4, "path {path}: {back}");
    }
}

#[test]
fn the_block_blur_matches_a_whole_frame_blur_inside_the_blocks() {
    let (w, h) = (96, 64);
    let src = corpus(w, h);
    let p = Pixfrantu {
        blur_on: true,
        blur_count: 3,
        blur_width: 12.0,
        blur_width_vary: 6.0,
        blur_height: 8.0,
        blur_height_vary: 4.0,
        blur_size: 5.0,
        ..off()
    };
    let b = p.plan(w, h, STILL).blur.unwrap();
    let mut out = src.clone();
    blur_blocks(&mut out, w, &b);
    let mut whole = src.clone();
    cpu::blur_gaussian(&mut whole, w, h, b.size, 1, 1.0);
    round_all(&mut whole);
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i32, y as i32);
            let i = ((y * w + x) * 4) as usize;
            let inside = b
                .rects
                .iter()
                .any(|q| xi >= q[0] && xi < q[2] && yi >= q[1] && yi < q[3]);
            let want = if inside {
                &whole[i..i + 4]
            } else {
                &src[i..i + 4]
            };
            for c in 0..4 {
                assert!((out[i + c] - want[c]).abs() < 1e-6, "{x},{y}");
            }
        }
    }
}

#[test]
fn every_stage_runs_and_stays_finite() {
    let (w, h) = (48, 32);
    let p = Pixfrantu {
        sort_on: true,
        s1_on: true,
        s2_on: true,
        s3_on: true,
        blur_on: true,
        grain_on: true,
        warp_on: true,
        split_on: true,
        time_on: true,
        ..defaults()
    };
    for path in [PATH_LINES, PATH_RAYS, PATH_CIRCLES] {
        for finder in [FINDER_BOUNDS, FINDER_EDGES] {
            for show in 0..5 {
                let mut out = corpus(w, h);
                let q = Pixfrantu {
                    sort_path: path,
                    sort_finder: finder,
                    sort_show: show,
                    ..p
                };
                pixfrantu(&mut out, w, h, &q.plan(w, h, Moment { step: 3, time: 1.5 }));
                assert!(out.iter().all(|v| v.is_finite()));
            }
        }
    }
}

#[test]
fn split_moves_each_channel_its_own_way() {
    let (w, h) = (12, 4);
    let src = corpus(w, h);
    let mut out = src.clone();
    let p = Pixfrantu {
        split_on: true,
        ..off()
    }
    .plan(w, h, STILL);
    split_channels(&mut out, w, h, p.split.as_ref().unwrap());
    // Red moves 6 to the right: pixel 7 shows red from pixel 1.
    let a = src[(7 * 4 + 3) as usize];
    let want = straight(px(&src, w, 1, 0))[0] * a;
    assert!((out[7 * 4] - want).abs() < 1e-6);
    // Green stays put.
    let want = straight(px(&src, w, 7, 0))[1] * a;
    assert!((out[7 * 4 + 1] - want).abs() < 1e-6);
}

#[test]
fn grain_stays_in_range() {
    let g = Pixfrantu {
        grain_on: true,
        grain_layers: 4,
        ..off()
    }
    .plan(64, 64, STILL)
    .grain
    .unwrap();
    for y in 0..64 {
        for x in 0..64 {
            assert!(grain_at(&g, x, y).abs() <= 1.2);
        }
    }
}

#[test]
fn the_warp_travels_with_speed() {
    let p = Pixfrantu {
        warp_on: true,
        warp_speed: 2.0,
        ..off()
    };
    let a = p.plan(64, 64, STILL).warp.unwrap();
    let b = p.plan(64, 64, Moment { step: 0, time: 0.5 }).warp.unwrap();
    assert_ne!(a, b);
    let still = Pixfrantu {
        warp_speed: 0.0,
        ..p
    };
    assert_eq!(
        still.plan(64, 64, STILL).warp,
        still.plan(64, 64, Moment { step: 0, time: 0.5 }).warp
    );
}

#[test]
fn no_glitch_amount_is_no_glitch() {
    let p = Pixfrantu {
        amount: 0.0,
        sort_on: true,
        jpeg_on: true,
        split_on: true,
        ..defaults()
    };
    assert!(p.plan(320, 200, STILL).is_identity());
}

#[test]
fn glitch_amount_scales_every_stage() {
    let full = Pixfrantu {
        blur_on: true,
        jpeg_on: true,
        grain_on: true,
        warp_on: true,
        split_on: true,
        sort_on: true,
        ..defaults()
    };
    let half = Pixfrantu {
        amount: 50.0,
        ..full
    };
    let (a, b) = (full.plan(320, 200, STILL), half.plan(320, 200, STILL));
    let (ba, bb) = (a.blocks.unwrap().0, b.blocks.unwrap().0);
    assert_eq!(bb.len(), ba.len() / 2);
    // The blocks left are the first ones, in the same places, moved half as far.
    for (x, y) in ba.iter().zip(&bb) {
        assert_eq!((x.x, x.y, x.w, x.h), (y.x, y.y, y.w, y.h));
        assert!((x.dx as f32 * 0.5 - y.dx as f32).abs() <= 1.0);
    }
    assert!((b.sort.unwrap().progress - 0.5).abs() < 1e-6);
    assert!((b.jpeg.unwrap().damaged * 2.0 - a.jpeg.unwrap().damaged).abs() < 1e-6);
    assert!((b.blur.unwrap().size * 2.0 - a.blur.unwrap().size).abs() < 1e-4);
    assert!((b.grain.unwrap().colour[0] * 2.0 - a.grain.unwrap().colour[0]).abs() < 1e-6);
    assert_eq!(b.split.unwrap()[0].dx * 2, a.split.unwrap()[0].dx);
}

#[test]
fn mix_lays_the_picture_back_over_a_stage() {
    let (w, h) = (48, 32);
    let src = corpus(w, h);
    let whole = Pixfrantu {
        shift_on: false,
        split_on: true,
        ..defaults()
    };
    let run = |p: Pixfrantu| {
        let mut out = src.clone();
        pixfrantu(&mut out, w, h, &p.plan(w, h, STILL));
        out
    };
    let full = run(whole);
    let mixed = run(Pixfrantu {
        split_mix: 25.0,
        ..whole
    });
    for ((m, f), s) in mixed.iter().zip(&full).zip(&src) {
        let want = half::f16::from_f32(f + (s - f) * 0.75).to_f32();
        assert!((m - want).abs() < 2e-3, "{m} {want}");
    }
    // A stage at no mix is not run at all.
    let none = Pixfrantu {
        split_mix: 0.0,
        ..whole
    };
    assert!(none.plan(w, h, STILL).is_identity());
}

#[test]
fn bursts_come_and_go_and_last_their_length() {
    let p = Pixfrantu {
        time_on: true,
        time_mode: BURSTS,
        burst_chance: 10.0,
        burst_length: 4,
        ..defaults()
    };
    let on: Vec<bool> = (0..400).map(|s| p.in_burst(s)).collect();
    let share = on.iter().filter(|b| **b).count();
    assert!(share > 40 && share < 250, "{share}");
    // A burst, once it starts, lasts at least its length.
    for s in 1..396 {
        if on[s] && !on[s - 1] {
            assert!(on[s..s + 4].iter().all(|b| *b), "at {s}");
        }
    }
    let still = Moment { step: 0, time: 0.0 };
    let calm = (0..400).find(|s| !on[*s as usize]).unwrap();
    assert!(p
        .plan(
            64,
            64,
            Moment {
                step: calm,
                ..still
            }
        )
        .is_identity());
    let loud = (0..400).find(|s| on[*s as usize]).unwrap();
    assert!(!p
        .plan(
            64,
            64,
            Moment {
                step: loud,
                ..still
            }
        )
        .is_identity());
    // Between bursts can leave some of the glitch.
    let rest = Pixfrantu {
        burst_rest: 30.0,
        ..p
    };
    assert!((rest.strength(calm) - 0.3).abs() < 1e-6);
}

#[test]
fn sort_progress_moves_cells_part_of_the_way() {
    assert_eq!(on_the_way(10, 2, 1.0), 10);
    assert_eq!(on_the_way(10, 2, 0.5), 6);
    assert_eq!(on_the_way(2, 10, 0.25), 8);
    assert_eq!(on_the_way(7, 7, 0.3), 7);
    let p = Pixfrantu {
        sort_on: true,
        sort_progress: 0.0,
        ..off()
    };
    assert!(p.plan(64, 64, STILL).is_identity(), "nothing has moved yet");
}

#[test]
fn compression_flattens_a_damaged_block_to_its_plane() {
    let j = JpegPlan {
        size: 8,
        key: 1,
        step: 0,
        damaged: 1.0,
        detail: 0.0,
        levels: 256,
    };
    // A ramp across the block is a plane already: it comes back as it was,
    // to the nearest of the 256 levels.
    let (w, h) = (16u32, 8u32);
    let mut img = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            let v = (x % 8) as f32 / 10.0;
            img.extend_from_slice(&[v, 0.5, 0.25, 1.0]);
        }
    }
    let mut out = img.clone();
    compress_blocks(&mut out, w, h, &j);
    for (o, i) in out.iter().zip(&img) {
        assert!((o - i).abs() <= 0.5 / 255.0 + 1e-5, "{o} {i}");
    }
    // Two levels: every channel is 0 or 1.
    let mut two = corpus(16, 16);
    compress_blocks(&mut two, 16, 16, &JpegPlan { levels: 2, ..j });
    for px in two.chunks_exact(4) {
        for c in 0..3 {
            let v = if px[3] > 0.0 { px[c] / px[3] } else { 0.0 };
            assert!(v.abs() < 1e-5 || (v - 1.0).abs() < 1e-5, "{v}");
        }
    }
    // Nothing damaged leaves the picture alone.
    let src = corpus(20, 12);
    let mut same = src.clone();
    compress_blocks(&mut same, 20, 12, &JpegPlan { damaged: 0.0, ..j });
    assert_eq!(same, src);
}

#[test]
fn every_preset_names_real_rows() {
    let schema = &<Pixfrantu as EffectMetadata>::SCHEMA;
    for preset in LOOKS {
        for (id, _) in preset.values {
            assert!(
                schema.params.iter().any(|p| p.id == *id),
                "{}: {id}",
                preset.name
            );
        }
    }
}

#[test]
fn the_preset_row_lists_every_look_and_each_names_itself() {
    assert_eq!(LOOK_NAMES.len(), LOOKS.len());
    for (i, look) in LOOKS.iter().enumerate() {
        assert_eq!(look.name, LOOK_NAMES[i]);
        assert_eq!(
            look.values.first(),
            Some(&("preset", Choice(i as u32))),
            "{}",
            look.name
        );
    }
    // Standard is the effect as it is added.
    assert_eq!(LOOKS[0].values.len(), 1);
}

#[test]
fn every_look_renders_a_distinct_sequence() {
    use crate::expression::ExpressionContext;
    use crate::fx::{markers::MarkerContext, resolved::resolve_stack};
    use crate::time::Rational;
    use std::sync::Arc;

    let (w, h) = (128, 72);
    let src = corpus(w, h);
    let mut seen = Vec::new();
    let mut inst = crate::fx::builtins::instantiate("pixfrantu").unwrap();
    for param in &mut inst.params {
        if let crate::model::EffectValue::Seed(seed) = &mut param.value {
            *seed = 42;
        }
    }
    for look in LOOKS {
        crate::fx::presets::apply(&mut inst, look, Rational::ZERO, (1920.0, 1080.0));
        let mut sequence = Vec::new();
        for t in [0.0, 0.08, 0.16, 0.2, 0.36, 0.52, 0.8] {
            let ops = resolve_stack(
                std::slice::from_ref(&inst),
                t,
                147.0,
                1.0 / 15.0,
                &MarkerContext::NONE,
                Arc::new(ExpressionContext::detached()),
            );
            let mut out = src.clone();
            if let Some(op) = ops.get(0) {
                let p = op.params;
                let plan = Pixfrantu::read(p).plan(w, h, Pixfrantu::moment(p));
                pixfrantu(&mut out, w, h, &plan);
            }
            assert!(out.iter().all(|v| v.is_finite()), "{}", look.name);
            sequence.extend(out.into_iter().map(|v| (v * 255.0).round() as u8));
        }
        for (name, previous) in &seen {
            assert!(previous != &sequence, "{} duplicates {name}", look.name);
        }
        seen.push((look.name, sequence));
    }
}

#[test]
fn shift_blend_index_only_applies_in_custom_mode() {
    let blend = |shift_blend| {
        Pixfrantu {
            shift_blend,
            shift_blend_index: 17,
            ..defaults()
        }
        .plan(128, 72, STILL)
        .blocks
        .unwrap()
        .1
    };
    assert_eq!(blend(2), 2);
    assert_eq!(blend(CUSTOM_BLEND), 17);
}

#[test]
fn pulse_toggles_only_the_selected_channel_while_the_gate_is_open() {
    let split = |pulse, pulse_gate| {
        Pixfrantu {
            split_on: true,
            red_invert: true,
            pulse,
            pulse_gate,
            ..off()
        }
        .plan(32, 16, STILL)
        .split
        .unwrap()
    };
    assert!(split(1, 0)[0].invert);
    assert!(!split(1, 1)[0].invert);
    assert!(split(0, 1)[0].invert);
    let mirrored = split(5, 1);
    assert!(mirrored[0].invert);
    assert!(!mirrored[0].mirror_x);
    assert!(mirrored[1].mirror_x);
    assert!(!mirrored[2].mirror_x);
}
