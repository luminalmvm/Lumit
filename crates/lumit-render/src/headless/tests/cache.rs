use super::*;

/// **A dropped-on Lens flare puts light on the frame**.
///
/// The gate the flare never had: its kernels are checked against the CPU
/// reference and its bake against its cache, but nothing rendered a whole
/// comp through the real path and looked at the pixels. The regression it
/// pins is what that gap hid — the flare declares a `blend` of its own,
/// under the id its Blend row is injected on, so the seam blended the
/// finished flare a second time by an index into the wrong menu: a fresh
/// flare's Add (index 1) came back as the layer modes' Darken against the
/// untouched input, and every flare on anything darker than itself
/// rendered nothing at all.
#[test]
fn a_default_lens_flare_lights_the_frame() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([0.0, 0.0, 0.0, 1.0]), 256, 256);
    let mut doc = (*store.snapshot()).clone();
    let mut flare =
        lumit_core::fx::builtins::instantiate("lens_flare").expect("the flare is a builtin");
    // Nothing else touched: the light in frame is the one thing a 256²
    // comp needs that the 1080p schema default does not give it.
    for p in &mut flare.params {
        if p.id == "light_x" || p.id == "light_y" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(128.0));
        }
    }
    for item in &mut doc.items {
        if let ProjectItem::Composition(c) = item {
            let c = Arc::make_mut(c);
            if c.id == comp_id {
                c.width = 256;
                c.height = 256;
                c.layers[0].effects.push(flare.clone());
            }
        }
    }
    let doc = Arc::new(doc);
    let (rgba, w, h) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame");
    let peak = rgba
        .chunks(4)
        .map(|p| p[0].max(p[1]).max(p[2]))
        .max()
        .unwrap_or(0);
    assert!(
        peak > 0,
        "a flare on a black comp must light it ({w}×{h}, brightest pixel {peak})"
    );
}

#[test]
fn unknown_comp_is_an_error() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, _comp_id) = doc_with_solid(LinearColour([1.0, 1.0, 1.0, 1.0]), 4, 4);
    let doc = store.snapshot();
    let err = r.render_rgba(&doc, Uuid::now_v7(), 0, 1.0);
    assert!(err.is_err(), "an unknown comp id yields an error");
}

/// **The drag contract.** Re-rendering the same frame of a document whose
/// only difference is a dragged value must not decode again: the pixels are
/// the same, only what is done with them changed. This is the whole reason
/// the interactive path exists, so it is asserted on the decode counter
/// rather than on timing.
///
/// Moving to a different frame *must* decode, or the fast path would be
/// serving stale pixels — so that is asserted in the same test, which means
/// a regression that simply never decodes cannot pass it.
#[test]
fn a_value_drag_recomposites_without_decoding_again() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([0.0, 0.0, 1.0, 1.0]), 16, 16);
    let doc = store.snapshot();
    let q = crate::plan::Quality::default();

    r.render_preview(&doc, comp_id, 0, q, 1.0).expect("first");
    let after_first = r.decoded_frames();
    assert_eq!(after_first, 1, "the first frame decodes");

    let layer = doc.comp(comp_id).expect("comp").layers[0].id;
    for tick in 1..=10 {
        let comp = doc.comp(comp_id).expect("comp");
        let patched = crate::build::patch_layer_prop(
            comp,
            layer,
            lumit_core::model::TransformProp::Rotation,
            f64::from(tick) * 3.0,
        );
        let mut dragging = (*doc).clone();
        if let Some(c) = dragging.comp_mut(comp_id) {
            *c = patched.clone();
        }
        r.render_preview(&std::sync::Arc::new(dragging.clone()), comp_id, 0, q, 1.0)
            .expect("drag tick");
    }
    assert_eq!(
        r.decoded_frames(),
        after_first,
        "ten drag ticks must decode nothing — the pixels never changed"
    );

    r.render_preview(&doc, comp_id, 1, q, 1.0).expect("frame 1");
    assert_eq!(
        r.decoded_frames(),
        after_first + 1,
        "moving the playhead must decode"
    );
}

