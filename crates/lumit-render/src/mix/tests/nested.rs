use super::*;
use crate::mix::{graph, live, render};

#[test]
fn a_loud_nested_comp_turned_down_outside_is_not_limited_inside() {
    let rate = 48_000;
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, "loud.wav");
    seed_has_audio(&doc, item);
    let inner = push_comp(&mut doc, "inner", 32, 32);
    push_layer(&mut doc, inner, LayerKind::Footage { item });
    doc.comp_mut(inner).unwrap().layers[0].audio_gain_db = 12.0;
    let outer = push_comp(&mut doc, "outer", 32, 32);
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: inner });
    doc.comp_mut(outer).unwrap().layers[0].volume_db = lumit_core::anim::Property::fixed(-24.0);
    let doc = Arc::new(doc);
    let comp = doc.comp(outer).unwrap();
    let jobs = AudioJobsBuilder::new().audio_jobs(&doc, comp);
    assert!(
        jobs[0].child.is_some(),
        "the inner comp has a desk of its own"
    );
    let source = Source::whole(tone(rate, rate as usize, 0.5));
    for offline in [true, false] {
        let (plan, _) = graph::build_graph(
            &doc,
            comp,
            jobs.clone(),
            &|_| Some(Arc::clone(&source)),
            rate,
            1.0,
            &mut live::RackBakes::default(),
            None,
            offline,
            &std::sync::atomic::AtomicBool::new(false),
            None,
        )
        .unwrap();
        let out = render::render(Arc::new(plan), rate, true, &mut |_| {});
        let want = 0.5 * 10f32.powf(-12.0 / 20.0);
        assert!((loudest(&out) - want).abs() < 1e-3, "{}", loudest(&out));
    }
}
