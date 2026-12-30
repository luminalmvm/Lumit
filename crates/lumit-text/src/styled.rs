//! Styled text: a block of lines set in any installed font.
//!
//! The words are shaped a line at a time, so kerning, ligatures and joined
//! scripts come out the way the font means them. Each glyph is then drawn from
//! its outline, which is what lets it be scaled, slanted and outlined without
//! going soft.

use std::collections::HashMap;

use lumit_core::mask::MaskPolyline;
use lumit_core::model::LinearColour;
use lumit_core::text::{orientation::VerticalAlign, GlyphXform, Kerning, Script, TextAlign};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::MetadataProvider;
use zeno::{Angle, Command, Fill, Join, PathBuilder, Stroke, Transform};

use crate::animated::animator_margin;
use crate::fonts::Face;
use crate::{BlockLayout, BlockLine, GlyphOutline, RasterText, TextBlock};

mod axes;
mod bidi;
mod columns;
mod emoji;
mod ink;
use ink::{over, paint};
pub(crate) mod plate;
pub(crate) mod reach;
mod shape;
pub(crate) mod window;
mod wrap;
use axes::{face_of, respace};
use ink::lay_whole;
use shape::{carets, Row};
use wrap::{breaks, lines_of};

pub(crate) const MAX_SIZE: f32 = 2000.0;
/// The most pixels a block is allowed to ask for, so a long title at a huge
/// size can't ask for gigabytes (docs/14 §5).
const MAX_AREA: f64 = 8192.0 * 8192.0;
/// Super and subscript letters are this much of the size, and sit this much of
/// the size off the baseline. After Effects' own numbers.
const SCRIPT_SCALE: f32 = 0.583;
const SCRIPT_SHIFT: f32 = 0.333;
const SMALL_CAPS_SCALE: f32 = 0.7;
/// How far faux italic leans: the tangent of 12 degrees.
const FAUX_SLANT: f32 = 0.2126;
pub(crate) const FAUX_BOLD: f32 = 0.04;

struct Placed {
    glyph: u32,
    emoji: Option<std::sync::Arc<Face>>,
    /// The character it came from, counted over the whole text. A ligature
    /// belongs to its first character.
    ch: usize,
    line: usize,
    /// The pen position along the line, from the block's left edge.
    x: f32,
    dx: f32,
    /// How far below the line's baseline the glyph's own baseline sits.
    dy: f32,
    advance: f32,
    /// Px per font unit, before the style's own scale.
    scale: f32,
    /// The place on the font's axes an animator set this letter at, as an
    /// index into [`Laid::places`]. `None` is the layer's own place.
    place: Option<usize>,
    /// How far the letter is drawn off its pen position, which is how a letter
    /// grows about its middle under Per character spacing.
    nudge: f32,
    upright: Option<[f32; 2]>,
}

struct Line {
    /// The index of the line's first character in the whole text.
    start: usize,
    baseline: f32,
    /// One x per gap between characters, from the block's left edge.
    carets: Vec<f32>,
}

struct Laid {
    glyphs: Vec<Placed>,
    lines: Vec<Line>,
    /// The words' own box, without the room round it.
    width: f32,
    height: f32,
    /// Room kept round the words for an outline or a slant to draw into.
    pad: f32,
    pad_top: f32,
    pad_bottom: f32,
    ascent: f32,
    descent: f32,
    size: f32,
    /// The size before Shrink to fit. The room for animated letters is cut
    /// from it, so it stays the room every other reader works out.
    full: f32,
    /// How much of the size Shrink to fit left. What the style measures in px
    /// is drawn at this much of itself.
    shrink: f32,
    /// How much smaller again the words have to be set to fit their box. One
    /// when they fit, and when Shrink to fit is off.
    fit: f32,
    scale_x: f32,
    scale_y: f32,
    places: Vec<harfrust::Font>,
    turn: Option<columns::Turn>,
}

impl Laid {
    /// Where the words' box starts inside the raster.
    fn origin(&self, margin: f32) -> [f32; 2] {
        [self.pad + margin, self.pad_top + margin]
    }

