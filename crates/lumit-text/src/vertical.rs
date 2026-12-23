use lumit_core::text::orientation::TextOrientation;
use lumit_core::text::ParagraphStyle;

#[must_use]
pub fn is_vertical(paragraph: &ParagraphStyle) -> bool {
    paragraph.orientation == TextOrientation::Vertical
}

#[must_use]
pub fn point(paragraph: &ParagraphStyle, baseline: f32, along: f32, up: f32) -> [f32; 2] {
    if is_vertical(paragraph) {
        [baseline + up, along]
    } else {
        [along, baseline - up]
    }
}
