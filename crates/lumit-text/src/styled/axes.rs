use lumit_core::text::{AxisSpacing, GlyphXform, TextAlign};

use super::Laid;
use crate::fonts::Face;
use crate::TextBlock;

pub(super) fn face_of(block: &TextBlock<'_>) -> std::sync::Arc<Face> {
    let face = crate::fonts::face(&block.style.family, &block.style.face);
    if block.style.axes.is_empty() {
        face
    } else {
        std::sync::Arc::new(face.with_axes(&block.style.axes))
    }
}

/// How close two places on an axis may be and still share one font: a
/// hundredth of a unit, far finer than an eye can tell apart.
fn place_key(moves: &[([u8; 4], f32)]) -> Vec<([u8; 4], i32)> {
    #[allow(clippy::cast_possible_truncation)] // a place on an axis, far inside i32
    moves
        .iter()
        .map(|(tag, v)| (*tag, (v * 100.0).round() as i32))
        .collect()
}

/// **Letters set at their own place on the font's axes.** Each letter an
/// animator moves on an axis is given that place, and the room it takes
/// changes with it: a bold letter is wider than a light one. How the line
/// makes that room is the layer's Variable font spacing.
///
/// The words are shaped at the layer's own place, so kerning and the breaks
/// of a wrapped paragraph are the layer's, and only the letters' own widths
/// change here.
pub(super) fn respace(laid: &mut Laid, face: &Face, xforms: &[GlyphXform], block: &TextBlock<'_>) {
    widen(laid, face, xforms, block);
    track(laid, xforms, block);
}

fn track(laid: &mut Laid, xforms: &[GlyphXform], block: &TextBlock<'_>) {
    let em = laid.size / 1000.0;
    let gain_of = |ch: usize| xforms.get(ch).map_or(0.0, |x| x.tracking * em);
    if xforms.iter().all(|x| x.tracking == 0.0) {
        return;
    }
    let mut middles: Vec<Vec<(f32, f32)>> = vec![Vec::new(); laid.lines.len()];
    let mut pushed = vec![0.0f32; laid.lines.len().max(1)];
    let mut before: Option<(usize, usize, f32)> = None;
    for glyph in &mut laid.glyphs {
        let Some(push) = pushed.get_mut(glyph.line) else {
            continue;
        };
        if let Some((_, _, own)) = before.filter(|b| (b.0, b.1) == (glyph.line, glyph.ch)) {
            glyph.x += own;
            continue;
        }
        before = Some((glyph.line, glyph.ch, *push));
        let gain = gain_of(glyph.ch);
        let gain = if gain.is_finite() { gain } else { 0.0 };
        if let Some(line) = middles.get_mut(glyph.line) {
            line.push((glyph.x + glyph.advance * 0.5, gain));
        }
        glyph.x += *push;
        *push += gain;
    }
    for (line, total) in middles.iter_mut().zip(&mut pushed) {
        if let Some(last) = line.last_mut() {
            *total -= last.1;
            last.1 = 0.0;
        }
    }
    let share = match block.paragraph.align {
        TextAlign::Left => 0.0,
        TextAlign::Centre => 0.5,
        TextAlign::Right => 1.0,
    };
    line_up(laid, middles, &pushed, share);
}

fn line_up(laid: &mut Laid, middles: Vec<Vec<(f32, f32)>>, gained: &[f32], share: f32) {
    for glyph in &mut laid.glyphs {
        if let Some(gain) = gained.get(glyph.line) {
            glyph.x -= gain * share;
        }
    }
    // A caret moves by what the letters left of it gained, so the
    // plates drawn from the carets fit the letters.
    for ((line, mut letters), total) in laid.lines.iter_mut().zip(middles).zip(gained) {
        letters.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut sum = 0.0;
        for letter in &mut letters {
            sum += letter.1;
            letter.1 = sum;
        }
        for caret in &mut line.carets {
            let n = letters.partition_point(|l| l.0 < *caret);
            let gained = n
                .checked_sub(1)
                .and_then(|i| letters.get(i))
                .map_or(0.0, |l| l.1);
            *caret += gained - total * share;
        }
    }
}

fn widen(laid: &mut Laid, face: &Face, xforms: &[GlyphXform], block: &TextBlock<'_>) {
    if xforms.iter().all(|x| x.axes.is_empty()) {
        return;
    }
    // The shaper's own advances, which a font without an advance table still
    // varies through its outlines' end points, the way it shaped the line.
    let base_shaper = harfrust::ShaperFont::new(&face.shaper);
    let mut keys: std::collections::HashMap<Vec<([u8; 4], i32)>, usize> =
        std::collections::HashMap::new();
    let mut gains = vec![0.0f32; laid.glyphs.len()];
    let base = |tag: [u8; 4]| face.place_on(tag).unwrap_or(f32::NAN);
    for (g, glyph) in laid.glyphs.iter_mut().enumerate() {
        if glyph.emoji.is_some() {
            continue;
        }
        let Some(x) = xforms.get(glyph.ch) else {
            continue;
        };
        let moves: Vec<([u8; 4], f32)> = x
            .axes
            .resolved(&base)
            .filter(|(_, v)| v.is_finite())
            .collect();
        if moves.is_empty() {
            continue;
        }
        let key = place_key(&moves);
        let place = *keys.entry(key).or_insert_with(|| {
            laid.places.push(face.varied(&moves));
            laid.places.len() - 1
        });
        glyph.place = Some(place);
        let Some(varied) = laid.places.get(place) else {
            continue;
        };
        let id = harfrust::GlyphId::new(glyph.glyph);
        let now = harfrust::ShaperFont::new(varied).glyph_h_advance(id);
        let was = base_shaper.glyph_h_advance(id);
        if let Some(gain) = gains.get_mut(g) {
            #[allow(clippy::cast_precision_loss)] // font units, far inside f32
            {
                *gain = (now - was) as f32 * glyph.scale * laid.scale_x;
            }
        }
    }
    match block.style.axis_spacing {
        AxisSpacing::PerCharacter => {
            for (glyph, gain) in laid.glyphs.iter_mut().zip(&gains) {
                glyph.nudge = -gain * 0.5;
            }
        }
        spacing @ (AxisSpacing::Adaptive | AxisSpacing::Default) => {
            let mut middles: Vec<Vec<(f32, f32)>> = vec![Vec::new(); laid.lines.len()];
            for (glyph, gain) in laid.glyphs.iter().zip(&gains) {
                if let Some(line) = middles.get_mut(glyph.line) {
                    line.push((glyph.x + glyph.advance * 0.5, *gain));
                }
            }
            // Line by line, every letter is pushed on by what the letters
            // before it on the line gained.
            let mut pushed = vec![0.0f32; laid.lines.len().max(1)];
            for (glyph, gain) in laid.glyphs.iter_mut().zip(&gains) {
                let Some(push) = pushed.get_mut(glyph.line) else {
                    continue;
                };
                glyph.x += *push;
                glyph.advance += gain;
                *push += gain;
            }
            // Adaptive lines each line up again by what it gained in all.
            let share = match (spacing, block.paragraph.align) {
                (AxisSpacing::Adaptive, TextAlign::Centre) => 0.5,
                (AxisSpacing::Adaptive, TextAlign::Right) => 1.0,
                _ => 0.0,
            };
            line_up(laid, middles, &pushed, share);
        }
    }
}
