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