/// **The VRAM final-frame cache.** A committed frame rendered twice is
/// composited once — the second `render_prepared` is served from the card
/// (the hit counter proves it). A drag's provisional render must neither
/// read the cache (it would show the pre-drag picture) nor store into it
/// (it would poison later reads), and an owner-driven clear empties it —
/// the hook Settings → Clear cache pulls. Note what is NOT here any more: a
/// committed edit no longer clears anything, because the names are content
/// hashes and an edit simply asks for different ones.
#[test]
fn a_cacheable_frame_is_served_from_vram_and_a_drag_never_is() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.5, 0.0, 1.0]), 8, 8);
    let doc = store.snapshot();
    let q = crate::plan::Quality::default();

    r.render_prepared(&doc, comp_id, 0, q, false, true)
        .expect("first render");
    assert_eq!(r.frame_texture_hits(), 0, "a cold frame renders");
    r.render_prepared(&doc, comp_id, 0, q, false, true)
        .expect("second render");
    assert_eq!(r.frame_texture_hits(), 1, "the revisit is served from VRAM");

    // A drag render: nothing is banked, and a repeat of it does not read the
    // cache either. Counted rather than looked up by name, because in a comp
    // this static every frame has the SAME name — a constant span hashes
    // identically (docs/06 §5.2), which is the content key doing its job.
    let held = r.frame_texture_stats().2;
    r.render_prepared(&doc, comp_id, 1, q, false, false)
        .expect("drag render");
    assert_eq!(
        r.frame_texture_stats().2,
        held,
        "provisional pixels are never banked"
    );
    r.render_prepared(&doc, comp_id, 1, q, false, false)
        .expect("drag render again");
    assert_eq!(
        r.frame_texture_hits(),
        1,
        "a drag render never reads the cache"
    );

    r.clear_frame_textures();
    assert_eq!(r.frame_texture_stats().2, 0, "Clear cache drops all");
}

