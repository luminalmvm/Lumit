use super::tests_support::fixture;
use super::*;

#[test]
fn a_variable_rate_is_conformed_by_time_and_not_by_count() {
    let entry = |pts: i64| IndexEntry {
        pts,
        keyframe: pts == 0 || pts == 1,
    };
    let read: Vec<IndexEntry> = [0, 1, 2, 6, 7].into_iter().map(entry).collect();
    let laid = |rate| {
        let index = FrameIndex::from_packets(
            read.clone(),
            (1, 30),
            rate,
            Fingerprint {
                size: 0,
                mtime_unix: 0,
                content_hash: String::new(),
            },
            Default::default(),
        );
        assert_eq!((index.vfr, index.median_delta), (true, 1));
        assert_eq!(index.seek_anchor(2), Some((1, 1)));
        index.entries.iter().map(|e| e.pts).collect::<Vec<i64>>()
    };
    assert_eq!(laid((30, 1)), [0, 1, 2, 2, 2, 2, 6, 7]);
    assert_eq!(laid((15, 1)), [0, 2, 2, 6]);
    assert!(evenly(&read, (1, 30), (0, 1)).0.is_none());
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(laid((0, 1)), laid((30, 1)), "rate measured from timestamps");
}

#[test]
fn probe_and_index_agree_with_the_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };

    let probe = crate::probe::probe(&file).unwrap();
    let video = probe.video.as_ref().unwrap();
    assert_eq!((video.width, video.height), (320, 240));
    assert!((video.fps() - 60.0).abs() < 0.01, "fps {}", video.fps());
    assert!((probe.duration_seconds - 2.0).abs() < 0.1);

    let index = build_frame_index(&file).unwrap();
    assert_eq!(index.frame_count(), 120);
    assert!(!index.vfr);
    assert!((index.fps_estimate() - 60.0).abs() < 0.01);
    for (n, expect) in [(0, 0), (29, 0), (30, 30), (75, 60), (119, 90)] {
        assert_eq!(index.nearest_keyframe_at_or_before(n), expect, "frame {n}");
    }
    assert!(index.entries.windows(2).all(|w| w[0].pts < w[1].pts));
}

#[test]
fn one_hole_in_a_recording_leaves_every_other_picture_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let Some(bin) = super::tests_support::ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let file = dir.path().join("hole.mp4");
    let made = std::process::Command::new(bin)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc=duration=20:size=64x64:rate=60")
        .args(["-vf", "select='not(between(t,8,10))'"])
        .args(["-fps_mode", "passthrough", "-c:v", "libx264"])
        .arg(&file)
        .status()
        .is_ok_and(|status| status.success());
    if !made {
        eprintln!("skipping: this ffmpeg cannot write the fixture");
        return;
    }
    let fps = crate::probe::probe(&file).unwrap().video.unwrap().fps();
    let index = build_frame_index(&file).unwrap();
    let tick = f64::from(index.timebase_num) / f64::from(index.timebase_den);
    for second in [2.0, 7.5, 12.0, 19.0] {
        let shown = index.pts_of_frame((second * fps) as usize).unwrap() as f64 * tick;
        assert!((shown - second).abs() < 0.04, "{second} s shows {shown}");
    }
}

#[test]
fn nearest_keyframe_on_empty_index_does_not_panic() {
    let index = FrameIndex {
        timebase_num: 1,
        timebase_den: 30,
        entries: std::sync::Arc::default(),
        vfr_keys: Default::default(),
        vfr: false,
        median_delta: 0,
        fingerprint: Fingerprint {
            size: 0,
            mtime_unix: 0,
            content_hash: String::new(),
        },
        interpret: Default::default(),
    };
    assert_eq!(index.frame_count(), 0);
    assert_eq!(index.nearest_keyframe_at_or_before(0), 0);
    assert_eq!(index.nearest_keyframe_at_or_before(50), 0);
    assert_eq!(index.pts_of_frame(0), None);
}

fn synthetic_index(src: &MediaSource, frames: usize) -> FrameIndex {
    let path = src.on_disk();
    FrameIndex {
        timebase_num: 1,
        timebase_den: 60,
        entries: (0..frames)
            .map(|n| IndexEntry {
                pts: n as i64,
                keyframe: n == 0,
            })
            .collect(),
        vfr_keys: Default::default(),
        vfr: false,
        median_delta: 1,
        fingerprint: Fingerprint::of(path).unwrap(),
        interpret: Default::default(),
    }
}

fn media_file(dir: &Path, bytes: u8, len: usize) -> PathBuf {
    let path = dir.join("clip.mp4");
    std::fs::write(&path, vec![bytes; len]).unwrap();
    path
}

#[test]
fn a_matching_sidecar_is_reused_and_nothing_is_scanned() {
    let dir = tempfile::tempdir().unwrap();
    let file = media_file(dir.path(), 7, 4096);
    let cache = dir.path().join("media-index");
    synthetic_index(&MediaSource::file(&file), 7)
        .save_to(&cache)
        .unwrap();

    let scans = std::cell::Cell::new(0);
    let index = load_or_build_with(&MediaSource::file(&file), Some(&cache), |p| {
        scans.set(scans.get() + 1);
        Ok(synthetic_index(p, 99))
    })
    .unwrap();

    assert_eq!(scans.get(), 0, "a valid sidecar must not be re-scanned");
    assert_eq!(index.frame_count(), 7, "the cached index is the one used");
}

#[test]
fn a_sidecar_for_different_content_is_rebuilt_and_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let file = media_file(dir.path(), 7, 4096);
    let cache = dir.path().join("media-index");
    synthetic_index(&MediaSource::file(&file), 7)
        .save_to(&cache)
        .unwrap();

    std::fs::write(&file, vec![9u8; 8192]).unwrap();

    let scans = std::cell::Cell::new(0);
    let index = load_or_build_with(&MediaSource::file(&file), Some(&cache), |p| {
        scans.set(scans.get() + 1);
        Ok(synthetic_index(p, 3))
    })
    .unwrap();

    assert_eq!(scans.get(), 1, "changed content must rebuild");
    assert_eq!(index.frame_count(), 3);

    let fp = Fingerprint::of(&file).unwrap();
    assert_eq!(
        FrameIndex::load_cached(&cache, &fp).expect("the rebuild was written back"),
        index,
        "the sidecar must hold exactly the index that was returned"
    );
}

#[test]
fn a_corrupt_sidecar_falls_back_to_a_build() {
    let dir = tempfile::tempdir().unwrap();
    let file = media_file(dir.path(), 7, 4096);
    let cache = dir.path().join("media-index");
    let fp = Fingerprint::of(&file).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(FrameIndex::cache_path(&cache, &fp), b"not an index").unwrap();

    let scans = std::cell::Cell::new(0);
    let index = load_or_build_with(&MediaSource::file(&file), Some(&cache), |p| {
        scans.set(scans.get() + 1);
        Ok(synthetic_index(p, 5))
    })
    .unwrap();

    assert_eq!(scans.get(), 1, "an unreadable sidecar must rebuild");
    assert_eq!(index.frame_count(), 5);
    assert_eq!(
        FrameIndex::load_cached(&cache, &fp).expect("the good index replaced the bad one"),
        index
    );
}

#[test]
fn build_frame_index_on_truncated_file_errors_not_panics() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };
    let truncated = tests_support::truncated_copy(&file, dir.path(), 200);
    assert!(build_frame_index(&truncated).is_err());
}
