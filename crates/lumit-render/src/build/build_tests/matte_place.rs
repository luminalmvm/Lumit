use std::sync::Arc;

use lumit_core::anim::Property;
use lumit_core::model::EffectValue;
use lumit_core::text::TextAnimator;

use super::super::render_below_at_tests::text_layer;
use super::*;
use crate::draw::{CompLayerDraw, LayerInputDraw};

#[test]
fn a_matte_reads_moved_letters_where_they_are_drawn() {
    let pushed = |x: f64, by: f64| {
        let mut layer = text_layer(x);
        let LayerKind::Text { document } = &mut layer.kind else {
            panic!("a text layer");
        };
        let mut animator = TextAnimator::new("Push");
        animator.position_x = Property::fixed(by);
        document.animators = vec![animator];
        layer
    };
    let words = pushed(60.0, -400.0);
    let mut plate = pushed(100.0, -300.0);
    let mut invert = lumit_core::fx::builtins::instantiate("invert").unwrap();
    let matte = invert.params.iter_mut().find(|p| p.id == "matte").unwrap();
    matte.value = EffectValue::Layer(Some(words.id));
    plate.effects = vec![invert];
    plate.switches.effect_room = false;

    let mut doc = Document::new();
    let (id, ops) = lumit_core::edits::new_comp_ops(&doc, Default::default(), None);
    for op in &ops {
        lumit_core::ops::apply(&mut doc, op).unwrap();
    }
    let mut comp = doc.comp(id).unwrap().clone();
    let (on, from) = (plate.id, words.id);
    comp.layers = vec![plate, words];
    let doc = Arc::new(doc);
    let draws = build_comp_draws(&doc, &comp, 0.0, &HashMap::new(), &mut vec![id]);
    let [plate, words] = [on, from].map(|id| draws.iter().find(|d| d.layer == id).unwrap());
    let onto_comp = |d: &CompLayerDraw| {
        lumit_gpu::composite::place_matrix(d.position, d.anchor, d.scale, 0.0, 0.0, 0.0, 0.0)
    };
    let Some(LayerInputDraw::Layer(read)) = plate.mattes.first() else {
        panic!("a matte");
    };
    let placed = read.place.as_ref().and_then(|p| p.placed).unwrap();
    let read = lumit_gpu::composite::concat_place(onto_comp(plate), placed);
    let drawn = onto_comp(words);
    for axis in 0..2 {
        assert!((read[3][axis] - drawn[3][axis]).abs() < 0.01, "{read:?}");
    }
    assert!(
        draws.iter().all(|d| d.anchor.0 > 1.0),
        "both grew leftwards"
    );
}
