use super::*;
use crate::decode::ahead_planes::Planes;
use lumit_media::decode::planes::YuvFrame;
use lumit_media::sequence::MediaSource;

fn raw(bytes: usize) -> Planes {
    Planes(YuvFrame {
        width: 4,
        height: 4,
        natural: (4, 4),
        across: 2,
        down: 2,
        wide: false,
        planes: [vec![1; bytes], Vec::new(), Vec::new()],
        #[cfg(all(windows, feature = "vulkan-video"))]
        video: None,
        matrix: [0; 7],
    })
}

fn picture(bytes: usize) -> lumit_media::decode::DecodedFrame {
    lumit_media::decode::DecodedFrame {
        width: 4,
        height: 4,
        rgba: vec![1; bytes],
        format: lumit_media::decode::PixelFormat::Srgb8,
    }
}

#[test]
fn planes_and_pictures_read_ahead_share_one_budget() {
    let mut pool = DecodePool::new();
    pool.budget = 10_000;
    let item = Uuid::now_v7();
    let source = MediaSource::file("clip.mp4");
    let used = |pool: &DecodePool| pool.frame_cache.used_bytes() + pool.planes.used_bytes();

    for frame in 0..12 {
        pool.preload(item, &source, frame, None, picture(1_000));
        assert!(used(&pool) <= 10_000, "{}", used(&pool));
    }
    for frame in 12..40 {
        let planes = crate::prefetch::Decoded::Planes(raw(1_000));
        pool.preload(item, &source, frame, None, planes);
        assert!(used(&pool) <= 10_000, "{}", used(&pool));
        assert!(
            pool.holds_planes(item, frame, None),
            "frame {frame} was not kept"
        );
    }
    for frame in 40..60 {
        pool.preload(item, &source, frame, None, picture(1_000));
        assert!(used(&pool) <= 10_000, "{}", used(&pool));
        assert!(pool.holds(item, frame, None), "frame {frame} was not kept");
    }
}

#[test]
fn frames_read_ahead_as_planes_are_the_frames_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = lumit_media::index::tests_support::fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };
    let want = |frame: usize| crate::headless::PrefetchWant {
        item: Uuid::nil(),
        source: MediaSource::file(file.clone()),
        frame,
        target_width: None,
        planes: None,
    };
    crate::media_index::with_cache_dir(&dir.path().join("media-index"), || {
        let mut ahead = OpenDecoders::default();
        let mut now = OpenDecoders::default();
        let whole = now.decode_want(&want(0)).expect("frame 0");
        let size = (whole.width, whole.height);
        for frame in [0, 1, 2, 9, 4] {
            let Ok(got) = ahead.planes_want(&want(frame), size) else {
                panic!("planes");
            };
            let dec = now.open(Uuid::nil(), &want(frame).source).ok().unwrap();
            let straight = dec.frame_yuv(frame, None).unwrap().unwrap();
            assert!(got.0.planes == straight.planes, "frame {frame} differs");
            assert_eq!(got.0.matrix, straight.matrix);
        }
        let missed = |want: crate::headless::PrefetchWant, size, ahead: &mut OpenDecoders| {
            ahead.planes_want(&want, size).err().map(|n| n.whole_file)
        };
        assert_eq!(
            missed(want(0), (size.0 + 2, size.1), &mut ahead),
            Some(true)
        );
        assert_eq!(missed(want(1_000_000), size, &mut ahead), Some(false));
    });
}