    /// The raster's size, with `margin` more a side for animated letters.
    fn raster_size(&self, margin: f32) -> (u32, u32) {
        if self.glyphs.is_empty() {
            return (1, 1);
        }
        let w = f64::from((self.width.ceil() + 2.0 * (self.pad + margin)).max(1.0))
            .min(f64::from(crate::MAX_PATH_BOX_PX));
        let h = f64::from(
            (self.height.ceil() + self.pad_top + self.pad_bottom + 2.0 * margin).max(1.0),
        )
        .min(f64::from(crate::MAX_PATH_BOX_PX))
        .min((MAX_AREA / w).floor().max(1.0));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (w as u32, h as u32)
    }
}

fn clamped_scale(per_cent: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let s = (per_cent / 100.0) as f32;
    if s.is_finite() {
        s.clamp(0.01, 100.0)
    } else {
        1.0
    }
}

fn finite(v: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let v = v as f32;
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn lay(block: &TextBlock<'_>, face: &Face) -> Laid {
    let Some(paragraph) = columns::across(block.paragraph) else {
        return fit(block, face, false);
    };
    let turned = TextBlock {
        paragraph: &paragraph,
        ..*block
    };
    columns::turned(fit(&turned, face, true))
}

/// Lay the block out, set smaller when Shrink to fit is on and the words
/// overrun their box.
fn fit(block: &TextBlock<'_>, face: &Face, upright: bool) -> Laid {
    if !(block.paragraph.shrink && block.paragraph.box_width > 0.0) {
        return lay_at(block, face, None, upright);
    }
    let laid = lay_at(block, face, Some(1.0), upright);
    if laid.fit >= 1.0 {
        return laid;
    }
    // Widths and heights follow the size in step, so one measure gives the
    // factor. A hair under it, so rounding can't leave a line just over.
    lay_at(block, face, Some(laid.fit * 0.9999), upright)
}

fn named_emoji(family: &str) -> bool {
    family.to_ascii_lowercase().contains("emoji")
}

/// Lay the block out. `shrink` is how much of its size Shrink to fit sets it
/// at, and with it no line wraps. `None` wraps to the box as ever.
fn lay_at(block: &TextBlock<'_>, face: &Face, shrink: Option<f32>, upright: bool) -> Laid {
    let style = block.style;
    let paragraph = block.paragraph;
    let full = if block.size.is_finite() {
        block.size.clamp(1.0, MAX_SIZE)
    } else {
        72.0
    };
    let size = (full * shrink.unwrap_or(1.0)).max(1.0);
    // What the style measures in px takes the same factor as the size, so
    // the words look the same, only smaller. The box and its indents stay.
    let k = size / full;
    let px = |v: f64| finite(v) * k;
    let (scale_x, scale_y) = (clamped_scale(style.scale_x), clamped_scale(style.scale_y));
    let upem = f32::from(face.shaper.units_per_em()).max(1.0);
    let unit = size / upem;
    let (ascent, descent) = face.font().map_or((size * 0.8, size * 0.2), |font| {
        let m = font.metrics(
            Size::new(size),
            LocationRef::new(face.shaper.normalized_coords()),
        );
        (m.ascent * scale_y, -m.descent * scale_y)
    });

    let script_scale = match style.script {
        Script::Normal => 1.0,
        Script::Superscript | Script::Subscript => SCRIPT_SCALE,
    };
    // Up is positive here, the way the panel shows it.
    let lift = px(style.baseline_shift)
        + match style.script {
            Script::Normal => 0.0,
            Script::Superscript => size * SCRIPT_SHIFT * scale_y,
            Script::Subscript => -size * SCRIPT_SHIFT * scale_y,
        };
    let tracking = finite(style.tracking) / 1000.0 * size * scale_x;

    let off = |tag: &[u8; 4]| harfrust::Feature::new(harfrust::Tag::new(tag), 0, ..);
    let mut features = Vec::new();
    if style.kerning == Kerning::Off {
        features.push(off(b"kern"));
    }
    if !style.ligatures {
        features.push(off(b"liga"));
        features.push(off(b"clig"));
    }
    features.extend(
        style
            .features
            .iter()
            .filter_map(|f| f.parse::<harfrust::Feature>().ok())
            .map(|f| harfrust::Feature::new(f.tag, f.value, ..)),
    );
    let setting = shape::Setting {
        shaper: harfrust::ShaperFont::new(&face.shaper),
        size,
        emoji_family: &style.emoji_family,
        own_emoji: Some(face).filter(|face| {
            style.emoji_family.is_empty() && (named_emoji(&style.family) || face.has_colour())
        }),
        features,
        caps: style.caps,
        unit,
        script_scale,
        scale: (scale_x, scale_y),
        tracking,
        lift,
        upright,
    };

    let (left, right, first_line) = (
        finite(paragraph.indent_left),
        finite(paragraph.indent_right),
        finite(paragraph.indent_first),
    );
    let wrap = Some(finite(paragraph.box_width))
        .filter(|w| *w > 0.0)
        .map(|w| w.min(crate::MAX_PATH_BOX_PX));

    let mut glyphs: Vec<Placed> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    for (start, chars) in lines_of(block.text) {
        let room = wrap
            .filter(|_| shrink.is_none())
            .map(|w| (w - left - right, first_line));
        if bidi::lay(&setting, &chars, start, room, &mut glyphs, &mut rows) {
            continue;
        }
        let run = setting.shape(&chars, None);
        let (backwards, pen) = (run.backwards, run.pen);
        let first = glyphs.len();
        glyphs.extend(run.glyphs.into_iter().map(|g| Placed {
            ch: start + g.ch,
            line: rows.len(),
            ..g
        }));
        // Tracking is room between letters, so the last letter's share is
        // given back. A centred line is then centred on its ink.
        let width = if glyphs.len() > first {
            (pen - tracking).max(0.0)
        } else {
            0.0
        };
        let end = if backwards { 0.0 } else { width };
        let carets = carets(&run.spans, chars.len(), end, backwards);
        let cuts = match wrap {
            Some(w) if !backwards && shrink.is_none() => {
                breaks(&chars, &carets, w - left - right, first_line, tracking)
            }
            _ => Vec::new(),
        };
        if cuts.is_empty() {
            rows.push(Row {
                start,
                width,
                carets,
                spaces: Vec::new(),
                letters: Vec::new(),
                first: true,
                last: true,
            });
            continue;
        }
        // Each line is its characters up to the space it broke at. That space
        // belongs to neither line, the same as a break the user typed.
        let paragraph_first = rows.len();
        let mut from = 0usize;
        for to in cuts.iter().copied().chain([chars.len()]) {
            let x0 = carets.get(from).copied().unwrap_or(0.0);
            let end = if to == chars.len() {
                width
            } else {
                carets.get(to).copied().unwrap_or(x0) - tracking
            };
            let mut count = 0.0f32;
            let mut spaces = Vec::with_capacity(to - from + 1);
            for ch in chars.get(from..to).into_iter().flatten() {
                spaces.push(count);
                if *ch == ' ' {
                    count += 1.0;
                }
            }
            spaces.push(count);
            for glyph in glyphs.get_mut(first..).into_iter().flatten() {
                if (from..=to).contains(&(glyph.ch - start)) {
                    glyph.line = rows.len();
                    glyph.x -= x0;
                }
            }
            rows.push(Row {
                start: start + from,
                width: (end - x0).max(0.0),
                carets: carets
                    .get(from..=to)
                    .into_iter()
                    .flatten()
                    .map(|x| x - x0)
                    .collect(),
                spaces,
                letters: Vec::new(),
                first: rows.len() == paragraph_first,
                last: to == chars.len(),
            });
            from = to + 1;
        }
    }

    let indent = |row: &Row| left + if row.first { first_line } else { 0.0 };
    let width = rows
        .iter()
        .map(|row| indent(row) + row.width + right)
        .fold(wrap.unwrap_or(0.0), f32::max);
    let mut fit = 1.0f32;
    if let (Some(_), Some(w)) = (shrink, wrap) {
        for row in rows.iter().filter(|row| row.width > 0.0) {
            fit = fit.min(((w - indent(row) - right) / row.width).max(0.0));
        }
    }
    let leading = style
        .leading
        .map_or(size * 1.2, px)
        .clamp(0.0, MAX_SIZE * 4.0);
    let between = px(paragraph.space_before) + px(paragraph.space_after);

    let mut lines = Vec::with_capacity(rows.len());
    // How far each line's glyphs move: the line as a whole, then each space.
    let mut moves: Vec<(usize, f32, f32, Vec<f32>)> = Vec::with_capacity(rows.len());
    let mut baseline = ascent;
    for (i, mut row) in rows.into_iter().enumerate() {
        if i > 0 {
            baseline += leading + if row.first { between } else { 0.0 };
        }
        let free = width - (indent(&row) + row.width + right);
        let gaps = row.spaces.iter().copied().fold(0.0, f32::max);
        // A justified line gives its spare room to its spaces. A paragraph's
        // last line is left as it is, and so is a line with no spaces.
        let stretch = if paragraph.justify && wrap.is_some() && !row.last && gaps > 0.0 {
            free / gaps
        } else {
            0.0
        };
        let x = indent(&row)
            + if stretch > 0.0 {
                0.0
            } else {
                match paragraph.align {
                    TextAlign::Left => 0.0,
                    TextAlign::Centre => free * 0.5,
                    TextAlign::Right => free,
                }
            };
        for (k, caret) in row.carets.iter_mut().enumerate() {
            *caret += x + stretch * row.spaces.get(k).copied().unwrap_or(0.0);
        }
        lines.push(Line {
            start: row.start,
            baseline,
            carets: row.carets,
        });
        let letters = if row.letters.is_empty() {
            row.spaces
        } else {
            row.letters
        };
        moves.push((row.start, x, stretch, letters));
    }
    for glyph in &mut glyphs {
        if let Some((start, x, stretch, spaces)) = moves.get(glyph.line) {
            let before = glyph
                .ch
                .checked_sub(*start)
                .and_then(|k| spaces.get(k))
                .copied()
                .unwrap_or(0.0);
            glyph.x += x + stretch * before;
        }
    }
    let mut height = lines.last().map_or(ascent, |l| l.baseline) + descent;
    // A box of fixed height keeps its size whatever the words, and its lines
    // sit at its top, middle or bottom.
    let fixed = Some(paragraph.box_height)
        .filter(|h| h.is_finite())
        .map_or(0.0, |h| h.min(crate::MAX_PATH_BOX_PX));
    if fixed > 0.0 {
        if shrink.is_some() && height > fixed {
            fit = fit.min(fixed / height);
        }
        let drop = match paragraph.vertical {
            VerticalAlign::Top => 0.0,
            VerticalAlign::Middle => (fixed - height) * 0.5,
            VerticalAlign::Bottom => fixed - height,
        };
        for line in &mut lines {
            line.baseline += drop;
        }
        height = fixed;
    }

    let stroke = if style.stroke_on {
        px(style.stroke_width).max(0.0) * 0.5
    } else {
        0.0
    };
    let plate = if style.plate_on || block.boxed {
        px(style.plate_padding).clamp(0.0, MAX_SIZE)
    } else {
        0.0
    };
    let pad = (stroke + size * 0.15 * scale_x.max(scale_y).max(1.0))
        .max(plate)
        .ceil();
    Laid {
        glyphs,
        lines,
        width,
        height,
        pad,
        pad_top: pad + lift.max(0.0).ceil(),
        pad_bottom: pad + (-lift).max(0.0).ceil(),
        ascent,
        descent,
        size,
        full,
        shrink: k,
        fit,
        scale_x,
        scale_y,
        places: Vec::new(),
        turn: None,
    }
}

pub(crate) fn layout(block: &TextBlock<'_>, animated: bool) -> BlockLayout {
    layout_set(block, animated, &[])
}

pub(crate) fn layout_set(
    block: &TextBlock<'_>,
    animated: bool,
    xforms: &[GlyphXform],
) -> BlockLayout {
    let face = face_of(block);
    let mut laid = lay(block, &face);
    respace(&mut laid, &face, xforms, block);
    let margin = if animated {
        animator_margin(laid.full)
    } else {
        0.0
    };
    let (width, height) = laid.raster_size(margin);
    let [ox, oy] = laid.origin(margin);
    let out = BlockLayout {
        width,
        height,
        ascent: laid.ascent,
        descent: laid.descent,
        left: ox,
        right: ox + laid.width,
        lines: laid
            .lines
            .iter()
            .map(|line| BlockLine {
                start: line.start,
                baseline: line.baseline + oy,
                carets: line.carets.iter().map(|x| x + ox).collect(),
            })
            .collect(),
    };
    columns::settle(&laid, margin, out)
}

/// A glyph's outline in font units, y up, as the rasteriser's own commands.
struct Path(Vec<Command>);

impl OutlinePen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to([x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to([x, y]);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to([cx0, cy0], [x, y]);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to([cx0, cy0], [cx1, cy1], [x, y]);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// Font units to the glyph's own px: scaled, slanted if faux italic, and
/// turned the right way up. The origin is the pen position on the baseline.
fn glyph_matrix(glyph: &Placed, laid: &Laid, slanted: bool) -> Transform {
    let slant = if slanted { FAUX_SLANT } else { 0.0 };
    Transform::new(
        laid.scale_x * glyph.scale,
        0.0,
        laid.scale_x * slant * glyph.scale,
        -laid.scale_y * glyph.scale,
        0.0,
        0.0,
    )
}

/// What an animator does to a letter, about its own middle on the baseline.
fn animated(matrix: Transform, advance: f32, x: &GlyphXform) -> Transform {
    let middle = advance * 0.5;
    let scaled = columns::after(
        &matrix.then_translate(-middle, 0.0),
        &Transform::scale(x.scale[0], x.scale[1]),
    );
    // Skew slants the letter about the same middle, before it is turned.
    let slanted = match crate::blur::skew_matrix(x.skew, x.skew_axis) {
        Some([xx, yx, xy, yy]) => {
            columns::after(&scaled, &Transform::new(xx, yx, xy, yy, 0.0, 0.0))
        }
        None => scaled,
    };
    columns::after(
        &slanted,
        &Transform::rotation(Angle::from_degrees(x.rotation)),
    )
    .then_translate(middle + x.position[0], x.position[1])
}

enum Run<'a> {
    Straight {
        origin: [f32; 2],
        turn: Option<Transform>,
    },
    Along {
        path: &'a MaskPolyline,
        offset: f32,
    },
}

impl Run<'_> {
    /// The glyph's own px to the raster's, or nothing for a glyph that fell
    /// off the end of an open path.
    fn place(&self, laid: &Laid, glyph: &Placed, flat_x: f32) -> Option<Transform> {
        match self {
            Run::Straight { origin, .. } => {
                let baseline = laid.lines.get(glyph.line).map_or(0.0, |l| l.baseline);
                Some(Transform::translation(
                    origin[0] + glyph.x,
                    origin[1] + baseline + glyph.dy,
                ))
            }
            Run::Along { path, offset } => {
                let total = path.length();
                let wanted = offset + flat_x;
                let s = if path.closed {
                    if total > 0.0 {
                        wanted.rem_euclid(total)
                    } else {
                        0.0
                    }
                } else if wanted < 0.0 || wanted > total {
                    return None;
                } else {
                    wanted
                };
                let o = path.point_at(s);
                let tan = path.tangent_at(s);
                Some(columns::after(
                    &Transform::translation(glyph.dx, glyph.dy),
                    &Transform::new(tan[0], tan[1], -tan[1], tan[0], o[0], o[1]),
                ))
            }
        }
    }
}

/// Every glyph with the matrix that takes its outline to the raster. On a
/// path the lines run on one after another, since a curve has one baseline.
fn placements(
    laid: &Laid,
    run: &Run<'_>,
    xforms: &[GlyphXform],
    slanted: bool,
) -> Vec<(usize, Transform, GlyphXform)> {
    let mut out = Vec::with_capacity(laid.glyphs.len());
    let mut flat = 0.0f32;
    // Along a path, the tracking an animator adds after each letter pushes
    // on every letter after it. On straight lines [`respace`] has done it.
    let em = laid.size / 1000.0;
    let mut tracked = 0.0f32;
    for (i, glyph) in laid.glyphs.iter().enumerate() {
        let flat_x = flat + tracked;
        flat += glyph.advance;
        let x = xforms.get(glyph.ch).copied().unwrap_or_default();
        if x.tracking.is_finite() {
            tracked += x.tracking * em;
        }
        let (sx, sy) = (x.scale[0], x.scale[1]);
        if !(x.opacity > 0.0 && sx.abs() >= 1e-4 && sy.abs() >= 1e-4) {
            continue;
        }
        let Some(place) = run.place(laid, glyph, flat_x) else {
            continue;
        };
        let own = glyph_matrix(glyph, laid, slanted).then_translate(glyph.nudge, 0.0);
        let own = columns::stand(laid, glyph).map_or(own, |stand| columns::after(&own, &stand));
        let matrix = animated(own, glyph.advance, &x);
        let placed = columns::after(&matrix, &place);
        let placed = match run {
            Run::Straight {
                turn: Some(turn), ..
            } => columns::after(&placed, turn),
            _ => placed,
        };
        out.push((i, placed, x));
    }
    out
}

fn glyph_path(
    outlines: &skrifa::outline::OutlineGlyphCollection<'_>,
    laid: &Laid,
    glyph: &Placed,
    location: LocationRef<'_>,
) -> Vec<Command> {
    let location = glyph
        .place
        .and_then(|p| laid.places.get(p))
        .map_or(location, |f| LocationRef::new(f.normalized_coords()));
    let mut pen = Path(Vec::new());
    if let Some(outline) = outlines.get(skrifa::GlyphId::new(glyph.glyph)) {
        // A glyph that fails to draw is left out, the frame carries on.
        let _ = outline.draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen);
    }
    pen.0
}

