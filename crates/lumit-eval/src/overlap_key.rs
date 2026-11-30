//! What two clips overlapping on a picture row add to a frame's name. A dissolve
//! drawn apart, each clip's stack on its own picture, adds a tag, its stacks
//! coming in with the layer's, and a Transition effect adds itself, how far
//! through it is, and each clip's own stack, which it draws on that clip alone.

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
        h.update(b"seq-transition/2/");
        // Written straight into the hasher. Serialising plain data cannot fail.
        let rows = (&effect.effect.match_name, &effect.params);
        let _ = serde_json::to_writer(&mut *h, &rows);
        for clip in [outgoing, incoming] {
            let stack = clip.fx.then_some(&clip.effects);
            let _ = serde_json::to_writer(&mut *h, &stack);
        }
        super::feed_f64(h, lt - incoming.place_start.to_f64());
    } else if drawn_apart(doc, layer, outgoing, incoming) {
        h.update(b"seq-apart/");
    }
}
