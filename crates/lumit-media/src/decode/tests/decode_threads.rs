use super::*;

#[test]
fn a_big_frame_asks_for_fewer_decode_threads() {
    assert_eq!(thread_cap(1920, 1080), 0, "1080p keeps a thread a core");
    assert_eq!(thread_cap(3840, 2160), 0, "4K keeps a thread a core");
    assert_eq!(thread_cap(7680, 4320), 5, "8K gets five");
    assert_eq!(thread_cap(15360, 8640), 1, "16K gets one");
    assert_eq!(thread_cap(0, 0), 0);
    assert_eq!(thread_cap(-1, -1), 0);
}