/// **The demotion ladder** (docs/06 §5.3, §5.1): a frame squeezed out of
/// VRAM is read back off the card rather than dropped, and can go straight
/// back up as a texture without being composited again. The read-back is
/// started at eviction time and collected later, so it never makes the
/// preview wait — this test polls until it lands.
#[test]
fn an_evicted_frame_comes_back_down_and_can_go_back_up() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    // A composited frame, not one put in by hand: only a frame the renderer
    // actually made is read back when it goes (one promoted UP the ladder is
    // already held below, so demoting it again would be pure traffic — the
    // rule that stops a long scrub reading the same frames off the card over
    // and over).
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.0, 0.0, 1.0]), 8, 8);
    let mut doc = (*store.snapshot()).clone();
    let q = crate::plan::Quality::default();
    r.copy_viewer_readbacks_in_background();
    r.set_frame_texture_budget(8 * 8 * 4 + 64);
    let prepared = r
        .render_prepared(
            &std::sync::Arc::new(doc.clone()),
            comp_id,
            0,
            q,
            false,
            true,
        )
        .expect("composite the frame the ladder will demote");
    let first = r
        .frame_key(&std::sync::Arc::new(doc.clone()), comp_id, 0, q)
        .expect("a solid-only comp is nameable");
    let (_, _, expected) = r.read_back_prepared(&prepared).expect("reference pixels");

    // A different picture of the same frame — a dimmed solid — so the name
    // differs and the first entry is evicted rather than replaced.
    if let Some(comp) = doc.comp_mut(comp_id) {
        comp.layers[0].transform.opacity = lumit_core::anim::Property::fixed(30.0);
    }
    r.render_prepared(
        &std::sync::Arc::new(doc.clone()),
        comp_id,
        0,
        q,
        false,
        true,
    )
    .expect("composite a second picture, evicting the first");
    assert!(!r.has_frame_texture(first, false), "the first was evicted");

    let mut demoted = Vec::new();
    for _ in 0..200 {
        demoted = r.poll_demotions();
        if !demoted.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(demoted.len(), 1, "the evicted frame came back down");
    assert_eq!(demoted[0].key, first, "under the name it was held by");
    assert_eq!((demoted[0].width, demoted[0].height), (8, 8));
    assert_eq!(
        *lumit_cache::pack::pixels(&demoted[0].rgba, 8, 8).expect("a whole frame"),
        *expected,
        "the demotion preserves the pixels"
    );

    let back = r
        .upload_frame_texture(demoted[0].promotion())
        .expect("a demoted frame can be promoted again");
    assert_eq!(back.size(), (8, 8));
    assert!(r.has_frame_texture(first, false), "held on the card again");

    assert!(
        r.upload_frame_texture(Promotion {
            bytes: &demoted[0].rgba[..16],
            ..demoted[0].promotion()
        })
        .is_none(),
        "a short entry is refused, never uploaded"
    );

    // And a frame that came back UP is not sent down again when it goes: it
    // is already held below, so a re-eviction costs no read-back at all.
    // (Other frames may well come down in the meantime — the one thing that
    // must not appear again is this key.)
    if let Some(comp) = doc.comp_mut(comp_id) {
        comp.layers[0].transform.opacity = lumit_core::anim::Property::fixed(70.0);
    }
    r.render_prepared(
        &std::sync::Arc::new(doc.clone()),
        comp_id,
        0,
        q,
        false,
        true,
    )
    .expect("a third picture takes the promoted frame's place");
    assert!(
        !r.has_frame_texture(first, false),
        "the promoted frame went"
    );
    let mut came_down = Vec::new();
    for _ in 0..40 {
        came_down.extend(r.poll_demotions().into_iter().map(|d| d.key));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        !came_down.contains(&first),
        "a promoted frame is not read back a second time"
    );

    r.set_frame_texture_budget(4 * (8 * 8 * 4 + 64));
    r.upload_frame_texture(demoted[0].promotion())
        .expect("held on the card and below");
    if let Some(comp) = doc.comp_mut(comp_id) {
        comp.layers[0].transform.opacity = lumit_core::anim::Property::fixed(50.0);
    }
    let doc = std::sync::Arc::new(doc);
    let newest = r.frame_key(&doc, comp_id, 0, q).expect("nameable");
    r.render_prepared(&doc, comp_id, 0, q, false, true)
        .expect("a fourth picture beside it");
    let parked = |key: u128| key != first && key != newest;
    assert!(
        r.start_backup(&parked),
        "a frame already held below doesn't stop the next one being copied"
    );
}

/// **A parameter the music drives is the same number in both renders** -
/// and it is a number, not silence.
///
/// The row the matrix was missing: a Brightness on a solid, driven through
/// a Remap by the level of a track on another layer. Two things are checked,
/// and the second is the one that would have caught the gap this closes:
/// the interactive and export paths agree pixel for pixel, **and** the
/// driven picture differs from the same comp with the wire cut. Before the
/// tap was wired the driver read nought in both renders, so the first
/// assertion passed on a picture that had ignored the music entirely.
#[test]
fn the_preview_and_export_paths_agree_on_an_audio_driven_comp() {
    use lumit_core::fx::drivers::audio_level::{SOURCE_CLIP, SOURCE_LAYER, SOURCE_THIS_COMP};

    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    // Every source the node offers, because each of the three is a
    // different set of the mixer's jobs and a mode that agreed with itself
    // but not with the other render would be a mode nobody had checked.
    for source in [SOURCE_THIS_COMP, SOURCE_LAYER, SOURCE_CLIP] {
        let Some((doc, comp_id)) = audio_driven_doc(source) else {
            eprintln!("no ffmpeg CLI: the audio-driven row is skipped");
            return;
        };
        let mut unwired = doc.clone();
        unwired.comp_mut(comp_id).expect("comp").layers[0]
            .graph
            .edges
            .pop();

        let doc = std::sync::Arc::new(doc);
        let (preview, pw, ph) = r
            .render_preview(&doc, comp_id, 0, crate::plan::Quality::default(), 1.0)
            .expect("preview render");
        let (export, ew, eh) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("export render");
        assert_eq!((pw, ph), (ew, eh), "both paths render at the comp's size");
        assert_eq!(
            preview, export,
            "source {source}: a driven parameter must reach the same value in both renders"
        );

        let (silent, _, _) = r
            .render_rgba(&std::sync::Arc::new(unwired), comp_id, 0, 1.0)
            .expect("unwired render");
        assert_ne!(
            export, silent,
            "source {source}: the driver must actually read the sound - equal pixels \
             mean it read silence"
        );
    }
}

