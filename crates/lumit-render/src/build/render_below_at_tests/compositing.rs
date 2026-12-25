use super::*;

// docs/08 §3.25: the whole preview Posterize path (detect → held
// below → adjustment blend) must reduce, at full coverage, to a plain render
// of the below-stack at the held time. So a posterised frame at t = 0.35
// equals `render_below_at` at tau = 0.3 bit-for-bit — the moving-scene
// pixel check. (If the code held at the frame time instead, the two would
// differ, because the text has moved between 0.3 and 0.35.)
#[test]
fn posterised_frame_equals_a_plain_render_at_the_held_time() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let engine = ctx.colour();
    let compositor = ctx.compositor();
    let fx = ctx.fx();
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = Realiser {
        ctx: ctx.clone_handle(),
        engine,
        compositor,
        fx,
        lut_cache: &lut_cache,
        fx_cache: &fx_cache,
        render_scale: 1.0,
        samples: 1,
        profiler: None,
        colour_inputs: None,
        colour_config: None,
        flow: None,
        late_clones: None,
        graph_reach: None,
    };
    let comp = posterize_comp();
    let doc = Document::new();
    let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let bg = comp.background.0.map(f64::from);

    let mut v1 = vec![comp.id];
    let draws = build_comp_draws(
        &std::sync::Arc::new(doc.clone()),
        &comp,
        0.35,
        &pixels,
        &mut v1,
    );
    let posterised =
        realiser.realise(comp.camera_pose(0.35), comp.width, comp.height, bg, &draws);
    let posterised_bytes = engine
        .readback8(
            &ctx,
            &engine.display(&ctx, &posterised, lumit_gpu::DisplayParams::NEUTRAL),
        )
        .unwrap();

    let below = &comp.layers[1..];
    let mut v2 = vec![comp.id];
    // frame_t = 0.35 matches what the posterise adjustment passes (its own
    // frame time), so the two below-renders build the identical draws.
    let held = render_below_at(
        &realiser,
        &std::sync::Arc::new(doc.clone()),
        &comp,
        below,
        0.3,
        0.35,
        None,
        &pixels,
        &mut v2,
    );
    let held_bytes = engine
        .readback8(
            &ctx,
            &engine.display(&ctx, &held, lumit_gpu::DisplayParams::NEUTRAL),
        )
        .unwrap();

    assert_eq!(
        posterised_bytes, held_bytes,
        "a full-coverage posterised frame must equal a plain render at the held time"
    );
}

