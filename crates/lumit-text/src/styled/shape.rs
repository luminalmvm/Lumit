use lumit_core::text::Caps;

use super::{Placed, SMALL_CAPS_SCALE};

pub(super) struct Setting<'a, 'f> {
    pub(super) shaper: harfrust::ShaperFont<'a, 'f>,
    pub(super) features: Vec<harfrust::Feature>,
    pub(super) caps: Caps,
    pub(super) unit: f32,
    pub(super) size: f32,
    pub(super) emoji_family: &'a str,
    pub(super) own_emoji: Option<&'a super::Face>,
    pub(super) script_scale: f32,
    pub(super) scale: (f32, f32),
    pub(super) tracking: f32,
    pub(super) lift: f32,
    pub(super) upright: bool,
}

pub(super) struct Shaped {
    pub(super) glyphs: Vec<Placed>,
    pub(super) pen: f32,
    pub(super) spans: Vec<(usize, f32, f32)>,
    pub(super) backwards: bool,
}

pub(super) struct Row {
    /// The index of the line's first character in the whole text.
    pub(super) start: usize,
    pub(super) width: f32,
    pub(super) carets: Vec<f32>,
    /// How many spaces come before each caret, which is how far along a
    /// stretched line each letter has moved.
    pub(super) spaces: Vec<f32>,
    pub(super) letters: Vec<f32>,
    /// The first and last line of a paragraph. A line nobody wrapped is both.
    pub(super) first: bool,
    pub(super) last: bool,
}

impl Setting<'_, '_> {
    pub(super) fn shape(&self, chars: &[char], backwards: Option<bool>) -> Shaped {
        if chars
            .iter()
            .copied()
            .any(lumit_core::text::emoji::candidate)
        {
            if let Some(run) = super::emoji::mixed(self, chars, backwards) {
                return run;
            }
        }
        self.run(chars, backwards)
    }

    pub(super) fn run(&self, chars: &[char], backwards: Option<bool>) -> Shaped {
        let (scale_x, scale_y) = self.scale;
        let mut buffer = harfrust::Buffer::new();
        let mut small = vec![false; chars.len()];
        for (k, ch) in chars.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)] // a line is far shorter than 4 billion
            let cluster = k as u32;
            match self.caps {
                Caps::Normal => buffer.push(u32::from(*ch), cluster),
                Caps::All => {
                    for up in ch.to_uppercase() {
                        buffer.push(u32::from(up), cluster);
                    }
                }
                Caps::Small => {
                    small[k] = ch.is_lowercase();
                    for up in ch.to_uppercase() {
                        buffer.push(u32::from(up), cluster);
                    }
                }
            }
        }
        if let Some(backwards) = backwards {
            buffer.set_direction(if backwards {
                harfrust::Direction::RightToLeft
            } else {
                harfrust::Direction::LeftToRight
            });
        }
        buffer.guess_segment_properties();
        let backwards = buffer.direction() == harfrust::Direction::RightToLeft;
        let mut glyphs = Vec::new();
        let mut pen = 0.0f32;
        let mut spans: Vec<(usize, f32, f32)> = Vec::new();
        let features = super::columns::features(&self.features, chars, self.upright);
        if !chars.is_empty()
            && harfrust::shape(
                &self.shaper,
                &mut buffer,
                harfrust::ShapeOptions::new().features(&features),
            )
            .is_ok()
        {
            for (info, at) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
                let k = info.cluster as usize;
                let scale = self.unit
                    * self.script_scale
                    * if small.get(k).copied().unwrap_or(false) {
                        SMALL_CAPS_SCALE
                    } else {
                        1.0
                    };
                let id = harfrust::GlyphId::new(info.glyph_id);
                let stand =
                    self.upright && chars.get(k).is_some_and(|c| super::columns::upright(*c));
                let (along, upright) = if stand {
                    let (vx, vy) = self.shaper.glyph_v_origin(id);
                    let origin = [vx as f32 * scale * scale_x, vy as f32 * scale * scale_y];
                    let v = -self.shaper.glyph_v_advance(id) as f32 * scale * scale_y;
                    (v, Some(origin))
                } else {
                    (at.x_advance as f32 * scale * scale_x, None)
                };
                #[allow(clippy::cast_precision_loss)] // font units, far inside f32
                let (advance, dx, dy) = (
                    along,
                    at.x_offset as f32 * scale * scale_x,
                    at.y_offset as f32 * scale * scale_y,
                );
                // A mark sits on the letter before it and takes no room, so it
                // takes no tracking either.
                let advance = if advance > 0.0 {
                    advance + self.tracking
                } else {
                    advance
                };
                glyphs.push(Placed {
                    glyph: info.glyph_id,
                    emoji: None,
                    ch: k,
                    line: 0,
                    x: pen + dx,
                    dx,
                    dy: -self.lift - dy,
                    advance,
                    scale,
                    place: None,
                    nudge: 0.0,
                    upright,
                });
                match spans.last_mut() {
                    Some(span) if span.0 == k => span.2 = pen + advance,
                    _ => spans.push((k, pen, pen + advance)),
                }
                pen += advance;
            }
        }
        spans.sort_by_key(|s| s.0);
        Shaped {
            glyphs,
            pen,
            spans,
            backwards,
        }
    }
}

/// A cluster's characters share its width evenly, which is where a caret
/// stands inside a ligature.
pub(super) fn carets(spans: &[(usize, f32, f32)], n: usize, end: f32, backwards: bool) -> Vec<f32> {
    let mut carets = vec![end; n + 1];
    for (i, &(k, x0, x1)) in spans.iter().enumerate() {
        let next = spans.get(i + 1).map_or(n, |s| s.0);
        let count = next.saturating_sub(k).max(1);
        for j in 0..count {
            #[allow(clippy::cast_precision_loss)]
            let t = j as f32 / count as f32;
            if let Some(caret) = carets.get_mut(k + j) {
                *caret = if backwards {
                    x1 - (x1 - x0) * t
                } else {
                    x0 + (x1 - x0) * t
                };
            }
        }
    }
    carets
}
