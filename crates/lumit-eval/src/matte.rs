use lumit_core::mask::colour::without_colours;
use lumit_core::model::{Composition, Document, Layer, MatteRef};

use super::{feed_f64, kept_text};

pub fn sources<'a>(
    comp: &'a Composition,
    layer: &Layer,
) -> impl Iterator<Item = (MatteRef, &'a Layer)> {
    let owner = layer.id;
    let mut next = layer.matte;
    let mut seen = Vec::new();
    std::iter::from_fn(move || {
        let link = next.take()?;
        if link.layer == owner || seen.contains(&link.layer) {
            return None;
        }
        let src = comp.layers.iter().find(|l| l.id == link.layer)?;
        next = src.matte;
        if next.is_some() {
            seen.push(src.id);
        }
        Some((link, src))
    })
}

pub(super) fn feed_masks(
    h: &mut blake3::Hasher,
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    lt: f64,
) {
    // Masks: static paths are plain data, so the serialised list names them.
    //
    // A *keyframed* path serialises identically at every frame, and this key
    // deliberately carries no time of its own (see the module header: no
    // timeline position), so the stored keys alone would give every frame of an
    // animated mask the same name — the mask would sit still through playback
    // while the cache handed back the first frame it drew. The evaluated shape
    // is therefore fed as well, at the layer's own local time. Only for masks
    // that are actually animated: an unanimated mask must keep the exact name it
    // already had, or every frame every existing project has banked is retired.
    if layer.masks.is_empty() {
        h.update(b"nomask");
    } else {
        h.update(b"masks");
        kept_text::feed(
            h,
            (doc, comp, layer),
            |l| l.masks.as_slice(),
            |out| serde_json::to_writer(out, &*without_colours(&layer.masks)),
        );
        for mask in layer.masks.iter().filter(|m| m.path_is_animated()) {
            h.update(b"maskpath");
            let path = mask.path_at(lt);
            for v in &path.vertices {
                for c in [
                    v.pos.0,
                    v.pos.1,
                    v.tan_in.0,
                    v.tan_in.1,
                    v.tan_out.0,
                    v.tan_out.1,
                ] {
                    feed_f64(h, c);
                }
            }
            h.update(&[u8::from(path.closed)]);
        }
        // The same argument, for the same reason, about the three numbers a
        // mask can now animate: a keyed opacity serialises identically
        // at every frame, so without its evaluated value here the mask would
        // hold one opacity for the whole of playback. Fed only when the
        // property actually holds keys, so a still mask keeps the exact name it
        // already had and nothing banked is retired.
        for mask in &layer.masks {
            for property in [&mask.opacity, &mask.feather, &mask.expansion] {
                if matches!(property.animation, lumit_core::anim::Animation::Static(_)) {
                    continue;
                }
                h.update(b"maskvalue");
                feed_f64(h, property.value_at(lt));
            }
        }
    }
}
