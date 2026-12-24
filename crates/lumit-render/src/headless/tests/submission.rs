use super::*;

/// **What the engine drops, the driver gets back**.
///
/// The failure this pins is not a slow leak: it is memory that comes back
/// only when something unrelated happens. Dropping a texture or a buffer
/// marks it destroyed; the driver reclaims it on the device's next
/// maintain, and an engine that renders into a cache on a worker thread —
/// never presenting, often idle — asks for one only by accident. Reported
/// from a Mac twice, the second time caught mid-act: 5 000 live buffers and
/// 6 GB, then 8 buffers and 2.9 GB moments later because a panel was
/// opened.
///
/// **This test earns its keep on macOS**, where the reclamation actually
/// went wrong and where no allocator report exists to see it — the counts
/// are what every backend keeps. It renders far more frames than the cache
/// can hold, so the great majority are evicted and dropped, and then asks
/// the driver what it still has.
///
/// It asks *twice*, a batch apart, and that is the measurement: how many
/// objects a backend rests on differs between drivers by a factor of
/// several, but a driver that never hands a dropped frame back grows by one
/// object per frame, whichever driver it is. So the gate is that the second
/// batch leaves the resting set where the first did — not a count tuned to
/// whichever backend happened to run when it was written.
#[test]
fn what_the_engine_drops_the_driver_gets_back() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    r.set_frame_texture_budget(32 * 1024 * 1024);
    let (cw, ch) = (960u32, 540u32);
    let (doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
    let store = DocumentStore::new(doc);
    let doc = store.snapshot();

    let (textures_before, buffers_before) = r.gpu_live_objects();
    /// Frames per batch: still several times what the budget above can
    /// hold, so the great majority of them are evicted and dropped.
    ///
    /// Two batches of sixty rather than two of a hundred and twenty, so the
    /// whole test does the same hundred and twenty renders it always did.
    /// The second batch is a *comparison*, not extra load, and on a backend
    /// that is leaking the extra load is not free: at two hundred and forty
    /// the Windows runner stopped asserting and started dying
    /// (`STATUS_STACK_BUFFER_OVERRUN`), which measures nothing.
    const BATCH: u64 = 60;
    let render_batch = |r: &mut HeadlessRenderer, batch: u64| {
        for i in 0..BATCH {
            // A name of its own per frame: every render is a new entry, so
            // the store must evict, exactly as a long session makes it.
            let name = batch * BATCH + i;
            let _ = r
                .render_prepared_named(
                    &doc,
                    comp_id,
                    0,
                    Quality::default(),
                    true,
                    Some(name as u128),
                )
                .expect("render");
            // The worker's own turn does this once a loop; the whole point
            // is that it is what makes the dropping stick.
            r.reclaim_gpu();
        }
    };
    // The reading is of the engine *at rest*, and at rest means the card
    // has finished: work is submitted and runs later, so a CPU that has run
    // ahead of it is holding every frame the card has not reached yet, and
    // a non-blocking reclaim cannot free those however many times it is
    // called. Reading after one is reading the backlog — which is why the
    // first version of this measurement grew with the frame count on Metal
    // and D3D12 and stayed flat on the software rasteriser, where the CPU
    // never gets ahead.
    //
    // So the measurement waits. What is still held once the queue is empty
    // is what is genuinely still held, and that is the only number a leak
    // can be read off.
    let settle = |r: &mut HeadlessRenderer| {
        r.settle_gpu();
        r.gpu_live_objects()
    };
    render_batch(&mut r, 0);
    let (textures_one, buffers_one) = settle(&mut r);
    render_batch(&mut r, 1);
    let (textures, buffers) = settle(&mut r);

    // What the engine holds at rest — the frames still in the card's cache,
    // the pooled upload textures, the shared present targets, and one
    // frame's intermediates — is a *backend's* number, not a fact about
    // this engine: 18 textures and 8 buffers on the software rasteriser
    // against 2 and 5 before the first batch, several times that on Metal
    // and on D3D12, both of which keep more of their own bookkeeping alive
    // between maintains. Pinning one of those numbers is what this test did
    // first, and it is why it failed on macOS at 65 having passed at 63 the
    // run before: it was measuring the backend rather than the leak.
    //
    // The leak has a shape no backend changes. Memory that is dropped and
    // never handed back grows by one object per frame for ever — that is
    // what "5 000 live buffers" was — so the resting set after the second
    // batch is the resting set after the first, whatever that set happens
    // to be on this driver. A little slack for what a busier one defers;
    // nothing like the batch of frames that went through it.
    let slack = BATCH / 4;
    assert!(
        textures <= textures_one + slack,
        "a second batch of {BATCH} frames must not leave a texture each \
         behind: {textures_before} before, {textures_one} after one batch, \
         {textures} after two"
    );
    assert!(
        buffers <= buffers_one + slack,
        "nor a buffer each: {buffers_before} before, {buffers_one} after \
         one batch, {buffers} after two"
    );
    let (used, budget, _) = r.frame_texture_stats();
    assert!(
        used <= budget,
        "the cache stays inside its budget: {used} of {budget}"
    );
}

