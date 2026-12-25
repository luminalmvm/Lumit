use super::*;

#[test]
fn video_conversion_matches_rgba() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let explicit = std::env::var_os("LUMIT_VIDEO_FIXTURE");
    let host =
        std::env::var_os("LUMIT_EXPECT_HOST_RGBA").as_deref() == Some(std::ffi::OsStr::new("1"));
    if host {
        assert!(
            explicit.is_some(),
            "supply the High 10 negative-control file"
        );
        assert!(
            std::env::var_os("LUMIT_REQUIRE_VIDEO").is_none(),
            "conflicting video controls"
        );
    }
    let clip = if let Some(path) = explicit {
        std::path::PathBuf::from(path)
    } else if let Some(path) = lumit_media::index::tests_support::fixture(dir.path()) {
        path
    } else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, clip.to_str().unwrap());
    let comp = push_comp(&mut doc, "Video", 320, 240);
    let mut layer = super::fixtures::matrix_layer("Video", LayerKind::Footage { item }, 320, 240);
    layer.transform.opacity = Property::fixed(0.73);
    layer.transform.rotation = Property::fixed(7.5);
    let pair = std::env::var_os("LUMIT_VIDEO_PAIR").is_some();
    let count = if pair { 2 } else { 1 };
    if pair {
        let mut fx = lumit_core::fx::builtins::instantiate("exposure").unwrap();
        let stops = fx.params.iter_mut().find(|p| p.id == "stops").unwrap();
        stops.value = lumit_core::model::EffectValue::Float(Property::fixed(1.5));
        layer.effects.push(fx);
    }
    doc.comp_mut(comp).unwrap().layers.push(layer);
    if pair {
        let other = push_footage_item(&mut doc, clip.to_str().unwrap());
        assert_ne!(item, other);
        let mut below =
            super::fixtures::matrix_layer("Below", LayerKind::Footage { item: other }, 320, 240);
        below.transform.rotation = Property::fixed(-12.0);
        doc.comp_mut(comp).unwrap().layers.push(below);
    }
    let doc = DocumentStore::new(doc).snapshot();
    let mut saw = [0usize; 2];
    for frame in [0, 5, 2] {
        r.clear_decoded();
        let before = r.pool.probe_video(false);
        let start = r.gpu.submits_so_far();
        let got = r
            .render_preview(&doc, comp, frame, Quality::default(), 1.0)
            .unwrap();
        let submits = r.gpu.submits_so_far() - start;
        let warm = r
            .render_preview(&doc, comp, frame, Quality::default(), 1.0)
            .unwrap();
        assert!(warm == got, "retained picture changed");
        let after = r.pool.probe_video(true);
        if host {
            assert_eq!(
                after,
                [0, 0],
                "frame {frame} unexpectedly used YUV conversion"
            );
        } else {
            assert_eq!(
                after.iter().sum::<usize>() - before.iter().sum::<usize>(),
                count,
                "frame {frame} did not use the card"
            );
        }
        r.clear_decoded();
        r.parts.as_ref().unwrap().fx_cache.borrow_mut().clear();
        let start = r.gpu.submits_so_far();
        let reference = r
            .render_preview(&doc, comp, frame, Quality::default(), 1.0)
            .unwrap();
        let baseline = r.gpu.submits_so_far() - start;
        assert!(
            submits <= baseline,
            "frame {frame}: {submits} submissions vs {baseline}"
        );
        assert!(
            got.0.chunks_exact(4).any(|p| p[..3] != got.0[..3]),
            "flat fixture"
        );
        assert_eq!(got.0.len(), reference.0.len());
        assert_eq!(
            got.0.iter().zip(&reference.0).position(|(a, b)| a != b),
            None,
            "frame {frame}: first changed byte"
        );
        #[cfg(all(windows, feature = "vulkan-video"))]
        if after[1] > before[1] {
            r.clear_decoded();
            r.pool.probe_video(false);
            r.parts.as_ref().unwrap().fx_cache.borrow_mut().clear();
            r.pool.refuse_copy_after(Some(count - 1));
            let start = r.gpu.submits_so_far();
            let retry = r
                .render_preview(&doc, comp, frame, Quality::default(), 1.0)
                .unwrap();
            assert!(
                r.pool.refuse_copy_after(None).is_none(),
                "copy refusal not exercised"
            );
            assert_eq!(r.pool.probe_video(false), [after[0], after[1] + count - 1]);
            assert!(retry == reference, "refused copy changed the frame");
            assert!(
                r.gpu.submits_so_far() - start <= baseline,
                "refused copy submitted an empty batch"
            );
        }
        for i in 0..2 {
            saw[i] += after[i] - before[i];
        }
    }
    eprintln!(
        "video conversions: {} host planes, {} Vulkan Video",
        saw[0], saw[1]
    );
    if std::env::var_os("LUMIT_REQUIRE_VIDEO").is_some() {
        assert_eq!(saw[1], 3 * count, "Vulkan Video required");
    }
}

