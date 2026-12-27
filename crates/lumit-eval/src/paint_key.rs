use crate::{feed_f64, kept_text};
use lumit_core::anim::Animation;
use lumit_core::model::{Composition, Document, Layer};

pub(crate) fn feed_painted(
    h: &mut blake3::Hasher,
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    lt: f64,
) {
    if !layer.paint.is_empty() {
        h.update(b"paint");
        feed(h, doc, comp, layer, lt);
    }
}

pub(crate) fn feed(
    h: &mut blake3::Hasher,
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    lt: f64,
) {
    kept_text::feed(
        h,
        (doc, comp, layer),
        |l| l.paint.as_slice(),
        |out| serde_json::to_writer(out, &layer.paint),
    );
    let ends = layer
        .paint
        .iter()
        .flat_map(|stroke| [&stroke.start, &stroke.end]);
    for p in ends {
        if !matches!(p.animation, Animation::Static(_)) {
            feed_f64(h, p.value_at(lt));
        }
    }
}
