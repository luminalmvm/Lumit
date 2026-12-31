use super::*;

#[test]
fn a_big_frame_asks_for_fewer_decode_threads() {
    for (width, height, software, nvdec) in [
        (1920, 1080, 0, 3),
        (3840, 2160, 0, 3),
        (7680, 4320, 5, 3),
        (15360, 8640, 1, 1),
    ] {
        assert_eq!(thread_cap(Decoder::Software, width, height), software);
        assert_eq!(thread_cap(Decoder::Nvdec, width, height), nvdec);
    }
    assert_eq!(thread_cap(Decoder::Software, 0, 0), 0);
    assert_eq!(thread_cap(Decoder::Software, -1, -1), 0);
}