#[test]
fn accumulation_still_scene_is_identity_and_moving_scene_smears() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let engine = ctx.colour();
    let compositor = ctx.compositor();
    let fx = ctx.fx();
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = Realiser {
        ctx: ctx.clone_handle(),
        engine,
        compositor,
        fx,
        lut_cache: &lut_cache,
        fx_cache: &fx_cache,
        render_scale: 1.0,
        samples: 1,
        profiler: None,
        colour_inputs: None,
        colour_config: None,
        flow: None,
        late_clones: None,
        graph_reach: None,
    };
    let doc = Document::new();
    let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let render = |comp: &Composition, t: f64| -> Vec<u8> {
        let mut v = vec![comp.id];
        let draws =
            build_comp_draws(&std::sync::Arc::new(doc.clone()), comp, t, &pixels, &mut v);
        let bg = comp.background.0.map(f64::from);
        let tex = realiser.realise(comp.camera_pose(t), comp.width, comp.height, bg, &draws);
        engine
            .readback8(
                &ctx,
                &engine.display(&ctx, &tex, lumit_gpu::DisplayParams::NEUTRAL),
            )
            .unwrap()
    };

    // STILL scene: a static text below a 4-sample accumulation adjustment must
    // be a bit-exact identity — every sub-frame render is equal, so their
    // average is the plain composite (1/4 is exact in fp16, four copies sum
    // back exactly), and the full-coverage blend lays it back unchanged.
    //
    // On a software rasteriser (lavapipe in Linux CI) the two paths can land
    // one 8-bit step apart: the sum-and-divide runs through different fp16
    // rounding than the single composite, and an implementation is free to
    // round intermediates differently from hardware. The identity is still
    // checked there — within one step, which a genuinely broken accumulation
    // (wrong weights, dropped samples) would blow past — while real GPUs,
    // the platform Lumit actually renders on, must match to the bit.
    let still_text = text_layer(120.0);
    let still_plain = comp_with(30, vec![still_text.clone()]);
    let still_acc = comp_with(30, vec![accumulation_adjustment(4.0), still_text]);
    let (plain_still, acc_still) = (render(&still_plain, 0.5), render(&still_acc, 0.5));
    if ctx.software {
        let worst = plain_still
            .iter()
            .zip(&acc_still)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            worst <= 1,
            "a still scene averaged over N must equal the plain composite \
             (software adapter: within one 8-bit step; worst was {worst})"
        );
    } else {
        assert_eq!(
            plain_still, acc_still,
            "a still scene averaged over N must equal the plain composite bit-for-bit"
        );
    }

    let mut moving_text = text_layer(0.0);
    moving_text.transform.position_x = ramp(0.0, 200.0);
    let moving_plain = comp_with(2, vec![moving_text.clone()]);
    let moving_acc = comp_with(2, vec![accumulation_adjustment(4.0), moving_text]);
    let plain = render(&moving_plain, 0.5);
    let smeared = render(&moving_acc, 0.5);
    assert_ne!(
        plain, smeared,
        "a moving scene must smear (differ from the plain composite)"
    );
    let (w, h) = (320usize, 180usize);
    let text_cols = |b: &[u8]| {
        (0..w)
            .filter(|&x| (0..h).any(|y| b[(y * w + x) * 4] > 130))
            .count()
    };
    assert!(
        text_cols(&smeared) > text_cols(&plain),
        "the smear must widen the covered columns: plain {}, smeared {}",
        text_cols(&plain),
        text_cols(&smeared)
    );
}

#[test]
fn an_adjustment_fast_motion_blur_smears_the_composite_below() {
    let Some(rig) = FlowRig::new() else {
        return;
    };
    let doc = Document::new();
    let text = sweeping_text(400.0);
    let plain = comp_with(10, vec![text.clone()]);
    let blurred = comp_with(10, vec![flow_adjustment(&["motion_blur"]), text]);

    let a = rig.render(&doc, &plain, 0.5);
    let b = rig.render(&doc, &blurred, 0.5);
    assert_ne!(
        a, b,
        "Motion blur on an adjustment layer must smear the composite \
         below it, not pass it through"
    );
    assert_eq!(
        b,
        rig.render(&doc, &blurred, 0.5),
        "and the measurement is deterministic: two runs, one picture"
    );
    let (w, h) = (320usize, 180usize);
    assert!(
        lit_columns(&b, w, h) > lit_columns(&a, w, h),
        "the streak must widen what the frame covers: plain {}, smeared {}",
        lit_columns(&a, w, h),
        lit_columns(&b, w, h)
    );
}

#[test]
fn an_adjustment_motion_blur_does_not_measure_across_a_cut() {
    let Some(rig) = FlowRig::new() else {
        return;
    };
    let doc = Document::new();
    let cut = lumit_core::time::CompTime(Rational::new(6, 10).unwrap());
    let mut shot = sweeping_text(100.0);
    shot.out_point = cut;
    let mut next = text_layer(0.0);
    next.transform.position_x = ramp(300.0, -100.0);
    next.in_point = cut;
    let blur = flow_adjustment(&["datamosh", "motion_blur"]);
    let with_next = comp_with(10, vec![blur.clone(), next, shot.clone()]);
    let alone = comp_with(10, vec![blur, shot.clone()]);
    let smeared = rig.render(&doc, &with_next, 0.5);
    assert!(
        smeared == rig.render(&doc, &alone, 0.5),
        "the shot after the cut is not read as motion"
    );
    let mosh = comp_with(10, vec![flow_adjustment(&["datamosh"]), shot]);
    assert!(
        smeared != rig.render(&doc, &mosh, 0.5),
        "and Motion blur still smears it, beside Datamosh"
    );
}