type Change = fn(&mut Document, Uuid, [Uuid; 2]);

fn effect(name: &str) -> lumit_core::model::EffectInstance {
    lumit_core::fx::builtins::instantiate(name).unwrap()
}

fn layers(doc: &mut Document, comp: Uuid) -> &mut Vec<lumit_core::model::Layer> {
    &mut doc.comp_mut(comp).unwrap().layers
}

fn clip(item: Uuid) -> lumit_core::model::Layer {
    fixtures::matrix_layer("Clip", LayerKind::Footage { item }, 320, 240)
}

const BESIDE_OTHERS: [(&str, usize, Change); 15] = [
    ("a solid", 1, |_, _, _| {}),
    ("a blur over everything", 1, |doc, comp, _| {
        let mut over = fixtures::matrix_layer("Blur", LayerKind::Adjustment, 320, 240);
        over.effects.push(effect("blur"));
        layers(doc, comp).insert(0, over);
    }),
    ("a row of clips", 1, |doc, comp, [item, _]| {
        let at = |n: i64| Rational::new(n, 1).unwrap();
        let source = lumit_core::sequence::ClipSource::Footage(item);
        let mut cut = lumit_core::sequence::Clip::new(source, at(0), at(1), at(0), at(1));
        cut.effects.push(effect("invert"));
        layers(doc, comp)[1].kind = LayerKind::Sequence { clips: vec![cut] };
    }),
    ("another clip with a mask", 1, |doc, comp, [_, other]| {
        let mut under = clip(other);
        under
            .masks
            .push(lumit_core::mask::Mask::rectangle(20.0, 20.0, 90.0, 80.0));
        layers(doc, comp).push(under);
    }),
    ("the same clip with a mask", 0, |doc, comp, [item, _]| {
        let mut under = clip(item);
        under
            .masks
            .push(lumit_core::mask::Mask::rectangle(20.0, 20.0, 90.0, 80.0));
        layers(doc, comp).push(under);
    }),
    ("another clip in a precomp", 1, |doc, comp, [_, other]| {
        let inner = push_comp(doc, "Inner", 320, 240);
        layers(doc, inner).push(clip(other));
        let kind = LayerKind::Precomp { comp: inner };
        let mut under = fixtures::matrix_layer("Inner", kind, 320, 240);
        under.transform.rotation = Property::fixed(20.0);
        layers(doc, comp).push(under);
    }),
    ("its parent", 1, |doc, comp, _| {
        let layers = layers(doc, comp);
        layers[0].transform.rotation = Property::fixed(30.0);
        layers[1].parent = Some(layers[0].id);
    }),
    ("its matte", 1, |doc, comp, _| {
        let layers = layers(doc, comp);
        layers[1].matte = Some(lumit_core::model::MatteRef {
            layer: layers[0].id,
            channel: lumit_core::model::MatteChannel::Alpha,
            inverted: true,
            source: Default::default(),
        });
    }),
    ("a camera", 1, |doc, comp, _| {
        let layers = layers(doc, comp);
        for layer in layers.iter_mut() {
            layer.switches.three_d = true;
            layer.transform.rotation_y = Property::fixed(25.0);
        }
    }),
    ("a blur as it moves", 1, |doc, comp, _| {
        let comp = doc.comp_mut(comp).unwrap();
        comp.motion_blur.enabled = true;
        comp.layers[1].switches.motion_blur = true;
        comp.layers[1].transform.rotation = fixtures::ramp(0.0, 90.0, 1);
    }),
    ("a hold on itself", 0, |doc, comp, _| {
        layers(doc, comp)[1].effects.push(effect("posterize_time"));
    }),
    ("a solid it mattes", 0, |doc, comp, _| {
        let layers = layers(doc, comp);
        layers[0].matte = Some(lumit_core::model::MatteRef {
            layer: layers[1].id,
            channel: lumit_core::model::MatteChannel::Luma,
            inverted: false,
            source: Default::default(),
        });
    }),
    ("a blur that reads it", 0, |doc, comp, _| {
        let layers = layers(doc, comp);
        let mut blur = effect("blur");
        let matte = lumit_core::fx::schema::MATTE_PARAM;
        let row = blur.params.iter_mut().find(|p| p.id == matte).unwrap();
        row.value = lumit_core::model::EffectValue::Layer(Some(layers[1].id));
        layers[0].effects.push(blur);
    }),
    ("an echo over everything", 0, |doc, comp, _| {
        let mut over = fixtures::matrix_layer("Echo", LayerKind::Adjustment, 320, 240);
        over.effects.push(effect("echo"));
        layers(doc, comp).insert(0, over);
    }),
    ("a hold over everything", 0, |doc, comp, _| {
        let mut over = fixtures::matrix_layer("Hold", LayerKind::Adjustment, 320, 240);
        over.effects.push(effect("posterize_time"));
        layers(doc, comp).insert(0, over);
    }),
];

