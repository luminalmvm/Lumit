//! What two clips overlapping on a picture row add to a frame's name. A dissolve
//! drawn apart, each clip's stack on its own picture, adds a tag, and
//! a Transition effect adds itself and how far through it is. Either way the
//! clips' stacks come in with the layer's.

use lumit_core::model::{Document, Layer};
use lumit_core::sequence::transition::drawn_apart;
use lumit_core::sequence::Shown;

pub(super) fn feed_overlap(
    h: &mut blake3::Hasher,
    doc: &Document,
    layer: &Layer,
    shown: Shown<'_>,
    lt: f64,
) {
    let Shown::Two {
        outgoing,
        incoming,
        gain,
        opacity,
    } = shown
    else {
        return;
    };
    h.update(b"seq-dissolve/");
    super::feed_f64(h, gain);
    if opacity < 1.0 {
        super::feed_f64(h, opacity);
    }
    if let Some(effect) = incoming.drawn_transition() {
        h.update(b"seq-transition/3/");
        // Written straight into the hasher. Serialising plain data cannot fail.
        let rows = (&effect.effect.match_name, &effect.params);
        let _ = serde_json::to_writer(&mut *h, &rows);
        super::feed_f64(h, lt - incoming.place_start.to_f64());
    } else if drawn_apart(doc, layer, outgoing, incoming) {
        h.update(b"seq-apart/");
    }
}
