use super::*;

/// **A fade and a dissolve reach the picture.** Two flat stills on one
/// Sequence layer over a black comp: the first comes up from nothing over
/// its own second, the two overlap for a second, and the second goes
/// down to nothing. The middle of the overlap is the even mix of the two
/// pictures' light and its first frame is the outgoing clip alone.
/// Skips (with a note) when no ffmpeg CLI is present to write the stills.
#[test]
fn a_sequence_layer_fades_at_a_lone_end_and_dissolves_across_an_overlap() {
    use lumit_core::sequence::{Clip, ClipSource, Fade, FadeShape};
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some(bin) = lumit_media::index::tests_support::ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI to write the stills");
        return;
    };
    let dir = tempfile::tempdir().expect("a directory");
    let (mut doc, comp_id, _) = matrix_base(64, 64, LinearColour::BLACK);
    let red = still_item(&mut doc, dir.path(), bin, "red.png", "color=c=red:s=64x64");
    let blue = still_item(
        &mut doc,
        dir.path(),
        bin,
        "blue.png",
        "color=c=blue:s=64x64,format=rgb48be",
    );

    let at = |n: i64| Rational::new(n, 1).unwrap();
    let linear = |seconds: i64| Fade {
        seconds: at(seconds),
        shape: FadeShape::Linear,
    };
    let mut first = Clip::new(ClipSource::Footage(red), at(0), at(3), at(0), at(3));
    let mut second = Clip::new(ClipSource::Footage(blue), at(0), at(3), at(2), at(3));
    (first.fade_in, second.fade_in, second.fade_out) = (linear(1), linear(1), linear(1));
    if let Some(c) = doc.comp_mut(comp_id) {
        c.layers = vec![matrix_layer(
            "Cut",
            LayerKind::Sequence {
                clips: vec![first, second].into(),
            },
            64,
            64,
        )];
    }
    let doc = DocumentStore::new(doc).snapshot();
    let mut centre = |frame: u64| -> [i32; 3] {
        let (px, w, h) = r
            .render_rgba(&doc, comp_id, frame, 1.0)
            .unwrap_or_else(|e| panic!("frame {frame}: {e}"));
        let i = ((h / 2 * w + w / 2) * 4) as usize;
        [px[i].into(), px[i + 1].into(), px[i + 2].into()]
    };
    let near = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 2);

    let (whole_red, whole_blue) = (centre(45), centre(105));
    assert!(whole_red[0] > 200 && whole_blue[2] > 200, "the stills draw");

    assert!(near(centre(0), [0, 0, 0]), "transparent at the start");
    let rising = centre(15)[0];
    assert!(rising > 20 && rising < whole_red[0] - 20, "red at {rising}");
    let falling = centre(135)[2];
    assert!(
        falling > 20 && falling < whole_blue[2] - 20,
        "blue at {falling}"
    );

    assert!(near(centre(60), whole_red), "the dissolve starts on red");
    let light = |v: i32| lumit_core::pixels::srgb_decode(v as u8);
    let even = [0, 1, 2].map(|c| {
        let half = (light(whole_red[c]) + light(whole_blue[c])) / 2.0;
        i32::from(lumit_core::pixels::srgb_encode(half))
    });
    let middle = centre(75);
    assert!(near(middle, even), "{middle:?} for {even:?}");

    let quality = crate::plan::Quality::default();
    let files = |wants: Vec<PrefetchWant>| wants.iter().map(|w| w.item).collect::<Vec<_>>();
    assert_eq!(
        files(r.prefetch_wants(&doc, comp_id, 75, quality)),
        [blue, red]
    );
    assert_eq!(files(r.cut_wants(&doc, comp_id, 30, 60, quality)), [blue]);
}

