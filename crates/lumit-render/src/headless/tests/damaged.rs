use super::*;

#[test]
fn one_picture_that_wont_read_does_not_stop_the_composition() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some(bin) = lumit_media::index::tests_support::ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI to write the stills");
        return;
    };
    let dir = tempfile::tempdir().expect("a directory");
    let (mut doc, comp_id, _) = matrix_base(64, 64, LinearColour::BLACK);
    let half = still_item(&mut doc, dir.path(), bin, "half.png", "testsrc=s=64x32");
    let blue = still_item(&mut doc, dir.path(), bin, "blue.png", "color=blue:s=32x64");
    let gone = push_footage_item(&mut doc, "gone.png");
    let file = dir.path().join("half.png");
    let whole = std::fs::read(&file).expect("the picture");
    std::fs::write(&file, &whole[..whole.len() / 2]).expect("half of it");

    let quality = crate::plan::Quality::default();
    let draw = |r: &mut HeadlessRenderer, under: Uuid| {
        let layer = |name, item| matrix_layer(name, LayerKind::Footage { item }, 64, 64);
        let mut doc = doc.clone();
        doc.comp_mut(comp_id).expect("the comp").layers =
            vec![layer("Over", blue), layer("Under", under)];
        let doc = DocumentStore::new(doc).snapshot();
        let drawn = r.render_rgba(&doc, comp_id, 0, 1.0).map(|(px, ..)| px);
        (drawn, r.frame_key(&doc, comp_id, 0, quality))
    };

    let mut strict = HeadlessRenderer::new().expect("a second renderer");
    strict.refuse_substitution();
    assert!(
        draw(&mut strict, half).0.is_err(),
        "an export still says so"
    );

    let kept = r.flare_substitutions();
    let bars = draw(&mut r, half);
    assert_ne!(
        r.flare_substitutions(),
        kept,
        "not kept as the picture's own"
    );
    let lit = |px: &Result<Vec<u8>, String>, y: usize| {
        let px = px.as_ref().expect("a picture");
        let at = (y * 64 + 40) * 4;
        px[at..at + 3].iter().any(|&v| v > 30)
    };
    let missing = draw(&mut r, gone).0;
    assert!(lit(&bars.0, 8) && lit(&missing, 8), "bars in its place");
    assert!(!lit(&bars.0, 48) && lit(&missing, 48), "at its own size");
    let kept = r.flare_substitutions();
    assert_eq!(draw(&mut r, half), bars);
    assert_eq!(r.flare_substitutions(), kept, "it is only found out once");
    let noted = || {
        lumit_media::sequence::unreadable_frames()
            .iter()
            .any(|(source, _)| *source == file)
    };
    assert!(noted(), "the Project panel's badge");

    std::fs::write(&file, &whole).expect("the whole of it");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let mended = draw(&mut r, half);
    assert!(mended.0.is_ok() && mended.0 != bars.0, "saved over");
    assert_ne!(mended.1, bars.1);
    assert!(!noted());
}
