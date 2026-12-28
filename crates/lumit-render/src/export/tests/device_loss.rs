use super::*;
use lumit_media::encode::{sequence_frame_path, ImageFormat};

#[test]
fn a_device_lost_while_a_frame_is_drawn_draws_it_again() {
    let (doc, comp_id) = solid_doc(64, 32);
    let mut sp = spec(ExportFormat::Images(ImageFormat::Png), 64, 32);
    sp.range = Some((0, 2));
    let open = || write::renderer(&doc, &sp);
    let Ok(mut renderer) = open() else {
        lumit_gpu::no_adapter();
        return;
    };
    renderer.simulate_device_loss();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let comp = doc.comp(comp_id).unwrap();
    let (tx, _rx) = channel();
    let subtitles = captions::Embedded::of(&doc, comp_id, &sp, &|| false);
    let sink = sink::open(
        &sp,
        comp,
        &path,
        30.0,
        false,
        &subtitles,
        None,
        &tx,
        &AtomicBool::new(false),
        0,
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        None,
    )
    .unwrap();
    let mut outs = [write::Out::new(
        sp.clone(),
        path.clone(),
        subtitles,
        sink,
        comp,
    )];
    write::frames(
        &mut renderer,
        &open,
        &doc,
        comp_id,
        &frame::Span::of(comp, &sp),
        &mut outs,
        None,
        &tx,
        &AtomicBool::new(false),
        false,
        #[cfg(not(target_arch = "wasm32"))]
        None,
    )
    .unwrap();
    assert!(!renderer.device_lost());
    assert!(sequence_frame_path(&path, 2).exists());
}