/// **A frame is one command buffer, however many layers it has.**
///
/// Every pass in `lumit-gpu` used to make its own encoder and submit it, so
/// a frame cost the driver one round trip per layer and per effect —
/// measured 2026-07-31 at `layers + 2`. All of a frame's passes are in
/// order on one queue, so they are encoded once and handed over once.
///
/// The gate is the *count*, not a stopwatch. A submit is a round trip whose
/// cost does not depend on the card, so the number is the honest measure and
/// it runs anywhere — including on the software rasteriser CI uses, where a
/// timing would prove nothing (docs/16-ROADMAP.md standing rules).
///
/// What is asserted is the **shape**: the count does not grow with the layer
/// count. A fixed budget would be a fragile thing to pin, but "adding thirty
/// layers adds no submissions" is exactly the property that was lost.
///
/// The count is read off **this renderer's own context**. It used to be a
/// process-wide counter, which quietly made this test a measurement of
/// whatever else the suite happened to be rendering at the same moment:
/// green here, red on CI, where there are cores enough for two GPU tests to
/// overlap (docs/13 §7.0).
#[test]
fn a_frame_submits_once_however_many_layers_it_has() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);

    let mut submits_for = |extra: usize| -> u64 {
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
        for _ in 0..extra {
            matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        }
        let store = DocumentStore::new(doc);
        let doc = store.snapshot();
        // A first render warms every lazily-built pipeline and cache, so
        // what the second one submits is the steady state.
        let _ = r.render_rgba(&doc, comp_id, 0, 1.0).unwrap();
        let before = r.gpu.submits_so_far();
        let _ = r.render_rgba(&doc, comp_id, 0, 1.0).unwrap();
        r.gpu.submits_so_far() - before
    };

    let one = submits_for(0);
    let many = submits_for(31);
    assert_eq!(
        one, many,
        "a frame's submissions must not grow with its layers: \
         1 layer submitted {one}, 32 layers submitted {many}"
    );
    // And the constant is small — the walk's one buffer plus the read-back
    // the export path ends with, not a per-pass tail hiding under the
    // equality above.
    assert!(
        one <= 4,
        "a frame should cost a handful of submissions, not {one}"
    );
}

/// Each accumulation motion blur sample is handed to the card on its own.
///
/// A frame is one batch, and nothing a batch allocates is freed until it
/// has run. With the N sub-frame renders inside that one batch, every
/// sample's scratch was alive at once: eight samples over one 1080p layer
/// held 2.1 GB against 200 MB for the frame alone, and a card with less to
/// spare lost its device mid-frame. Submitting and waiting per sample is
/// what bounds it, and the submission count is how that shows from
/// outside: a frame with N samples submits at least N more buffers than
/// the same frame without the effect.
#[test]
fn each_accumulation_sample_is_its_own_submission() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    const SAMPLES: u64 = 4;

    let mut submits_for = |accumulate: bool| -> u64 {
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
        if accumulate {
            let mut adjust = matrix_layer("Adjust", LayerKind::Adjustment, cw, ch);
            let mut mb =
                lumit_core::fx::builtins::instantiate("accumulation_mb").expect("registered");
            for p in &mut mb.params {
                if p.id == "samples" {
                    p.value =
                        lumit_core::model::EffectValue::Float(Property::fixed(SAMPLES as f64));
                }
            }
            adjust.effects = vec![mb];
            let comp = doc.comp_mut(comp_id).expect("the comp matrix_base made");
            comp.layers.insert(0, adjust);
        }
        let store = DocumentStore::new(doc);
        let doc = store.snapshot();
        let _ = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
        let before = r.gpu.submits_so_far();
        let _ = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
        r.gpu.submits_so_far() - before
    };

    let plain = submits_for(false);
    let accumulated = submits_for(true);
    assert!(
        accumulated >= plain + SAMPLES,
        "each of the {SAMPLES} samples must be its own submission: the plain \
         frame submitted {plain}, the accumulating one {accumulated}"
    );
}