#[test]
fn video_beside_other_layers_matches_rgba() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((dir, file)) = fixtures::footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let second = dir.path().join("second.mp4");
    std::fs::copy(&file, &second).unwrap();
    for (name, count, change) in BESIDE_OTHERS {
        let mut doc = Document::new();
        let items = [&file, &second].map(|f| push_footage_item(&mut doc, f.to_str().unwrap()));
        let comp = push_comp(&mut doc, "Video", 320, 240);
        let mut below = clip(items[0]);
        below.transform.rotation = Property::fixed(7.5);
        layers(&mut doc, comp).push(below);
        let colour = LinearColour([0.8, 0.2, 0.1, 1.0]);
        let (_, top) = fixtures::matrix_top(&mut doc, comp, colour);
        assert_eq!(layers(&mut doc, comp)[0].id, top);
        change(&mut doc, comp, items);
        let doc = DocumentStore::new(doc).snapshot();
        for frame in [7, 3] {
            let draw = |r: &mut HeadlessRenderer| {
                r.render_preview(&doc, comp, frame, Quality::default(), 1.0)
                    .unwrap()
            };
            r.clear_decoded();
            let before = r.pool.probe_video(false);
            let got = draw(&mut r);
            let decodes = r.decoded_frames();
            assert!(draw(&mut r) == got, "{name}, frame {frame}: drawn again");
            assert_eq!(r.decoded_frames(), decodes, "{name}: decoded again");
            let after = r.pool.probe_video(true);
            let made = after.iter().sum::<usize>() - before.iter().sum::<usize>();
            r.clear_decoded();
            r.parts.as_ref().unwrap().fx_cache.borrow_mut().clear();
            let want = draw(&mut r);
            r.pool.probe_video(false);
            assert!(got == want, "{name}, frame {frame}: a different picture");
            assert_eq!(made, count, "{name}, frame {frame}: clips on the card");
        }
    }
}

fn under_every_effect(quality: Quality) {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_dir, file)) = fixtures::footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let (mut straight, mut wrong) = (0, Vec::new());
    for schema in lumit_core::fx::catalogue::BUILTINS.iter() {
        let name = schema.match_name;
        let Some(fx) = lumit_core::fx::builtins::instantiate(name) else {
            continue;
        };
        let mut doc = Document::new();
        let item = push_footage_item(&mut doc, file.to_str().unwrap());
        let comp = push_comp(&mut doc, "Video", 320, 240);
        let mut below = clip(item);
        below.effects.push(fx);
        below.transform.scale_x = Property::fixed(60.0);
        below.transform.scale_y = Property::fixed(60.0);
        layers(&mut doc, comp).push(below);
        fixtures::matrix_top(&mut doc, comp, LinearColour([0.8, 0.2, 0.1, 1.0]));
        let doc = DocumentStore::new(doc).snapshot();
        let (got, want, made) = both_ways(&mut r, &doc, comp, 5, quality);
        straight += made;
        if got.is_err() || got.ok() != want.ok() {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "drawn differently: {wrong:?}");
    assert!(straight > 60, "only {straight} effects took the card");
}

