use crate::feed_f64;
use lumit_core::model::Layer;

pub(crate) fn feed_puppet(h: &mut blake3::Hasher, layer: &Layer, lt: f64) {
    let Some(puppet) = &layer.puppet else {
        return;
    };
    let reference = puppet.reference_time.to_f64();
    h.update(b"puppet");
    for v in [
        puppet.density,
        puppet.expansion,
        reference,
        layer.source_time_at(reference),
    ] {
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
