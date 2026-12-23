use crate::feed_f64;
use lumit_core::anim::Animation;
use lumit_core::paint::PaintStroke;

pub(crate) fn feed_painted(h: &mut blake3::Hasher, paint: &[PaintStroke], lt: f64) {
    if !paint.is_empty() {
        h.update(b"paint");
        feed(h, paint, lt);
    }
}

pub(crate) fn feed(h: &mut blake3::Hasher, paint: &[PaintStroke], lt: f64) {
    let _ = serde_json::to_writer(&mut *h, paint);
    for p in paint.iter().flat_map(|stroke| [&stroke.start, &stroke.end]) {
        if !matches!(p.animation, Animation::Static(_)) {
            feed_f64(h, p.value_at(lt));
        }
    }
}
