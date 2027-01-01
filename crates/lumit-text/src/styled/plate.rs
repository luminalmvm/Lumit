//! Plates: the box behind a block or its lines, and the boxes an animator puts
//! behind the words it reaches. Both go down before any letter.

use lumit_core::model::LinearColour;
use lumit_core::shape::letters::Contours;
use lumit_core::text::GlyphXform;
use zeno::{Command, Fill, PathBuilder, Transform};

use super::{columns, face_of, finite, lay, paint, Laid, Run, TextBlock};

/// One rounded box from `r`, left, top, right and bottom in raster px.
fn rounded(
    rgba: &mut [u8],
    (w, h): (u32, u32),
    r: [f32; 4],
    radius: f32,
    colour: [u8; 4],
    alpha: f32,
) {
    let radius = radius
        .min((r[2] - r[0]) * 0.5)
        .min((r[3] - r[1]) * 0.5)
        .max(0.0);
    // A box far past the raster is cut to it first, so a huge padding can't
    // ask for a huge mask. The cut edges are outside the picture anyway.
    #[allow(clippy::cast_precision_loss)] // raster sizes, far inside f32
    let (most_x, most_y) = (w as f32 + radius + 1.0, h as f32 + radius + 1.0);
    let least = -radius - 1.0;
    let (x0, y0) = (r[0].max(least), r[1].max(least));
    let (x1, y1) = (r[2].min(most_x), r[3].min(most_y));
    if !(x1 > x0 && y1 > y0) {
        return;
    }
    let mut path: Vec<Command> = Vec::new();
    path.add_round_rect([x0, y0], x1 - x0, y1 - y0, radius, radius);
    paint(
        rgba,
        (w, h),
        &path,
        Transform::IDENTITY,
        Fill::NonZero,
        colour,
        alpha,
    );
}

/// The leftmost and rightmost of some carets, or nothing when they enclose no
/// room.
fn span(carets: &[f32]) -> Option<(f32, f32)> {
    let left = carets.iter().copied().fold(f32::INFINITY, f32::min);
    let right = carets.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    (right > left).then_some((left, right))
}

pub(super) fn ring(into: &mut Contours, [x0, y0, x1, y1]: [f64; 4], radius: f64) {
    let r = radius.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5).max(0.0);
    let k = r * (1.0 - 0.552_284_749_830_793_4);
    into.move_to((x0 + r, y0));
    into.line_to((x1 - r, y0));
    into.curve_to((x1 - k, y0), (x1, y0 + k), (x1, y0 + r));
    into.line_to((x1, y1 - r));
    into.curve_to((x1, y1 - k), (x1 - k, y1), (x1 - r, y1));
    into.line_to((x0 + r, y1));
    into.curve_to((x0 + k, y1), (x0, y1 - k), (x0, y1 - r));
    into.line_to((x0, y0 + r));
    into.curve_to((x0, y0 + k), (x0 + k, y0), (x0 + r, y0));
}

pub(crate) type Plate = ([f32; 4], f32, LinearColour, f32);

pub(crate) fn still(block: &TextBlock<'_>) -> Vec<Plate> {
    if !block.style.plate_on {
        return Vec::new();
    }
    let laid = lay(block, &face_of(block));
    if laid.glyphs.is_empty() {
        return Vec::new();
    }
    let run = Run::Straight {
        origin: laid.origin(0.0),
        turn: columns::turn_of(&laid, columns::across_px(&laid, 0.0)),
    };
    boxes(block, &laid, &run, &[], 1.0)
}

pub(super) fn draw(
    rgba: &mut [u8],
    size: (u32, u32),
    block: &TextBlock<'_>,
    laid: &Laid,
    run: &Run<'_>,
    xforms: &[GlyphXform],
    zoom: f32,
) {
    for (r, radius, colour, alpha) in boxes(block, laid, run, xforms, zoom) {
        let colour = lumit_core::pixels::solid_rgba(colour);
        rounded(rgba, size, r, radius, colour, alpha);
    }
}

pub(super) fn boxes(
    block: &TextBlock<'_>,
    laid: &Laid,
    run: &Run<'_>,
    xforms: &[GlyphXform],
    zoom: f32,
) -> Vec<Plate> {
    let mut out = Vec::new();
    let Run::Straight { origin, turn } = run else {
        return out;
    };
    let style = block.style;
    let pad = finite(style.plate_padding).max(0.0) * laid.shrink;
    let radius = finite(style.plate_radius).max(0.0) * laid.shrink * zoom;
    // A line's box, from its carets and the font's ascent and descent. The
    // raster is `zoom` of its pixels to each of the layer's own.
    let line_box = |baseline: f32, (left, right): (f32, f32)| {
        columns::box_of(
            turn.as_ref(),
            zoom,
            [
                (origin[0] + left - pad) * zoom,
                (origin[1] + baseline - laid.ascent - pad) * zoom,
                (origin[0] + right + pad) * zoom,
                (origin[1] + baseline + laid.descent + pad) * zoom,
            ],
        )
    };

    if style.plate_on {
        let lines = laid
            .lines
            .iter()
            .filter_map(|line| Some(line_box(line.baseline, span(&line.carets)?)));
        if style.plate_lines {
            out.extend(lines.map(|r| (r, radius, style.plate, 1.0)));
        } else {
            let whole = lines.reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            out.extend(whole.map(|r| (r, radius, style.plate, 1.0)));
        }
    }

    if !xforms.iter().any(|x| x.plate[3] > 0.0) {
        return out;
    }
    // Each run of boxed letters with no space between them is one word, and
    // gets one box in the colour of its strongest letter.
    let chars: Vec<char> = block.text.chars().collect();
    let boxed = |ch: usize| {
        xforms
            .get(ch)
            .filter(|x| x.plate[3] > 0.0)
            .filter(|_| chars.get(ch).is_some_and(|c| !c.is_whitespace()))
            .map(|x| x.plate)
    };
    for line in &laid.lines {
        let letters = line.carets.len().saturating_sub(1);
        let mut run: Option<(usize, [f32; 4])> = None;
        for k in 0..=letters {
            let plate = (k < letters).then(|| boxed(line.start + k)).flatten();
            match (plate, run) {
                (Some(p), Some((from, strongest))) => {
                    run = Some((from, if p[3] > strongest[3] { p } else { strongest }));
                }
                (Some(p), None) => run = Some((k, p)),
                (None, Some((from, p))) => {
                    run = None;
                    let Some(edges) = line.carets.get(from..=k).and_then(span) else {
                        continue;
                    };
                    let colour = LinearColour([p[0], p[1], p[2], 1.0]);
                    out.push((line_box(line.baseline, edges), radius, colour, p[3]));
                }
                (None, None) => {}
            }
        }
    }
    out
}