type Drawn = Result<(Vec<u8>, u32, u32), String>;

fn both_ways(
    r: &mut HeadlessRenderer,
    doc: &std::sync::Arc<Document>,
    comp: Uuid,
    frame: u64,
    quality: Quality,
) -> (Drawn, Drawn, usize) {
    r.clear_decoded();
    let before = r.pool.probe_video(false);
    let got = r.render_preview(doc, comp, frame, quality, 1.0);
    let after = r.pool.probe_video(true);
    r.clear_decoded();
    r.parts.as_ref().unwrap().fx_cache.borrow_mut().clear();
    let want = r.render_preview(doc, comp, frame, quality, 1.0);
    r.pool.probe_video(false);
    let made = after.iter().sum::<usize>() - before.iter().sum::<usize>();
    (got, want, made)
}

#[test]
fn video_under_every_effect_matches_rgba() {
    under_every_effect(Quality::default());
}

#[test]
fn smaller_video_under_every_effect_matches_rgba() {
    under_every_effect(Quality {
        divisor: 2,
        ..Quality::default()
    });
}

#[test]
fn video_decoded_smaller_matches_rgba() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let full = Quality::default();
    let shown = Quality {
        shown_size: true,
        ..full
    };
    let sizes = [
        full,
        Quality { divisor: 2, ..full },
        Quality { divisor: 3, ..full },
        shown,
        Quality {
            auto_res: true,
            display_scale: 0.43,
            ..shown
        },
    ];
    for format in [
        "yuv420p",
        "yuv422p",
        "yuv444p",
        "yuv420p10le",
        "yuv422p10le",
        "yuv444p10le",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = lumit_media::index::tests_support::fixture_as(dir.path(), format) else {
            eprintln!("skipping {format}: no ffmpeg CLI for it");
            continue;
        };
        for (i, quality) in sizes.into_iter().enumerate() {
            let mut doc = Document::new();
            let item = push_footage_item(&mut doc, file.to_str().unwrap());
            let comp = push_comp(&mut doc, "Video", 320, 240);
            let mut below = clip(item);
            below.transform.scale_x = Property::fixed(61.0);
            below.transform.scale_y = Property::fixed(61.0);
            below.transform.rotation = Property::fixed(7.5);
            layers(&mut doc, comp).push(below);
            let doc = DocumentStore::new(doc).snapshot();
            let (got, want, made) = both_ways(&mut r, &doc, comp, 4, quality);
            assert!(got.unwrap() == want.unwrap(), "{format}, size {i}");
            assert_eq!(made, 1, "{format}, size {i}: clips on the card");
        }
    }
}

#[test]
fn footage_shows_below_an_adjustment_that_draws_it_again_at_this_moment() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_fixture_dir, file)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let (w, h) = (320u32, 240u32);
    let (mut doc, comp_id, _) = matrix_base(w, h, LinearColour([1.0; 4]));
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let mut draw = |effect: Option<&str>| -> Vec<u8> {
        let mut doc = doc.clone();
        let mut above = matrix_layer("Above", LayerKind::Adjustment, w, h);
        let effect = effect.map(|name| lumit_core::fx::builtins::instantiate(name).unwrap());
        above.effects.extend(effect);
        let clip = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
        doc.comp_mut(comp_id).unwrap().layers = vec![above, clip];
        r.clear_decoded();
        r.render_rgba(&std::sync::Arc::new(doc), comp_id, 0, 1.0)
            .expect("render")
            .0
    };
    let plain = draw(None);
    for name in ["posterize_time", "time_loop", "timewarp"] {
        let got = draw(Some(name));
        let off = got
            .iter()
            .zip(&plain)
            .filter(|(a, b)| a.abs_diff(**b) > 4)
            .count();
        assert!(off < plain.len() / 100, "{name}: {off} bytes differ");
    }
}

