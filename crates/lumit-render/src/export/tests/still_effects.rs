use super::*;

#[test]
fn an_export_keeps_an_effect_that_stays_the_same() {
    let (doc, comp_id) = gradient_doc(64, 32);
    let sp = spec(ExportFormat::Video(VideoCodec::H264), 64, 32);
    let Ok(mut renderer) = write::renderer(&doc, &sp) else {
        lumit_gpu::no_adapter();
        return;
    };
    let first = renderer.render_rgba(&doc, comp_id, 0, 1.0).unwrap();
    for frame in 1..4 {
        let next = renderer.render_rgba(&doc, comp_id, frame, 1.0).unwrap();
        assert!(first == next, "frame {frame} is the same picture");
    }
    let (_, (drawn, _)) = renderer.effect_cache_stats();
    assert!(drawn <= 2, "the effect was drawn {drawn} times in 4 frames");
}
