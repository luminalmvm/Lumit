use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::time::Rational;

fn under_a_moving_effect(w: u32, h: u32) -> (Arc<Document>, Uuid) {
    let (doc, comp_id) = gradient_doc(w, h);
    let mut doc = Document::clone(&doc);
    let key = |at: i64, value: f64| Keyframe {
        time: Rational::new(at, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    for item in &mut doc.items {
        if let ProjectItem::Composition(comp) = item {
            let comp = Arc::make_mut(comp);
            let mut moving = lumit_core::fx::builtins::instantiate("exposure").unwrap();
            for p in moving.params.iter_mut().filter(|p| p.id == "stops") {
                p.value = lumit_core::model::EffectValue::Float(Property {
                    animation: Animation::Keyframed(vec![key(0, 0.0), key(5, -5.0)]),
                    extra: serde_json::Map::new(),
                });
            }
            comp.layers[0].effects.push(moving);
        }
    }
    (Arc::new(doc), comp_id)
}

#[test]
fn an_export_keeps_an_effect_that_stays_the_same() {
    let (doc, comp_id) = under_a_moving_effect(64, 32);
    let sp = spec(ExportFormat::Video(VideoCodec::H264), 64, 32);
    let Ok(mut renderer) = write::renderer(&doc, &sp) else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut last = Vec::new();
    for frame in [0, 20, 40, 60] {
        let (next, ..) = renderer.render_rgba(&doc, comp_id, frame, 1.0).unwrap();
        assert!(last != next, "the exposure moved");
        last = next;
    }
    let (_, (drawn, _)) = renderer.effect_cache_stats();
    assert!(drawn <= 6, "{drawn} effects were drawn for 4 frames");
}