/// **A clip that plays a composition draws it.** A still on a Sequence
/// layer, and the same row with the clip pointed at a composition holding
/// that still as Open as composition makes one: the two rows draw the
/// same picture where the clip is whole, inside its fade, and in the
/// middle of a dissolve with a composition on one side of it or on both.
/// Skips (with a note) when no ffmpeg CLI is present to write the stills.
#[test]
fn a_composition_clip_draws_what_its_footage_drew_whole_fading_and_dissolving() {
    use lumit_core::sequence::{Clip, ClipSource, Fade, FadeShape};
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some(bin) = lumit_media::index::tests_support::ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI to write the stills");
        return;
    };
    let dir = tempfile::tempdir().expect("a directory");
    let (mut doc, base, _) = matrix_base(64, 64, LinearColour::BLACK);
    let chart = still_item(&mut doc, dir.path(), bin, "chart.png", "testsrc=s=64x64");
    let blue = still_item(
        &mut doc,
        dir.path(),
        bin,
        "blue.png",
        "color=c=blue:s=64x64",
    );
    let template = doc.comp(base).expect("the base comp").clone();
    let comp_of = |doc: &mut Document, layer: lumit_core::model::Layer| {
        let mut comp = template.clone();
        comp.id = Uuid::now_v7();
        comp.layers = vec![layer];
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        id
    };
    let held = |doc: &mut Document, item: Uuid| {
        comp_of(
            doc,
            matrix_layer("Held", LayerKind::Footage { item }, 64, 64),
        )
    };
    let (chart_comp, blue_comp) = (held(&mut doc, chart), held(&mut doc, blue));
    let at = |n: i64| Rational::new(n, 1).unwrap();
    let row = |doc: &mut Document, first: ClipSource, second: ClipSource| {
        let mut a = Clip::new(first, at(0), at(3), at(0), at(3));
        a.fade_in = Fade {
            seconds: at(1),
            shape: FadeShape::Linear,
        };
        let mut b = Clip::new(second, at(0), at(3), at(2), at(3));
        b.fade_in.shape = FadeShape::Linear;
        let clips = vec![a, b];
        comp_of(
            doc,
            matrix_layer(
                "Cut",
                LayerKind::Sequence {
                    clips: clips.into(),
                },
                64,
                64,
            ),
        )
    };
    let footage = ClipSource::Footage;
    let files = row(&mut doc, footage(chart), footage(blue));
    let opened = row(&mut doc, ClipSource::Comp(chart_comp), footage(blue));
    let both = row(
        &mut doc,
        ClipSource::Comp(chart_comp),
        ClipSource::Comp(blue_comp),
    );
    let doc = DocumentStore::new(doc).snapshot();
    let mut frame = |comp: Uuid, frame: u64| {
        r.render_rgba(&doc, comp, frame, 1.0)
            .unwrap_or_else(|e| panic!("frame {frame}: {e}"))
            .0
    };
    let apart = |a: &[u8], b: &[u8]| {
        let most = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
        most.unwrap_or(u8::MAX)
    };

    let still = frame(files, 45);
    assert!(
        still.chunks_exact(4).any(|px| px[..3] != still[..3]),
        "the chart draws, and is not one flat colour"
    );
    let whole = apart(&frame(opened, 45), &still);
    assert!(
        whole <= 1,
        "the composition's picture is {whole} off the still"
    );

    for (what, at_frame) in [("the fade", 15), ("the dissolve", 75)] {
        let was = frame(files, at_frame);
        for (which, comp) in [("one composition", opened), ("two", both)] {
            let off = apart(&frame(comp, at_frame), &was);
            assert!(off <= 2, "{what} with {which}: {off} off the footage");
        }
    }

    let quality = crate::plan::Quality::default();
    let wanted = |wants: Vec<PrefetchWant>| wants.iter().map(|w| w.item).collect::<Vec<_>>();
    assert_eq!(wanted(r.prefetch_wants(&doc, opened, 45, quality)), [chart]);
    assert_eq!(wanted(r.cut_wants(&doc, both, 30, 60, quality)), [blue]);
}

#[test]
fn a_still_saved_over_while_parked_draws_the_new_picture() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some(bin) = lumit_media::index::tests_support::ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI to write the stills");
        return;
    };
    let dir = tempfile::tempdir().expect("a directory");
    let (mut doc, comp_id, _) = matrix_base(64, 64, LinearColour::BLACK);
    let item = still_item(
        &mut doc,
        dir.path(),
        bin,
        "still.png",
        "color=c=red:s=64x64",
    );
    if let Some(c) = doc.comp_mut(comp_id) {
        c.layers = vec![matrix_layer("Still", LayerKind::Footage { item }, 64, 64)];
    }
    let doc = DocumentStore::new(doc).snapshot();
    let centre = |r: &mut HeadlessRenderer| -> [u8; 3] {
        let (px, w, h) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("frame 0");
        let i = ((h / 2 * w + w / 2) * 4) as usize;
        [px[i], px[i + 1], px[i + 2]]
    };
    assert!(centre(&mut r)[0] > 200, "the still draws red");
    std::thread::sleep(std::time::Duration::from_millis(600));
    still_item(
        &mut Document::default(),
        dir.path(),
        bin,
        "still.png",
        "color=c=blue:s=64x64",
    );
    let after = centre(&mut r);
    assert!(
        after[2] > 200 && after[0] < 50,
        "the file saved over must draw, got {after:?}"
    );
}