/// **A precomp's frames are cached as one unit**.
///
/// A nested comp is realised once and then served by its own name: a
/// parent edit, and a second parent frame the nested comp is static
/// across, both serve it held; an edit inside it realises it again; the
/// warm picture is byte-for-byte what a cold renderer (the export path)
/// makes; a collapsed Precomp is never cached, since its inner draws
/// composite against the parent's stack; and Clear cache empties it.
#[test]
fn a_nested_comp_is_realised_once_and_served_by_its_own_name() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            eprintln!("skipping: no GPU adapter");
            return;
        }
    };
    let red = LinearColour([0.8, 0.1, 0.1, 1.0]);
    let blue = LinearColour([0.1, 0.1, 0.8, 1.0]);
    let (mut doc, comp_id, _) = matrix_base(16, 16, red);
    let (child_doc, child_id, child_solid) = matrix_base(16, 16, blue);
    for item in child_doc.items {
        doc.items.push(item);
    }
    let layer = matrix_layer("Nested", LayerKind::Precomp { comp: child_id }, 16, 16);
    let layer_id = layer.id;
    doc.comp_mut(comp_id).unwrap().layers.insert(0, layer);
    let store = DocumentStore::new(doc);

    r.keep_effect_outputs(true);
    let _ = r
        .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
        .expect("render");
    assert_eq!(r.nested_frame_counts(), (1, 0), "a cold frame realises it");

    store
        .commit(lumit_core::ops::Op::SetTransformProperty {
            comp: comp_id,
            layer: layer_id,
            prop: lumit_core::model::TransformProp::Rotation,
            animation: lumit_core::anim::Animation::Static(30.0),
        })
        .expect("rotated");
    let doc = store.snapshot();
    let warm = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    assert_eq!(r.nested_frame_counts(), (1, 1), "served by its own name");
    let _ = r.render_rgba(&doc, comp_id, 1, 1.0).expect("render");
    assert_eq!(
        r.nested_frame_counts(),
        (1, 2),
        "a second parent frame the nested comp is static across is served too"
    );

    let mut cold = HeadlessRenderer::new().expect("a second renderer");
    let cold = cold.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    assert_eq!(warm, cold, "a warm preview is the picture an export makes");

    store
        .commit(lumit_core::ops::Op::SetSolidDef {
            def: child_solid,
            name: "Base".into(),
            colour: LinearColour([0.1, 0.8, 0.1, 1.0]),
            width: 16,
            height: 16,
        })
        .expect("recoloured");
    let inner = r
        .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
        .expect("render");
    assert_eq!(
        r.nested_frame_counts(),
        (2, 2),
        "an inner edit realises it again"
    );
    assert_ne!(inner, warm, "and the picture changed");

    store
        .commit(lumit_core::ops::Op::SetLayerCollapse {
            comp: comp_id,
            layer: layer_id,
            collapse: true,
        })
        .expect("collapsed");
    let doc = store.snapshot();
    let _ = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    let _ = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    assert_eq!(
        r.nested_frame_counts(),
        (2, 2),
        "a collapsed precomp is never cached"
    );

    r.clear_frame_textures();
    assert_eq!(r.effect_cache_stats().0 .2, 0, "Clear cache empties it");
}

/// **A Precomp under a motion-blurred adjustment is made once a frame**.
///
/// Motion blur on an adjustment layer builds everything below it again a
/// frame on, to measure the motion against. A Precomp in that neighbour is
/// the next frame's own picture of it, so the next frame finds it made,
/// playback or not, and its picture is byte for byte what a renderer that
/// never saw the neighbour makes.
#[test]
fn a_precomp_a_flow_neighbour_made_is_the_next_frames_own() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            eprintln!("skipping: no GPU adapter");
            return;
        }
    };
    let red = LinearColour([0.8, 0.1, 0.1, 1.0]);
    let blue = LinearColour([0.1, 0.1, 0.8, 1.0]);
    let (mut doc, comp_id, _) = matrix_base(64, 64, red);
    let (mut child_doc, child_id, _) = matrix_base(64, 64, blue);
    child_doc.comp_mut(child_id).unwrap().layers[0]
        .transform
        .position_x = ramp(8.0, 56.0, 1);
    for item in child_doc.items {
        doc.items.push(item);
    }
    let nested = matrix_layer("Nested", LayerKind::Precomp { comp: child_id }, 64, 64);
    let mut blur = matrix_layer("Blur", LayerKind::Adjustment, 64, 64);
    blur.effects
        .push(lumit_core::fx::builtins::instantiate("motion_blur").unwrap());
    let comp = doc.comp_mut(comp_id).unwrap();
    comp.layers.insert(0, nested);
    comp.layers.insert(0, blur);
    let doc = Arc::new(doc);

    let _ = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    assert_eq!(
        r.nested_frame_counts(),
        (2, 0),
        "the frame's own and its neighbour's"
    );
    let warm = r.render_rgba(&doc, comp_id, 1, 1.0).expect("render");
    assert_eq!(
        r.nested_frame_counts(),
        (3, 1),
        "the neighbour's is this frame's own, and only the next is made"
    );
    let mut cold = HeadlessRenderer::new().expect("a second renderer");
    let cold = cold.render_rgba(&doc, comp_id, 1, 1.0).expect("render");
    assert_eq!(warm, cold, "the picture a renderer with nothing kept makes");
}