fn tinted(fill: LinearColour, x: &GlyphXform) -> LinearColour {
    let [r, g, b, a] = fill.0;
    LinearColour([r + x.fill[0], g + x.fill[1], b + x.fill[2], a])
}

/// Draw the laid words into a `w` × `h` raster, `zoom` raster pixels to each
/// of the layer's own: a layer shown larger than its own size is drawn that
/// large, so its letters stay sharp.
fn draw(
    block: &TextBlock<'_>,
    face: &Face,
    laid: &Laid,
    run: &Run<'_>,
    xforms: &[GlyphXform],
    (w, h): (u32, u32),
    zoom: f32,
) -> Vec<u8> {
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    // Plates sit under the letters. Along a path there are none.
    plate::draw(&mut rgba, (w, h), block, laid, run, xforms, zoom);
    let Some(font) = face.font() else {
        return rgba;
    };
    let style = block.style;
    let outlines = font.outline_glyphs();
    let location = LocationRef::new(face.shaper.normalized_coords());
    // A letter is drawn at its own place on the font's axes, so one shape
    // per glyph and place.
    let mut paths: HashMap<(u32, Option<usize>), Vec<Command>> = HashMap::new();
    let stroke_colour = lumit_core::pixels::solid_rgba(style.stroke);
    let stroke_width = finite(style.stroke_width).max(0.0) * laid.shrink;

    // Widths in the layer's own pixels, drawn `zoom` times as wide.
    let mut outline = Stroke::new(stroke_width * zoom);
    outline.join(Join::Miter).miter_limit(4.0).scale(false);
    let mut bold = Stroke::new(laid.size * FAUX_BOLD * zoom);
    bold.join(Join::Round).scale(false);
    let stroked = style.stroke_on && stroke_width > 0.0;
    // Letter by letter, each letter's fill and outline go down together. All
    // together is two passes: every letter's lower one, then every upper one.
    let passes: &[(bool, bool)] = if style.strokes_together {
        &[(true, false), (false, true)]
    } else {
        &[(true, true)]
    };

    let mut scratch: Vec<u8> = Vec::new();
    let mut whole: Vec<u8> = Vec::new();
    for &(lower, upper) in passes {
        let (fill_now, stroke_now) = if style.stroke_over {
            (lower, upper)
        } else {
            (upper, lower)
        };
        for (i, matrix, x) in placements(laid, run, xforms, style.faux_italic) {
            let matrix = matrix.then_scale(zoom, zoom);
            let Some(glyph) = laid.glyphs.get(i) else {
                continue;
            };
            let image;
            let path = if let Some(face) = &glyph.emoji {
                image = emoji::art(face, glyph.glyph);
                let Some(image) = image.as_deref() else {
                    continue;
                };
                match image {
                    emoji::Art::Mono(path) => path,
                    _ => {
                        if fill_now && style.fill_on {
                            image.draw(
                                &mut rgba,
                                &mut scratch,
                                (w, h),
                                matrix,
                                x.opacity,
                                x.blur * zoom,
                            );
                        }
                        continue;
                    }
                }
            } else {
                paths
                    .entry((glyph.glyph, glyph.place))
                    .or_insert_with(|| glyph_path(&outlines, laid, glyph, location))
            };
            if path.is_empty() {
                continue; // a space carries advance and no ink
            }
            let fill = lumit_core::pixels::solid_rgba(tinted(block.fill, &x));
            // A blurred letter is drawn alone, blurred, then laid over.
            let blur = x.blur * zoom;
            let blurred = blur.is_finite() && blur >= 0.5;
            if blurred && scratch.is_empty() {
                scratch = vec![0u8; rgba.len()];
            }
            let see_through = x.opacity < 1.0 || fill[3] < 255;
            if style.faux_bold && see_through && whole.is_empty() {
                whole = vec![0u8; rgba.len()];
            }
            let mut inked: Option<[u32; 4]> = None;
            let mut cover = |rect: Option<[u32; 4]>| {
                inked = match (inked, rect) {
                    (Some(a), Some(b)) => Some(crate::blur::joined(a, b)),
                    (a, b) => a.or(b),
                };
            };
            let size = (w, h);
            let target: &mut Vec<u8> = if blurred { &mut scratch } else { &mut rgba };
            if stroked && stroke_now && !style.stroke_over {
                cover(paint(
                    target,
                    size,
                    path,
                    matrix,
                    outline,
                    stroke_colour,
                    x.opacity,
                ));
            }
            if style.fill_on && fill_now && style.faux_bold && see_through {
                let solid = [fill[0], fill[1], fill[2], 255];
                let thick = paint(&mut whole, size, path, matrix, bold, solid, 1.0);
                let plain = paint(&mut whole, size, path, matrix, Fill::NonZero, solid, 1.0);
                let alpha = f32::from(fill[3]) / 255.0 * x.opacity.clamp(0.0, 1.0);
                for rect in [thick, plain].into_iter().flatten() {
                    lay_whole(target, &mut whole, w, rect, alpha);
                    cover(Some(rect));
                }
            } else if style.fill_on && fill_now {
                if style.faux_bold {
                    cover(paint(target, size, path, matrix, bold, fill, x.opacity));
                }
                cover(paint(
                    target,
                    size,
                    path,
                    matrix,
                    Fill::NonZero,
                    fill,
                    x.opacity,
                ));
            }
            if stroked && stroke_now && style.stroke_over {
                cover(paint(
                    target,
                    size,
                    path,
                    matrix,
                    outline,
                    stroke_colour,
                    x.opacity,
                ));
            }
            if let (true, Some(rect)) = (blurred, inked) {
                crate::blur::blur_over(&mut scratch, &mut rgba, (w, h), rect, blur);
            }
        }
    }
    rgba
}

