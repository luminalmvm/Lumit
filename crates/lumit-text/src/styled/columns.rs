use lumit_core::text::ParagraphStyle;
use zeno::Transform;

use super::{Laid, Placed};
use crate::BlockLayout;

const UPRIGHT: &[(u32, u32)] = &[
    (0x1100, 0x11FF),
    (0x2460, 0x24FF),
    (0x25A0, 0x27BF),
    (0x2E80, 0xA4CF),
    (0xA960, 0xA97F),
    (0xAC00, 0xD7FF),
    (0xE000, 0xFAFF),
    (0xFE10, 0xFE1F),
    (0xFE30, 0xFE6F),
    (0xFF00, 0xFF60),
    (0xFFE0, 0xFFE7),
    (0x1F000, 0x1FAFF),
    (0x20000, 0x3FFFD),
];

pub(super) struct Turn {
    middle: f32,
}

pub(super) fn upright(ch: char) -> bool {
    let c = u32::from(ch);
    UPRIGHT.iter().any(|(from, to)| (*from..=*to).contains(&c))
}

pub(super) fn across(paragraph: &ParagraphStyle) -> Option<ParagraphStyle> {
    crate::vertical::is_vertical(paragraph).then(|| ParagraphStyle {
        box_width: f64::from(paragraph.box_height),
        box_height: paragraph.box_width as f32,
        ..paragraph.clone()
    })
}

pub(super) fn turned(mut laid: Laid) -> Laid {
    laid.turn = Some(Turn {
        middle: (laid.ascent - laid.descent) * 0.5,
    });
    laid
}

pub(super) fn features(
    base: &[harfrust::Feature],
    chars: &[char],
    on: bool,
) -> Vec<harfrust::Feature> {
    let mut out = base.to_vec();
    if !on {
        return out;
    }
    let mut from = None;
    for (k, ch) in chars.iter().chain([&' ']).enumerate() {
        match (upright(*ch), from) {
            (true, None) => from = Some(k),
            (false, Some(start)) => {
                out.push(harfrust::Feature {
                    tag: harfrust::Tag::new(b"vert"),
                    value: 1,
                    start: start as u32,
                    end: k as u32,
                });
                from = None;
            }
            _ => {}
        }
    }
    out
}

pub(super) fn stand(laid: &Laid, glyph: &Placed) -> Option<Transform> {
    let turn = laid.turn.as_ref()?;
    let [x, y] = glyph.upright?;
    Some(Transform::new(0.0, -1.0, 1.0, 0.0, y, x - turn.middle))
}

pub(super) fn after(a: &Transform, b: &Transform) -> Transform {
    Transform::new(
        b.xx * a.xx + b.yx * a.xy,
        b.xy * a.xx + b.yy * a.xy,
        b.xx * a.yx + b.yx * a.yy,
        b.xy * a.yx + b.yy * a.yy,
        b.xx * a.x + b.yx * a.y + b.x,
        b.xy * a.x + b.yy * a.y + b.y,
    )
}

pub(super) fn inverse(m: &Transform) -> Option<Transform> {
    let det = m.xx * m.yy - m.xy * m.yx;
    let s = det.recip();
    (det != 0.0 && s.is_finite()).then(|| {
        Transform::new(
            m.yy * s,
            -m.xy * s,
            -m.yx * s,
            m.xx * s,
            (m.yx * m.y - m.yy * m.x) * s,
            (m.xy * m.x - m.xx * m.y) * s,
        )
    })
}

pub(super) fn across_px(laid: &Laid, margin: f32) -> f32 {
    if laid.glyphs.is_empty() {
        return (laid.height.ceil() + laid.pad_top + laid.pad_bottom + 2.0 * margin).max(1.0);
    }
    laid.raster_size(margin).1 as f32
}

pub(super) fn turn_of(laid: &Laid, across: f32) -> Option<Transform> {
    laid.turn
        .as_ref()
        .map(|_| Transform::new(0.0, 1.0, -1.0, 0.0, across, 0.0))
}

pub(super) fn settle(laid: &Laid, margin: f32, mut out: BlockLayout) -> BlockLayout {
    if laid.turn.is_none() {
        return out;
    }
    let across = across_px(laid, margin);
    for line in &mut out.lines {
        line.baseline = across - line.baseline;
    }
    std::mem::swap(&mut out.width, &mut out.height);
    out
}

pub(super) fn turned_size(laid: &Laid, (w, h): (u32, u32)) -> (u32, u32) {
    if laid.turn.is_some() {
        (h, w)
    } else {
        (w, h)
    }
}

pub(super) fn flat(laid: &Laid, [left, top, right, bottom]: [u32; 4]) -> [u32; 4] {
    if laid.turn.is_some() {
        [top, right, bottom, left]
    } else {
        [left, top, right, bottom]
    }
}

pub(super) fn grown(laid: &Laid, [left, top, right, bottom]: [u32; 4]) -> [u32; 4] {
    if laid.turn.is_some() {
        [bottom, left, top, right]
    } else {
        [left, top, right, bottom]
    }
}

pub(super) fn box_of(turn: Option<&Transform>, zoom: f32, r: [f32; 4]) -> [f32; 4] {
    match turn {
        Some(turn) => {
            let across = turn.x * zoom;
            [across - r[3], r[0], across - r[1], r[2]]
        }
        None => r,
    }
}