#[test]
fn datamosh_keeps_to_the_mask_and_stays_put_after_a_blur() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_dir, file)) = fixtures::footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let comp = push_comp(&mut doc, "Video", 320, 240);
    let effect = |name| lumit_core::fx::builtins::instantiate(name).unwrap();
    let mut blur = effect("blur");
    for p in &mut blur.params {
        match p.id.as_str() {
            "radius" => p.value = lumit_core::model::EffectValue::Float(Property::fixed(12.0)),
            "repeat_edge_pixels" => p.value = lumit_core::model::EffectValue::Bool(false),
            _ => {}
        }
    }
    let mut masked = clip(item);
    masked.masks = vec![lumit_core::mask::Mask::rectangle(160.0, 40.0, 120.0, 160.0)];
    for effects in [vec![effect("datamosh")], vec![blur, effect("datamosh")]] {
        let blurred = effects.len() > 1;
        masked.effects = effects;
        layers(&mut doc, comp).clear();
        layers(&mut doc, comp).push(masked.clone());
        let doc = DocumentStore::new(doc.clone()).snapshot();
        let (rgba, ..) = r.render_rgba(&doc, comp, 5, 1.0).unwrap();
        let lit = |x: usize| {
            (60..180)
                .filter(|y| rgba[(y * 320 + x) * 4..][..3].iter().any(|v| *v > 40))
                .count()
        };
        assert!(lit(150) < 12, "blurred {blurred}: left of the mask");
        assert!(lit(290) < 12, "blurred {blurred}: right of the mask");
        assert!(lit(270) > 60, "blurred {blurred}: inside it");
    }
}

#[test]
fn slowed_video_matches_rgba() {
    use lumit_core::retime::{FlowParams, Interpolation, VectorDetail};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let full = Quality::default();
    let half = Quality { divisor: 2, ..full };
    let bare = FlowParams {
        hud_guard: false,
        detail: VectorDetail::Low,
        ..FlowParams::default()
    };
    let plain = FlowParams::default();
    let rows = [
        ("yuv420p", 10, full, &plain, 6),
        ("yuv420p", 10, half, &plain, 6),
        ("yuv420p", 7, full, &bare, 7),
        ("yuv420p", -10, full, &plain, 6),
        ("yuv420p10le", 10, full, &plain, 2),
    ];
    for (format, slower, quality, params, count) in rows {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = lumit_media::index::tests_support::fixture_as(dir.path(), format) else {
            eprintln!("skipping {format}: no ffmpeg CLI for it");
            continue;
        };
        let mut doc = Document::new();
        let item = push_footage_item(&mut doc, file.to_str().unwrap());
        let comp = push_comp(&mut doc, "Video", 320, 240);
        let mut below = clip(item);
        below.transform.rotation = Property::fixed(7.5);
        below.retime = Some(match slower {
            0.. => fixtures::ramp(0.0, 1.0, slower),
            _ => fixtures::ramp(1.0, 0.0, -slower),
        });
        below.interpolation = Interpolation::Flow(params.clone());
        layers(&mut doc, comp).push(below);
        let doc = DocumentStore::new(doc).snapshot();
        let mut run = |bypass: bool| {
            r.clear_decoded();
            r.parts.as_ref().unwrap().fx_cache.borrow_mut().clear();
            let before = r.pool.probe_video(bypass);
            let drawn: Vec<_> = (0..12)
                .chain([3])
                .map(|frame| r.render_preview(&doc, comp, frame, quality, 1.0).unwrap())
                .collect();
            let after = r.pool.probe_video(false);
            let made = after.iter().sum::<usize>() - before.iter().sum::<usize>();
            (drawn, made)
        };
        let (got, made) = run(false);
        let (want, none) = run(true);
        let name = format!(
            "{format}, {slower} times slower, half size {}",
            quality == half
        );
        assert_eq!(none, 0, "{name}: the old way used the card");
        for (i, (got, want)) in got.iter().zip(&want).enumerate() {
            let apart = got.0.iter().zip(&want.0).filter(|(a, b)| a != b).count();
            assert_eq!(apart, 0, "{name}, picture {i}: bytes apart");
        }
        assert!(want[1] != want[2], "{name}: nothing moves");
        assert_eq!(made, count, "{name}: frames converted on the card");
    }
}
