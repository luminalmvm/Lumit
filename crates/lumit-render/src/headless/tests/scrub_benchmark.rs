use super::*;
use lumit_core::sequence::{Clip, ClipSource};
use std::time::Instant;

// Set LUMIT_VULKAN_TEST_MEDIA and LUMIT_VULKAN_TEST_INDEX. Samples are
// microseconds from requesting the frame until the viewer can sample it.
// The GPU wait is part of the measurement; window composition and vsync are outside it.
#[test]
#[ignore = "requires a long 60 fps VOD, Vulkan Video and LUMIT_VULKAN_TEST_MEDIA"]
fn benchmark_vod_scrubbing() {
    let path = std::env::var("LUMIT_VULKAN_TEST_MEDIA").unwrap();
    let cache = std::path::PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_INDEX").unwrap());
    let index =
        lumit_media::index::load_or_build_index(std::path::Path::new(&path), Some(&cache)).unwrap();
    let seconds = (index.frame_count() / 60) as i64;
    let video = lumit_media::probe::probe(std::path::Path::new(&path))
        .unwrap()
        .video
        .unwrap();
    assert!(seconds > 120 && (video.fps() - 60.0).abs() < 1.0);
    let span = Rational::new(seconds, 1).unwrap();
    let zero = Rational::new(0, 1).unwrap();
    let (mut doc, id, _) = matrix_base(1920, 1080, LinearColour::BLACK);
    let item = push_footage_item(&mut doc, &path);
    let ProjectItem::Composition(comp) = doc.item_mut(id).unwrap() else {
        unreachable!()
    };
    comp.duration = Duration(span);
    comp.frame_rate = FrameRate::new(60, 1).unwrap();
    let clip = Clip::new(ClipSource::Footage(item), zero, span, zero, span);
    let mut layer = matrix_layer("VOD", LayerKind::Sequence { clips: vec![clip] }, 1920, 1080);
    layer.out_point = CompTime(span);
    if std::env::var_os("LUMIT_SCRUB_ACROSS_TRACKS").is_some() {
        // The same VOD cut across eight rows. Each time range has exactly
        // one visible clip and maps to the same source frame as the single row.
        comp.layers = (0..8)
            .map(|i| {
                let mut row = layer.clone();
                row.id = Uuid::now_v7();
                if let LayerKind::Sequence { clips } = &mut row.kind {
                    clips[0].id = Uuid::now_v7();
                }
                row.in_point = CompTime(Rational::new(seconds * i / 8, 1).unwrap());
                row.out_point = CompTime(Rational::new(seconds * (i + 1) / 8, 1).unwrap());
                row
            })
            .collect();
    } else {
        comp.layers = vec![layer];
    }
    let doc = DocumentStore::new(doc).snapshot();
    let quality = crate::plan::Quality::default();
    crate::media_index::with_cache_dir(&cache, || {
        let mut renderer = HeadlessRenderer::new().unwrap();
        renderer.set_frame_texture_budget(192 * 1024 * 1024);
        let mut show = |frame, cached: bool| {
            let start = Instant::now();
            let hit_count = renderer.frame_texture_hits();
            let picture = renderer
                .render_prepared_named(
                    &doc,
                    id,
                    frame,
                    quality,
                    true,
                    cached.then_some(u128::from(frame)),
                )
                .unwrap();
            let hit = renderer.frame_texture_hits() > hit_count;
            assert!(renderer.retained.as_ref().unwrap().resident.is_some());
            let token = renderer.publish_vulkan(&picture, 1).unwrap();
            let lease = crate::vulkan_viewer::acquire(token).unwrap();
            renderer.gpu.device.poll(wgpu::Maintain::Wait);
            let us = start.elapsed().as_micros();
            assert_eq!((lease.info.width, lease.info.height), (1920, 1080));
            (us, hit, picture)
        };
        show(0, false);
        let mut references = Vec::new();
        // Alternate directions and vary the distance from the preceding keyframe.
        for i in 0..24 {
            let anchor = index.frame_count() * (1 + (i * 13) % 29) / 31;
            let frame =
                (index.nearest_keyframe_at_or_before(anchor) + [2, 31, 63, 109][i % 4]) as u64;
            let (time, hit, picture) = show(frame, false);
            assert!(!hit);
            println!("uncached {frame} {time}");
            if i < 4 {
                references.push((frame, picture));
            }
        }
        for frame in 200..208 {
            show(frame, true);
        }
        for i in 0..160 {
            let frame = 200 + (i * 5 % 8);
            let (time, hit, _) = show(frame, true);
            assert!(hit);
            println!("cached {frame} {time}");
        }
        for (frame, picture) in references {
            let (_, _, bytes) = renderer.read_back_prepared(&picture).unwrap();
            println!("pixels {frame} {}", blake3::hash(&bytes));
        }
        // A foreground request invalidates an idle render mid-seek. Time from
        // the actual cancellation signal until the worker is available again.
        for i in [3, 21, 7, 18, 5, 23] {
            let key = index.nearest_keyframe_at_or_before(index.frame_count() * i / 27);
            let epoch = lumit_eval::epoch::Epoch::new();
            let stop = crate::cancel::Scope::new(epoch.token());
            let invalidated = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(4));
                let at = Instant::now();
                epoch.bump();
                at
            });
            let stale =
                renderer.render_prepared_named(&doc, id, key as u64 + 108, quality, true, None);
            let ended = Instant::now();
            let signalled = invalidated.join().unwrap();
            drop(stop);
            match stale {
                Err(reason) => {
                    assert_eq!(reason, crate::cancel::CANCELLED);
                    println!(
                        "superseded {key} {}",
                        ended.saturating_duration_since(signalled).as_micros()
                    );
                }
                Ok(_) => println!("finished before cancellation check {key}"),
            }
            let exact = renderer
                .render_prepared_named(&doc, id, key as u64 + 7, quality, true, None)
                .unwrap();
            assert!(renderer.retained.as_ref().unwrap().resident.is_some());
            let (_, _, bytes) = renderer.read_back_prepared(&exact).unwrap();
            println!("resumed {key} {}", blake3::hash(&bytes));
        }
    });
}
