use super::*;

#[test]
fn a_decoder_closed_to_make_room_reopens_on_the_same_frame() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = lumit_media::index::tests_support::fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };
    let cache = dir.path().join("media-index");
    let want = |item: Uuid, frame: usize| crate::headless::PrefetchWant {
        item,
        source: lumit_media::sequence::MediaSource::file(file.clone()),
        frame,
        target_width: None,
        planes: None,
    };
    crate::media_index::with_cache_dir(&cache, || {
        let mut decoders = OpenDecoders::default();
        let first = Uuid::now_v7();
        let before = decoders.decode_want(&want(first, 7)).expect("frame 7");

        for _ in 0..MAX_OPEN_DECODERS + 3 {
            decoders.next_frame();
            decoders
                .decode_want(&want(Uuid::now_v7(), 3))
                .expect("frame 3");
        }
        assert_eq!(decoders.len(), MAX_OPEN_DECODERS, "the cap holds");
        assert!(!decoders.open.contains_key(&first), "the oldest closed");

        decoders.next_frame();
        let after = decoders
            .decode_want(&want(first, 7))
            .expect("frame 7 again");
        assert_eq!((after.width, after.height), (before.width, before.height));
        assert!(
            after.rgba == before.rgba,
            "a reopened decoder showed another frame"
        );
        decoders.make_room(3);
        assert_eq!(decoders.len(), MAX_OPEN_DECODERS - 3);
        assert!(decoders.open.contains_key(&first));

        let mut wide = OpenDecoders::default();
        wide.next_frame();
        for _ in 0..MAX_OPEN_DECODERS + 4 {
            wide.decode_want(&want(Uuid::now_v7(), 0)).expect("frame 0");
        }
        wide.next_frame();
        wide.make_room(3);
        assert_eq!(wide.len(), MAX_OPEN_DECODERS + 4);
    });
}