pub(crate) fn rasterise(block: &TextBlock<'_>, xforms: &[GlyphXform]) -> RasterText {
    rasterise_zoomed(block, xforms, 1.0, None, [0; 4])
}

/// [`rasterise`] drawn `zoom` times as large, the raster's own size grown
/// with it. `fit` lays the words into another raster's frame instead of the
/// styled one's: its left edge and first baseline, and its size, in the
/// layer's own pixels. That is how an unstyled line, which the plain path
/// lays out and crops tighter, is drawn larger exactly where it sat. Without
/// `fit`, the raster grows by `grow` on the left, top, right and bottom.
pub(crate) fn rasterise_zoomed(
    block: &TextBlock<'_>,
    xforms: &[GlyphXform],
    zoom: f32,
    fit: Option<([f32; 2], (u32, u32))>,
    grow: [u32; 4],
) -> RasterText {
    let face = face_of(block);
    let mut laid = lay(block, &face);
    respace(&mut laid, &face, xforms, block);
    let margin = if xforms.is_empty() {
        0.0
    } else {
        animator_margin(laid.full)
    };
    if laid.glyphs.is_empty() {
        return RasterText {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
    }
    let first = laid.lines.first().map_or(0.0, |l| l.baseline);
    let (origin, (width, height)) = match fit {
        Some(([left, baseline], size)) => ([left, baseline - first], size),
        None => {
            let ([x, y], (w, h)) = (laid.origin(margin), laid.raster_size(margin));
            let [left, top, right, bottom] = columns::flat(&laid, grow);
            #[allow(clippy::cast_precision_loss)] // px
            let origin = [x + left as f32, y + top as f32];
            (origin, (w + left + right, h + top + bottom))
        }
    };
    let turn = columns::turn_of(&laid, height as f32);
    let (width, height) = columns::turned_size(&laid, (width, height));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (width, height) = (
        (width as f32 * zoom).round().max(1.0) as u32,
        (height as f32 * zoom).round().max(1.0) as u32,
    );
    let run = Run::Straight { origin, turn };
    RasterText {
        width,
        height,
        rgba: draw(block, &face, &laid, &run, xforms, (width, height), zoom),
    }
}

/// The letters' outlines, and how much of the size Shrink to fit left, which
/// an outline's width takes too.
pub(crate) fn outlines(
    block: &TextBlock<'_>,
    path: Option<&MaskPolyline>,
    offset: f32,
    xforms: &[GlyphXform],
) -> (Vec<GlyphOutline>, f64) {
    let face = face_of(block);
    let Some(font) = face.font() else {
        return (Vec::new(), 1.0);
    };
    let path = path.filter(|p| !p.is_empty());
    let mut laid = match path {
        Some(_) => lay_at(block, &face, None, false),
        None => lay(block, &face),
    };
    respace(&mut laid, &face, xforms, block);
    let run = match path {
        Some(path) => Run::Along { path, offset },
        None => Run::Straight {
            origin: laid.origin(0.0),
            turn: columns::turn_of(&laid, columns::across_px(&laid, 0.0)),
        },
    };
    let glyphs = font.outline_glyphs();
    let location = LocationRef::new(face.shaper.normalized_coords());
    let chars: Vec<char> = block.text.chars().collect();
    let mut out = Vec::new();
    for (i, matrix, _) in placements(&laid, &run, &[], block.style.faux_italic) {
        let Some(glyph) = laid.glyphs.get(i) else {
            continue;
        };
        let fallback = glyph
            .emoji
            .as_ref()
            .and_then(|f| f.font())
            .map(|f| f.outline_glyphs());
        let Some(outline) = fallback
            .as_ref()
            .unwrap_or(&glyphs)
            .get(skrifa::GlyphId::new(glyph.glyph))
        else {
            continue;
        };
        let mut pen = crate::Outliner::new(|x, y| {
            let p = matrix.transform_point(zeno::Point::new(x, y));
            (f64::from(p.x), f64::from(p.y))
        });
        let place = glyph.place.and_then(|p| laid.places.get(p));
        let location = place.map_or(location, |f| LocationRef::new(f.normalized_coords()));
        if outline
            .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
            .is_err()
        {
            continue;
        }
        let contours = pen.finish();
        if !contours.is_empty() {
            out.push(GlyphOutline {
                ch: chars.get(glyph.ch).copied().unwrap_or(' '),
                contours,
            });
        }
    }
    (out, f64::from(laid.shrink))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod path_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
