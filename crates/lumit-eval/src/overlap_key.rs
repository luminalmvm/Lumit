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
    } else {
        if !drawn_apart(doc, layer, outgoing, incoming) {
            return;
        }
        h.update(b"seq-apart/2/");
    }
    for clip in [outgoing, incoming] {
        if !clip.paint.is_empty() {
            h.update(b"clip-paint");
            let _ = serde_json::to_writer(&mut *h, &clip.paint);
            super::feed_f64(h, lt - clip.place_start.to_f64());
        }
        let count = if clip.fx {
            lumit_core::grade::groups::active_count(doc, &clip.effects)
        } else {
            0
        };
        h.update(&(count as u64).to_le_bytes());
    }
}

pub(super) fn placement(h: &mut blake3::Hasher, clip: &lumit_core::sequence::Clip) {
    if clip.placement.is_none() && clip.masks.is_empty() && clip.effects.is_empty() {
        return;
    }
    h.update(b"picture-domain/");
    let (x, y) = clip.sizing_factors();
    super::feed_f64(h, x);
    super::feed_f64(h, y);
    h.update(&(clip.masks.len() as u64).to_le_bytes());
    h.update(&(clip.effects.len() as u64).to_le_bytes());
}
