use lumit_core::model::{Composition, Document, Layer, LayerKind};

#[must_use]
pub fn raster_size(doc: &Document, comp: &Composition, layer: &Layer) -> (u32, u32) {
    if let LayerKind::Footage { item } = &layer.kind {
        if let Some(size) = lumit_core::fx::drivers::measure::footage_frame(*item) {
            return size;
        }
    }
    let (w, h) = lumit_core::fx::builtins::picture_size(doc, comp, layer);
    (w.round().max(1.0) as u32, h.round().max(1.0) as u32)
}

#[must_use]
pub fn seed_size(doc: &Document, comp: &Composition, layer: &Layer) -> (u32, u32) {
    let LayerKind::Text { document } = &layer.kind else {
        return raster_size(doc, comp, layer);
    };
    let path = (document.path)
        .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, 0.0))
        .filter(|p| !p.is_empty());
    let (w, h) = match path {
        Some(path) => crate::path_box(&path, document.size as f32),
        None => {
            let laid = crate::layout(
                &crate::TextBlock::of(document, &document.text),
                !document.animators.is_empty(),
            );
            (laid.width, laid.height)
        }
    };
    (w.max(1), h.max(1))
}