/// A measured frame lands its milliseconds on the right rows: the layer
/// that was drawn, and the effect instance inside it that ran. Without the
/// ids threaded from the resolve through the draw list, this is where a
/// wrong (or absent) attribution shows.
#[test]
fn a_measured_frame_names_the_layer_and_the_effect_it_timed() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            eprintln!("skipping: no GPU adapter");
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.0, 0.0, 1.0]), 16, 16);
    let blur = lumit_core::fx::builtins::instantiate("blur").expect("blur exists");
    let (layer_id, effect_id) = {
        let doc = store.snapshot();
        let comp = doc.comp(comp_id).expect("comp");
        (comp.layers[0].id, blur.id)
    };
    store
        .commit(lumit_core::ops::Op::SetLayerEffects {
            comp: comp_id,
            layer: layer_id,
            effects: vec![blur],
        })
        .expect("the effect goes on the layer");

    let profiles: std::sync::Arc<std::sync::Mutex<Vec<crate::profile::FrameProfile>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = std::sync::Arc::clone(&profiles);
    r.set_profile_sink(Some(std::sync::Arc::new(move |p| {
        if let Ok(mut got) = into.lock() {
            got.push(p);
        }
    })));

    let doc = store.snapshot();
    let _ = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    assert!(profiles.lock().expect("profiles").is_empty());

    r.measure_frames(true);
    let _ = r.render_rgba(&doc, comp_id, 2, 1.0).expect("render");
    r.measure_frames(false);

    let got = profiles.lock().expect("profiles");
    let profile = got.last().expect("the measured frame reported");
    assert_eq!(profile.frame, 2);
    assert_eq!(profile.layers.len(), 1, "one layer in the comp, one row");
    let layer = &profile.layers[0];
    assert_eq!(layer.layer, layer_id, "the row is the layer that drew");
    assert_eq!(
        layer.effects.iter().map(|e| e.effect).collect::<Vec<_>>(),
        vec![effect_id],
        "the effect's own instance id carries its cost"
    );
    assert!(
        profile.total_ms >= layer.ms,
        "the frame cannot cost less than the layer inside it"
    );
    assert!(
        layer.ms >= 0.0 && layer.effects[0].ms >= 0.0,
        "measured times are real durations"
    );
}

#[test]
fn accumulation_blur_lays_its_result_over_with_its_blend() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut grey = |blend: u32, mix: f64, frame: u64| -> f32 {
        let (mut doc, comp_id, _) = matrix_base(32, 16, LinearColour([0.5, 0.5, 0.5, 1.0]));
        let mut adjust = matrix_layer("Adjust", LayerKind::Adjustment, 32, 16);
        let mut mb = lumit_core::fx::builtins::instantiate("accumulation_mb").expect("registered");
        for p in &mut mb.params {
            use lumit_core::model::EffectValue;
            match p.id.as_str() {
                "samples" => p.value = EffectValue::Float(Property::fixed(2.0)),
                "shutter_angle" => p.value = EffectValue::Float(Property::fixed(720.0)),
                "blend" => p.value = EffectValue::Choice(blend),
                "mix" => p.value = EffectValue::Float(Property::fixed(mix)),
                _ => {}
            }
        }
        adjust.effects = vec![mb];
        let comp = doc.comp_mut(comp_id).expect("the comp matrix_base made");
        comp.layers.insert(0, adjust);
        let doc = DocumentStore::new(doc).snapshot();
        let frame = r.render_rgba(&doc, comp_id, frame, 1.0).expect("render");
        let code = f32::from(frame.0[(8 * 32 + 16) * 4]) / 255.0;
        ((code + 0.055) / 1.055).powf(2.4)
    };
    let multiply = lumit_core::model::BlendMode::ALL
        .iter()
        .position(|m| *m == lumit_core::model::BlendMode::Multiply)
        .expect("Multiply") as u32;
    for (blend, mix, want) in [
        (0, 100.0, 0.5),
        (multiply, 100.0, 0.25),
        (multiply, 50.0, 0.375),
    ] {
        for frame in [0, 1, 149] {
            let got = grey(blend, mix, frame);
            assert!(
                (got - want).abs() < 0.01,
                "{blend} at {mix}, frame {frame}: {got}"
            );
        }
    }
}
