use crate::font;

/// The measuring walk for a straight line: each glyph's pen position, and how
/// far the glyphs reach above and below the baseline. Both rasterisers and
/// [`line_layout`] read this one walk, so they can't disagree about where a
/// letter is.
pub(crate) struct Walk {
    pub(crate) glyphs: Vec<(char, f32, fontdue::Metrics)>,
    pub(crate) pen_x: f32,
    pub(crate) min_y: f32,
    pub(crate) max_y: f32,
}

/// `size` is already clamped by the caller. Metrics only, no bitmaps, so it's
/// cheap enough to ask on every keystroke.
pub(crate) fn walk(text: &str, size: f32) -> Walk {
    let font = font();
    let mut pen_x = 0.0f32;
    let mut glyphs = Vec::new();
    let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
    for ch in text.chars() {
        let metrics = font.metrics(ch, size);
        #[allow(clippy::cast_precision_loss)]
        let top = -(metrics.ymin as f32) - metrics.height as f32;
        min_y = min_y.min(top);
        #[allow(clippy::cast_precision_loss)]
        let bottom = top + metrics.height as f32;
        max_y = max_y.max(bottom);
        glyphs.push((ch, pen_x, metrics));
        pen_x += metrics.advance_width;
    }
    Walk {
        glyphs,
        pen_x,
        min_y,
        max_y,
    }
}