/// **Layers under a full-frame opaque solid are not rendered**, and
/// the picture cannot tell. The same comp is rendered with the cull live
/// and with it refused — a Null on top whose matte names the bottom layer
/// is a reference to a layer below, which switches the cull off without
/// adding a pixel — and the two must be byte-identical, for a solid
/// underneath, for a turned cover scaled up until it clears the frame, and
/// (where ffmpeg can write the fixture) for footage. The
/// draw list proves the cull engaged; the export path stays identical to
/// the interactive one.
#[test]
fn layers_under_a_full_frame_opaque_solid_are_culled_without_changing_a_pixel() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    // A reference from above to the bottom layer refuses the cull, and a
    // Null draws nothing, so the picture is the same either way.
    let refuse_cull = |doc: &mut Document, comp_id: Uuid| {
        let comp = doc.comp_mut(comp_id).expect("comp");
        let bottom = comp.layers.last().expect("a layer").id;
        let mut null = matrix_layer("Ref", LayerKind::Null, cw, ch);
        null.matte = Some(lumit_core::model::MatteRef {
            layer: bottom,
            channel: lumit_core::model::MatteChannel::Alpha,
            inverted: false,
            source: Default::default(),
        });
        comp.layers.insert(0, null);
    };
    let cover = |doc: &mut Document, comp_id: Uuid, turn: f64| {
        let solid = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: solid,
            name: "Cover".into(),
            colour: LinearColour([0.1, 0.6, 0.2, 1.0]),
            width: cw,
            height: ch,
            extra: serde_json::Map::new(),
        }));
        let mut layer = matrix_layer("Cover", LayerKind::Solid { def: solid }, cw, ch);
        if turn != 0.0 {
            layer.transform.rotation = Property::fixed(turn);
            layer.transform.scale_x = Property::fixed(400.0);
            layer.transform.scale_y = Property::fixed(400.0);
        }
        doc.comp_mut(comp_id).expect("comp").layers.insert(0, layer);
    };

    let mut scenes: Vec<(&str, Document, Uuid, f64)> = Vec::new();
    let (solid_doc, solid_comp, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
    scenes.push(("a solid underneath", solid_doc, solid_comp, 0.0));
    let (turned_doc, turned_comp, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
    scenes.push(("a turned cover", turned_doc, turned_comp, 30.0));
    let fixture = footage_fixture();
    match &fixture {
        Some((_dir, clip)) => {
            let mut doc = Document::new();
            let item = Uuid::now_v7();
            doc.items.push(ProjectItem::Footage(FootageItem {
                sequence: None,
                id: item,
                name: "fixture.mp4".into(),
                media: lumit_core::model::MediaRef {
                    relative_path: "fixture.mp4".into(),
                    absolute_path: clip.to_string_lossy().into_owned(),
                    fingerprint: None,
                    extra: serde_json::Map::new(),
                },
                extra: serde_json::Map::new(),
                colour_space: None,
                source_layer: None,
                interpretation: Default::default(),
            }));
            let comp_id = push_comp(&mut doc, "Scene", cw, ch);
            let clip_layer = matrix_layer("Clip", LayerKind::Footage { item }, 320, 240);
            doc.comp_mut(comp_id).expect("comp").layers.push(clip_layer);
            scenes.push(("footage underneath", doc, comp_id, 0.0));
        }
        None => eprintln!("no ffmpeg CLI: the footage row is skipped"),
    }

    for (name, mut doc, comp_id, turn) in scenes {
        cover(&mut doc, comp_id, turn);
        let mut refused = doc.clone();
        refuse_cull(&mut refused, comp_id);
        let (culled, refused) = (Arc::new(doc), Arc::new(refused));

        let comp = culled.comp(comp_id).expect("comp");
        assert_eq!(
            lumit_core::occlusion::occluder_index(&culled, comp, 0.0),
            Some(0),
            "{name}: the cover must be recognised as the occluder"
        );
        let refused_comp = refused.comp(comp_id).expect("comp");
        assert_eq!(
            lumit_core::occlusion::occluder_index(&refused, refused_comp, 0.0),
            None,
            "{name}: a reference to the bottom layer must refuse the cull"
        );
        let draws = |doc: &Arc<Document>, comp: &Composition| {
            let pixels = HashMap::new();
            crate::build::build_comp_draws(doc, comp, 0.0, &pixels, &mut vec![comp.id]).len()
        };
        assert_eq!(draws(&culled, comp), 1, "{name}: only the cover is built");
        assert!(
            draws(&refused, refused_comp) >= 1,
            "{name}: the refused comp builds at all"
        );

        let (with_cull, w, h) = r
            .render_rgba(&culled, comp_id, 0, 1.0)
            .unwrap_or_else(|e| panic!("{name}: culled render failed: {e}"));
        let (without_cull, w2, h2) = r
            .render_rgba(&refused, comp_id, 0, 1.0)
            .unwrap_or_else(|e| panic!("{name}: unculled render failed: {e}"));
        assert_eq!((w, h), (w2, h2));
        assert_eq!(
            with_cull, without_cull,
            "{name}: the cull must not change a pixel"
        );
        let (preview, _, _) = r
            .render_preview(&culled, comp_id, 0, crate::plan::Quality::default(), 1.0)
            .expect("preview render");
        assert_eq!(preview, with_cull, "{name}: preview and export agree");
    }
}

#[test]
fn a_frame_the_card_had_no_room_for_is_not_kept() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let q = crate::plan::Quality::default();
    let done = AtomicBool::new(false);
    let card = lumit_gpu::GpuContext::sharing(&r.gpu);
    let from = r.gpu.starved();
    let let_go = std::thread::scope(|s| {
        s.spawn(|| {
            let card = card;
            while !done.load(Ordering::Relaxed) {
                card.starve();
                std::hint::spin_loop();
            }
        });
        while r.gpu.starved() == from {
            std::thread::yield_now();
        }
        let let_go = (0..500).find_map(|attempt| {
            let colour = LinearColour([attempt as f32 / 500.0, 0.5, 0.9, 1.0]);
            let (store, comp_id) = doc_with_solid(colour, 8, 8);
            let doc = store.snapshot();
            let kept = r.frame_texture_stats().2;
            let made = r.render_prepared(&doc, comp_id, 0, q, false, true);
            done.fetch_or(made.is_err(), Ordering::Relaxed);
            made.expect("the frame is still shown");
            (r.frame_texture_stats().2 == kept).then_some((doc, comp_id, kept))
        });
        done.store(true, Ordering::Relaxed);
        let_go
    });
    let (doc, comp_id, kept) = let_go.expect("a frame drawn on a full card is never kept");
    let hits = r.frame_texture_hits();
    r.render_prepared(&doc, comp_id, 0, q, false, true)
        .expect("render");
    assert_eq!(r.frame_texture_hits(), hits, "so it is drawn again");
    assert_eq!(r.frame_texture_stats().2, kept + 1, "and that one is kept");
}
