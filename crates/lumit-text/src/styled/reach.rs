//! How far past their room a styled block's animated letters reach.

use lumit_core::mask::MaskPolyline;
use lumit_core::text::GlyphXform;
use zeno::{Command, Point, Transform};

use skrifa::instance::LocationRef;
use skrifa::MetadataProvider;

use super::{
    animated, columns, face_of, finite, glyph_path, lay, lay_at, placements, respace, Laid, Run,
};
use crate::animated::{animator_margin, beyond, joined, spread};
use crate::fonts::Face;
use crate::TextBlock;

/// [`crate::animated::overhang`] for a styled block. Each letter is taken as
/// its advance from the ascent to the descent, with the room an outline or a
/// slant is given round it, which is close enough to grow a raster by.
pub(crate) fn overhang(block: &TextBlock<'_>, xforms: &[GlyphXform]) -> [u32; 4] {
    let face = face_of(block);
    let mut laid = lay(block, &face);
    respace(&mut laid, &face, xforms, block);
    if laid.glyphs.is_empty() {
        return [0; 4];
    }
    let margin = animator_margin(laid.full);
    let run = Run::Straight {
        origin: laid.origin(margin),
        turn: None,
    };
    let (w, h) = laid.raster_size(margin);
    let chars: Vec<char> = block.text.chars().collect();
    let pad = laid.pad.max(laid.pad_top).max(laid.pad_bottom);
    let (top, bottom) = (-laid.ascent - pad, laid.descent + pad);
    #[allow(clippy::cast_precision_loss)] // px
    let size = (w as f32, h as f32);
    let mut ink = [0.0, 0.0, size.0, size.1];
    for glyph in &laid.glyphs {
        let x = xforms.get(glyph.ch).copied().unwrap_or_default();
        let blank = !chars.get(glyph.ch).is_some_and(|c| !c.is_whitespace());
        let gone = !(x.opacity > 0.0 && x.scale[0].abs() >= 1e-4 && x.scale[1].abs() >= 1e-4);
        let Some(place) = run.place(&laid, glyph, 0.0).filter(|_| !(blank || gone)) else {
            continue;
        };
        let matrix = animated(Transform::translation(glyph.nudge, 0.0), glyph.advance, &x);
        let matrix = columns::after(&matrix, &place);
        let (x0, x1) = (-pad, glyph.advance + pad);
        for (cx, cy) in [(x0, top), (x1, top), (x0, bottom), (x1, bottom)] {
            let p = matrix.transform_point(Point::new(cx, cy));
            ink = joined(ink, spread([p.x, p.y, p.x, p.y], x.blur));
        }
    }
    columns::grown(&laid, beyond(ink, size))
}

pub(crate) fn swashes(block: &TextBlock<'_>) -> [u32; 4] {
    let face = face_of(block);
    let mut laid = lay(block, &face);
    respace(&mut laid, &face, &[], block);
    let run = Run::Straight {
        origin: laid.origin(0.0),
        turn: None,
    };
    let (w, h) = laid.raster_size(0.0);
    #[allow(clippy::cast_precision_loss)]
    let size = (w as f32, h as f32);
    let mut ink = inked(block, &face, &laid, &run, &[], size);
    let fixed =
        columns::across(block.paragraph).map_or(block.paragraph.box_height, |p| p.box_height) > 0.0;
    if fixed {
        (ink[1], ink[3]) = (0.0, size.1);
    }
    columns::grown(&laid, beyond(ink, size))
}

pub(crate) fn along(
    block: &TextBlock<'_>,
    xforms: &[GlyphXform],
    path: &MaskPolyline,
    offset: f32,
) -> [u32; 4] {
    let face = face_of(block);
    let mut laid = lay_at(block, &face, None, false);
    respace(&mut laid, &face, xforms, block);
    let (w, h) = crate::path_box(path, block.size);
    #[allow(clippy::cast_precision_loss)]
    let size = (w as f32, h as f32);
    let run = Run::Along { path, offset };
    beyond(inked(block, &face, &laid, &run, xforms, size), size)
}

fn inked(
    block: &TextBlock<'_>,
    face: &Face,
    laid: &Laid,
    run: &Run<'_>,
    xforms: &[GlyphXform],
    size: (f32, f32),
) -> [f32; 4] {
    let mut ink = [0.0, 0.0, size.0, size.1];
    let Some(font) = face.font() else {
        return ink;
    };
    let style = block.style;
    let (outlines, at) = (font.outline_glyphs(), face.shaper.normalized_coords());
    let stroke = if style.stroke_on {
        finite(style.stroke_width).max(0.0) * laid.shrink * 2.0
    } else {
        0.0
    };
    let bold = if style.faux_bold {
        laid.size * super::FAUX_BOLD * 0.5
    } else {
        0.0
    };
    let edge = stroke.max(bold);
    let straight = matches!(run, Run::Straight { .. });
    for (i, matrix, x) in placements(laid, run, xforms, style.faux_italic) {
        let Some(glyph) = laid.glyphs.get(i) else {
            continue;
        };
        let picture = match &glyph.emoji {
            Some(_) if straight => continue,
            Some(face) => super::emoji::art(face, glyph.glyph),
            None => None,
        };
        if let Some(bounds) = picture.as_ref().and_then(|p| p.bounds(matrix)) {
            ink = joined(ink, spread(bounds, x.blur));
            continue;
        }
        let path = match (picture.as_deref(), &glyph.emoji) {
            (Some(super::emoji::Art::Mono(path)), _) => path.clone(),
            (_, Some(_)) => continue,
            _ => glyph_path(&outlines, laid, glyph, LocationRef::new(at)),
        };
        for command in path {
            let ends: &[Point] = match &command {
                Command::MoveTo(a) | Command::LineTo(a) => &[*a],
                Command::QuadTo(a, b) => &[*a, *b],
                Command::CurveTo(a, b, c) => &[*a, *b, *c],
                Command::Close => &[],
            };
            for p in ends {
                let p = matrix.transform_point(*p);
                let round = [p.x - edge, p.y - edge, p.x + edge, p.y + edge];
                ink = joined(ink, spread(round, x.blur));
            }
        }
    }
    ink
}
