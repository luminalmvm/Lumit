use lumit_core::mask::MaskPolyline;
use lumit_core::text::GlyphXform;

use crate::{layout, styled, vertical, BlockLayout, TextBlock};

#[must_use]
pub fn room(block: &TextBlock<'_>) -> [f64; 2] {
    let at = |animated: bool| {
        let laid = layout(block, animated);
        let first = laid.lines.first()?;
        let left = first.carets.first().copied()?;
        Some(vertical::point(block.paragraph, first.baseline, left, 0.0))
    };
    match at(true).zip(at(false)) {
        Some(([x, y], [x0, y0])) => [x - x0, y - y0].map(f64::from),
        None => [0.0; 2],
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letter {
    pub pen: [f32; 2],
    pub along: [f32; 2],
    pub advance: f32,
    pub line: usize,
}

impl Letter {
    #[must_use]
    pub fn middle(&self) -> [f32; 2] {
        self.toward([self.advance * 0.5, 0.0], self.pen)
    }

    #[must_use]
    pub fn toward(&self, by: [f32; 2], from: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.along;
        [
            from[0] + by[0] * x - by[1] * y,
            from[1] + by[0] * y + by[1] * x,
        ]
    }
}

#[must_use]
pub fn letters(
    block: &TextBlock<'_>,
    path: Option<(&MaskPolyline, f32)>,
    xforms: &[GlyphXform],
    room: bool,
) -> Vec<Option<Letter>> {
    let animated = room && path.is_none() && !xforms.is_empty();
    let laid = if !block.plain() {
        let set = match path {
            None => xforms.to_vec(),
            Some(_) => on_axes(xforms),
        };
        styled::layout_set(block, animated, &set)
    } else {
        let laid = layout(block, animated);
        match path {
            None => tracked(&laid, block, xforms).unwrap_or(laid),
            Some(_) => laid,
        }
    };
    let em = block.size.clamp(1.0, styled::MAX_SIZE) / 1000.0;
    let mut out = vec![None; block.text.chars().count()];
    let mut start = path.map_or(0.0, |(_, offset)| offset);
    for (line, row) in laid.lines.iter().enumerate() {
        let first = row.carets.first().copied().unwrap_or(0.0);
        let furthest = row.carets.iter().copied().fold(f32::MIN, f32::max);
        let back = |pair: &[f32]| pair[1] < pair[0];
        let still = block.plain() && row.carets.windows(2).any(back);
        for (k, pair) in row.carets.windows(2).enumerate() {
            let ch = row.start + k;
            let tracking = xforms.get(ch).map_or(0.0, |x| x.tracking * em);
            let gain = if tracking.is_finite() { tracking } else { 0.0 };
            let ends = pair[0].max(pair[1]) >= furthest;
            let spaced = if path.is_some() || still || ends {
                0.0
            } else {
                gain
            };
            let pair = if back(pair) {
                [pair[0] - spaced, pair[1]]
            } else {
                [pair[0], pair[1] - spaced]
            };
            let place = match path {
                None => {
                    let to = |x: f32| vertical::point(block.paragraph, row.baseline, x, 0.0);
                    let along = if vertical::is_vertical(block.paragraph) {
                        [0.0, 1.0]
                    } else {
                        [1.0, 0.0]
                    };
                    Some((to(pair[0]), along))
                }
                Some((path, _)) => {
                    let total = path.length();
                    let s = start + pair[0] - first;
                    let s = if path.closed && total > 0.0 {
                        s.rem_euclid(total)
                    } else {
                        s
                    };
                    start += gain;
                    (0.0..=total)
                        .contains(&s)
                        .then(|| (path.point_at(s), path.tangent_at(s)))
                }
            };
            if let (Some(slot), Some((pen, along))) = (out.get_mut(ch), place) {
                *slot = Some(Letter {
                    pen,
                    along,
                    advance: pair[1] - pair[0],
                    line,
                });
            }
        }
        start += row.carets.last().copied().unwrap_or(first) - first;
    }
    out
}

#[must_use]
pub fn on_axes(xforms: &[GlyphXform]) -> Vec<GlyphXform> {
    let only = |x: &GlyphXform| GlyphXform {
        axes: x.axes,
        ..GlyphXform::default()
    };
    xforms.iter().map(only).collect()
}

fn tracked(
    laid: &BlockLayout,
    block: &TextBlock<'_>,
    xforms: &[GlyphXform],
) -> Option<BlockLayout> {
    use lumit_core::text::TextAlign;
    if xforms.iter().all(|x| x.tracking == 0.0) {
        return None;
    }
    let em = block.size.clamp(1.0, styled::MAX_SIZE) / 1000.0;
    let share = match block.paragraph.align {
        TextAlign::Left => 0.0,
        TextAlign::Centre => 0.5,
        TextAlign::Right => 1.0,
    };
    let mut out = laid.clone();
    for line in &mut out.lines {
        if line.carets.windows(2).any(|c| c[1] < c[0]) {
            continue;
        }
        let letters = line.carets.len().saturating_sub(1);
        let mut pushed = vec![0.0f32; letters + 1];
        let mut total = 0.0;
        for (k, pushed) in pushed.iter_mut().enumerate().take(letters).skip(1) {
            let gain = xforms.get(line.start + k - 1).map_or(0.0, |x| x.tracking);
            total += if gain.is_finite() { gain * em } else { 0.0 };
            *pushed = total;
        }
        pushed[letters] = total;
        for (caret, by) in line.carets.iter_mut().zip(pushed) {
            *caret += by - total * share;
        }
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use lumit_core::anim::Property;
    use lumit_core::model::{LinearColour, TextDocument};
    use lumit_core::text::{orientation::TextOrientation, TextAnimator};

    use super::*;

    #[test]
    fn animated_words_are_measured_and_outlined_where_they_are_drawn() {
        for orientation in [TextOrientation::default(), TextOrientation::Vertical] {
            let mut document = TextDocument {
                text: "HEH".into(),
                expression: None,
                keys: None,
                number: None,
                size: 40.0,
                fill: LinearColour([1.0; 4]),
                path: None,
                path_offset: Property::zero(),
                animators: vec![TextAnimator::new("A")],
                captions: None,
                style: Box::default(),
                paragraph: Default::default(),
                extra: Default::default(),
            };
            document.paragraph.orientation = orientation;
            let block = TextBlock::of(&document, "HEH");
            let xforms = vec![GlyphXform::default(); 3];
            let drawn = crate::rasterise(&block, &xforms);
            let w = drawn.width as usize;
            let ink: Vec<(usize, usize)> = (0..w * drawn.height as usize)
                .filter(|i| drawn.rgba[i * 4 + 3] > 127)
                .map(|i| (i % w, i / w))
                .collect();
            let least = |f: fn(&(usize, usize)) -> usize| ink.iter().map(f).min().unwrap() as f64;
            let most = |f: fn(&(usize, usize)) -> usize| ink.iter().map(f).max().unwrap() as f64;
            let seen = [least(|p| p.0), least(|p| p.1), most(|p| p.0), most(|p| p.1)];

            let [x0, y0, x1, y1] = crate::words_box(&document, "HEH").unwrap();
            assert!(
                x0 <= seen[0] + 1.0 && y0 <= seen[1] + 1.0 && x1 >= seen[2] && y1 >= seen[3],
                "{:?} round {seen:?}",
                [x0, y0, x1, y1]
            );
            assert!(
                seen[0] - x0 < 40.0 && seen[1] - y0 < 40.0,
                "{x0} {y0} {seen:?}"
            );

            let items = crate::shape_items(&block, None, 0.0);
            let (x0, y0, ..) = lumit_core::shape::contents_bounds(&items, 0.0).unwrap();
            let [dx, dy] = room(&block);
            assert!(
                (x0 + dx - seen[0]).abs() < 1.5,
                "{x0} and {dx} for {seen:?}"
            );
            assert!(
                (y0 + dy - seen[1]).abs() < 1.5,
                "{y0} and {dy} for {seen:?}"
            );
        }
    }
}
