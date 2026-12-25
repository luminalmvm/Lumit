use crate::feed_f64;
use lumit_core::model::Layer;

pub(crate) fn feed_puppet(h: &mut blake3::Hasher, layer: &Layer, lt: f64) {
    if let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind {
        use lumit_core::sequence::{Shown, shown_at};
        let mut feed = |clip: &lumit_core::sequence::Clip| {
            if let Some(block) = &clip.puppet {
                h.update(b"clip-puppet");
                let start = clip.place_start.to_f64();
                feed_block(
                    h,
                    block,
                    lt - start,
                    clip.held_source_time(start + block.reference_time.to_f64()),
                );
            }
        };
        match shown_at(clips, lt) {
            Shown::One { clip, .. } => feed(clip),
            Shown::Two {
                outgoing, incoming, ..
            } => {
                feed(outgoing);
                feed(incoming);
            }
            Shown::Nothing => {}
        }
    }
    if let Some(puppet) = &layer.puppet {
        feed_block(
            h,
            puppet,
            lt,
            layer.source_time_at(puppet.reference_time.to_f64()),
        );
    }
}

fn feed_block(
    h: &mut blake3::Hasher,
    puppet: &lumit_core::puppet::PuppetBlock,
    lt: f64,
    source: f64,
) {
    let reference = puppet.reference_time.to_f64();
    h.update(b"puppet");
    for v in [puppet.density, puppet.expansion, reference, source] {
        feed_f64(h, v);
    }
    for pin in puppet.pins_at(lt) {
        h.update(pin.id.as_bytes());
        h.update(&[pin.kind as u8]);
        for v in [
            pin.rest[0],
            pin.rest[1],
            pin.now[0],
            pin.now[1],
            pin.rotation,
            pin.scale,
            pin.amount,
            pin.extent,
        ] {
            feed_f64(h, v);
        }
    }
}
