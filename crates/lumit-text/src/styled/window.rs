use std::collections::HashMap;

use lumit_core::mask::MaskPolyline;
use lumit_core::model::LinearColour;
use lumit_core::shape::ink::{shade, Ink};
use lumit_core::shape::letters::Contours;
use lumit_core::text::GlyphXform;
use skrifa::instance::LocationRef;
use skrifa::MetadataProvider;
use zeno::{Command, Fill, Join, Stroke, Style, Transform};

use super::{
    columns, face_of, finite, glyph_path, lay, lay_at, placements, plate, respace, tinted, Laid,
    Run, FAUX_BOLD,
};
use crate::animated::animator_margin;
use crate::blur::Soft;
use crate::fonts::Face;
use crate::window::Window;
use crate::TextBlock;

pub(super) fn collect(into: &mut Contours, commands: &[Command]) {
    let at = |p: &zeno::Point| (f64::from(p.x), f64::from(p.y));
    let mut pen = (0.0, 0.0);
    for command in commands {
        match command {
            Command::MoveTo(p) => {
                pen = at(p);
                into.move_to(pen);
            }
            Command::LineTo(p) => {
                pen = at(p);
                into.line_to(pen);
            }
            Command::QuadTo(c, p) => {
                let (c, to) = (at(c), at(p));
                let near = |from: (f64, f64)| {
                    (
                        from.0 + (c.0 - from.0) * 2.0 / 3.0,
                        from.1 + (c.1 - from.1) * 2.0 / 3.0,
                    )
                };
                into.curve_to(near(pen), near(to), to);
                pen = to;
            }
            Command::CurveTo(a, b, p) => {
                pen = at(p);
                into.curve_to(at(a), at(b), pen);
            }
            Command::Close => {}
        }
    }
}

fn narrowed(how: Style<'static>, k: f32) -> Style<'static> {
    match how {
        Style::Stroke(mut stroke) => {
            stroke.width *= k;
            Style::Stroke(stroke)
        }
        fill => fill,
    }
}

fn sees(path: &[Command], matrix: &Transform, reach: f32, (w, h): (u32, u32)) -> Option<[f32; 4]> {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut cover = |p: &zeno::Point| {
        let p = matrix.transform_point(*p);
        b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    };
    for command in path {
        match command {
            Command::MoveTo(p) | Command::LineTo(p) => cover(p),
            Command::QuadTo(a, p) => [a, p].map(&mut cover).into_iter().for_each(drop),
            Command::CurveTo(a, c, p) => [a, c, p].map(&mut cover).into_iter().for_each(drop),
            Command::Close => {}
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (w as f32, h as f32);
    let inside =
        b[2] + reach >= 0.0 && b[3] + reach >= 0.0 && b[0] - reach <= w && b[1] - reach <= h;
    inside.then_some(b)
}

struct Pen<'a> {
    rgba: &'a mut Vec<u8>,
    size: (u32, u32),
    waiting: Contours,
    colour: LinearColour,
    mirrored: bool,
}

impl Pen<'_> {
    fn settle<I: Ink<N>, const N: usize>(&mut self) {
        if !self.waiting.is_empty() {
            self.waiting.lay::<I, N>(self.rgba, self.colour, 1.0);
        }
    }

    fn fill<I: Ink<N>, const N: usize>(
        &mut self,
        commands: &[Command],
        colour: LinearColour,
        opacity: f32,
        mirrored: bool,
    ) {
        if opacity >= 1.0 && colour.0[3] >= 1.0 {
            if colour != self.colour || mirrored != self.mirrored {
                self.settle::<I, N>();
                self.colour = colour;
                self.mirrored = mirrored;
            }
            collect(&mut self.waiting, commands);
            return;
        }
        self.settle::<I, N>();
        let mut alone = Contours::new(self.size);
        collect(&mut alone, commands);
        alone.lay::<I, N>(self.rgba, colour, opacity.clamp(0.0, 1.0));
    }
}

fn lay_whole<I: Ink<N>, const N: usize>(
    onto: &mut [u8],
    size: (u32, u32),
    whole: &mut Vec<u8>,
    outlines: &[Vec<Command>],
    colour: LinearColour,
    opacity: f32,
) {
    if whole.len() != onto.len() {
        *whole = vec![0u8; onto.len()];
    }
    let [r, g, b, a] = colour.0;
    let rects: Vec<[u32; 4]> = outlines
        .iter()
        .filter_map(|outline| {
            let mut alone = Contours::new(size);
            collect(&mut alone, outline);
            alone.lay::<I, N>(whole, LinearColour([r, g, b, 1.0]), 1.0)
        })
        .collect();
    let ink = shade(colour);
    let ink = I::colour([ink[0], ink[1], ink[2]]);
    let alpha = a.clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0);
    let wide = size.0 as usize;
    for [x0, y0, x1, y1] in rects {
        for y in y0 as usize..y1 as usize {
            let row = (y * wide + x0 as usize) * N..(y * wide + x1 as usize) * N;
            let (Some(to), Some(from)) = (onto.get_mut(row.clone()), whole.get_mut(row)) else {
                continue;
            };
            for (px, held) in to.chunks_exact_mut(N).zip(from.chunks_exact_mut(N)) {
                let cover = I::read(held)[3];
                if cover > 0.0 {
                    I::over(px, ink, cover * alpha);
                    held.fill(0);
                }
            }
        }
    }
}

fn to_window(window: &Window) -> impl Fn(Transform) -> Transform + '_ {
    move |matrix| {
        let k = window.scale;
        let by = |v: f32| (f64::from(v) * k) as f32;
        let along = |v: f32, corner: f64| ((f64::from(v) - corner) * k) as f32;
        Transform::new(
            by(matrix.xx),
            by(matrix.xy),
            by(matrix.yx),
            by(matrix.yy),
            along(matrix.x, window.corner.0),
            along(matrix.y, window.corner.1),
        )
    }
}

fn draw_emoji<I: Ink<N>, const N: usize>(
    pen: &mut Pen<'_>,
    image: &super::emoji::Art,
    matrix: Transform,
    opacity: f32,
    blur: f32,
    tile: &mut Vec<u8>,
    scratch: &mut Vec<u8>,
) {
    let Some([l, t, r, b]) = image.bounds(matrix) else {
        return;
    };
    let (w, h) = pen.size;
    let pad = crate::blur::spread(blur) + 1.;
    let left = ((l - pad) as u32).min(w);
    let top = ((t - pad) as u32).min(h);
    let width = ((r + pad).ceil() as u32).min(w).saturating_sub(left);
    let height = ((b + pad).ceil() as u32).min(h).saturating_sub(top);
    if width == 0 || height == 0 {
        return;
    }
    tile.clear();
    tile.resize(width as usize * height as usize * 4, 0);
    image.draw(
        tile,
        scratch,
        (width, height),
        matrix.then_translate(-(left as f32), -(top as f32)),
        opacity,
        blur,
    );
    for (y, row) in tile.chunks_exact(width as usize * 4).enumerate() {
        let start = ((top as usize + y) * w as usize + left as usize) * N;
        for (src, dst) in row
            .chunks_exact(4)
            .zip(pen.rgba[start..].chunks_exact_mut(N))
        {
            if src[3] != 0 {
                I::over(
                    dst,
                    I::colour([0, 1, 2].map(|i| f32::from(src[i]) / 255.)),
                    f32::from(src[3]) / 255.,
                );
            }
        }
    }
}

fn draw<I: Ink<N>, const N: usize>(
    block: &TextBlock<'_>,
    face: &Face,
    laid: &Laid,
    run: &Run<'_>,
    xforms: &[GlyphXform],
    window: &Window,
) -> Vec<u8> {
    let size = window.size;
    let mut rgba = vec![0u8; (size.0 as usize) * (size.1 as usize) * N];
    for ([x0, y0, x1, y1], radius, colour, alpha) in plate::boxes(block, laid, run, xforms, 1.0) {
        let k = window.scale;
        let x = |v: f32| (f64::from(v) - window.corner.0) * k;
        let y = |v: f32| (f64::from(v) - window.corner.1) * k;
        let mut ring = Contours::new(size);
        plate::ring(
            &mut ring,
            [x(x0), y(y0), x(x1), y(y1)],
            f64::from(radius) * k,
        );
        ring.lay::<I, N>(&mut rgba, colour, alpha);
    }
    let Some(font) = face.font() else {
        return rgba;
    };
    let style = block.style;
    let zoom = window.scale as f32;
    let outlines = font.outline_glyphs();
    let location = LocationRef::new(face.shaper.normalized_coords());
    let mut paths: HashMap<(u32, Option<usize>), Vec<Command>> = HashMap::new();
    let stroke_width = finite(style.stroke_width).max(0.0) * laid.shrink * zoom;
    let bold_width = laid.size * FAUX_BOLD * zoom;
    let mut outline = Stroke::new(stroke_width);
    outline.join(Join::Miter).miter_limit(4.0).scale(false);
    let mut bold = Stroke::new(bold_width);
    bold.join(Join::Round).scale(false);
    let stroked = style.stroke_on && stroke_width > 0.0;
    let reach = if stroked { stroke_width * 2.0 } else { 0.0 };
    let reach = reach.max(bold_width) + 2.0;
    let passes: &[(bool, bool)] = if style.strokes_together {
        &[(true, false), (false, true)]
    } else {
        &[(true, true)]
    };
    let mut pen = Pen {
        rgba: &mut rgba,
        size,
        waiting: Contours::new(size),
        colour: block.fill,
        mirrored: false,
    };
    let place = to_window(window);
    let mut tile = Vec::new();
    let mut scratch = Vec::new();
    let mut shaped: Vec<Command> = Vec::new();
    let mut whole: Vec<u8> = Vec::new();
    for &(lower, upper) in passes {
        let (fill_now, stroke_now) = if style.stroke_over {
            (lower, upper)
        } else {
            (upper, lower)
        };
        for (i, matrix, x) in placements(laid, run, xforms, style.faux_italic) {
            let Some(glyph) = laid.glyphs.get(i) else {
                continue;
            };
            let matrix = place(matrix);
            let art;
            let path = if let Some(face) = &glyph.emoji {
                art = super::emoji::art(face, glyph.glyph);
                let Some(image) = art.as_deref() else {
                    continue;
                };
                match image {
                    super::emoji::Art::Mono(path) => path,
                    _ => {
                        if fill_now && style.fill_on {
                            pen.settle::<I, N>();
                            if N == 4 && x.blur * zoom < 0.5 {
                                image.colour(pen.rgba, size, matrix, x.opacity);
                            } else {
                                draw_emoji::<I, N>(
                                    &mut pen,
                                    image,
                                    matrix,
                                    x.opacity,
                                    x.blur * zoom,
                                    &mut tile,
                                    &mut scratch,
                                );
                            }
                        }
                        continue;
                    }
                }
            } else {
                paths
                    .entry((glyph.glyph, glyph.place))
                    .or_insert_with(|| glyph_path(&outlines, laid, glyph, location))
            };
            let blur = x.blur * zoom;
            let blurred = blur.is_finite() && blur >= 0.5;
            let soft = blurred.then(|| Soft::of(blur));
            let spread = soft.as_ref().map_or(0.0, |s| s.spread as f32);
            let Some(seen) = sees(path, &matrix, reach + spread, size) else {
                continue;
            };
            let fill = tinted(block.fill, &x);
            let mut ink: Vec<(Style<'static>, LinearColour)> = Vec::with_capacity(3);
            if stroked && stroke_now && !style.stroke_over {
                ink.push((outline.into(), style.stroke));
            }
            let see_through = x.opacity < 1.0 || fill.0[3] < 1.0;
            let thick = style.fill_on && fill_now && style.faux_bold && see_through;
            let thick = thick.then_some(ink.len());
            if style.fill_on && fill_now {
                if style.faux_bold {
                    ink.push((bold.into(), fill));
                }
                ink.push((Fill::NonZero.into(), fill));
            }
            if stroked && stroke_now && style.stroke_over {
                ink.push((outline.into(), style.stroke));
            }
            let drawn = |how: Style<'static>, matrix: Transform| {
                let mut out = Vec::new();
                zeno::apply(&path[..], how, Some(matrix), &mut out);
                out
            };
            let mirrored = matrix.xx * matrix.yy - matrix.xy * matrix.yx > 0.0;
            let Some(soft) = soft else {
                for (n, (how, colour)) in ink.into_iter().enumerate() {
                    if thick == Some(n) {
                        pen.settle::<I, N>();
                        let both = [drawn(how, matrix), drawn(Fill::NonZero.into(), matrix)];
                        lay_whole::<I, N>(pen.rgba, size, &mut whole, &both, colour, x.opacity);
                    }
                    if thick.is_some_and(|t| n == t || n == t + 1) {
                        continue;
                    }
                    shaped.clear();
                    zeno::apply(&path[..], how, Some(matrix), &mut shaped);
                    let line = !matches!(how, Style::Fill(_));
                    if line {
                        pen.settle::<I, N>();
                    }
                    pen.fill::<I, N>(&shaped, colour, x.opacity, mirrored);
                    if line {
                        pen.settle::<I, N>();
                    }
                }
                continue;
            };
            pen.settle::<I, N>();
            let far = spread + reach;
            let edge = |v: f32, most: u32| v.clamp(-far, most as f32 + far);
            let from = (
                f64::from(edge(seen[0] - reach, size.0).floor()),
                f64::from(edge(seen[1] - reach, size.1).floor()),
            );
            let across = |to: f32, from: f64, most: u32| {
                ((f64::from(edge(to + reach, most)) - from) / soft.step)
                    .ceil()
                    .max(1.0) as u32
            };
            let small = (
                across(seen[2], from.0, size.0),
                across(seen[3], from.1, size.1),
            );
            let k = (1.0 / soft.step) as f32;
            let matrix = matrix
                .then_translate(-from.0 as f32, -from.1 as f32)
                .then_scale(k, k);
            let mut ink_only = vec![0u8; (small.0 as usize) * (small.1 as usize) * N];
            for (n, (how, colour)) in ink.into_iter().enumerate() {
                shaped.clear();
                let how = narrowed(how, k);
                if thick == Some(n) {
                    let both = [drawn(how, matrix), drawn(Fill::NonZero.into(), matrix)];
                    let mut whole = Vec::new();
                    lay_whole::<I, N>(&mut ink_only, small, &mut whole, &both, colour, x.opacity);
                }
                if thick.is_some_and(|t| n == t || n == t + 1) {
                    continue;
                }
                zeno::apply(&path[..], how, Some(matrix), &mut shaped);
                let mut alone = Contours::new(small);
                collect(&mut alone, &shaped);
                alone.lay::<I, N>(&mut ink_only, colour, x.opacity.clamp(0.0, 1.0));
            }
            let small = (small.0 as usize, small.1 as usize);
            soft.lay::<I, N>(&ink_only, small, from, pen.rgba, size);
        }
    }
    pen.settle::<I, N>();
    rgba
}

pub(crate) struct Drawn<'a> {
    pub(crate) block: &'a TextBlock<'a>,
    pub(crate) xforms: &'a [GlyphXform],
    pub(crate) window: &'a Window,
}

impl Drawn<'_> {
    pub(crate) fn rasterise<I: Ink<N>, const N: usize>(
        &self,
        along: Option<(&MaskPolyline, f32)>,
        fit: Option<[f32; 2]>,
        grow: [u32; 4],
    ) -> Vec<u8> {
        let (block, xforms) = (self.block, self.xforms);
        let face = face_of(block);
        let mut laid = match along {
            Some(_) => lay_at(block, &face, None, false),
            None => lay(block, &face),
        };
        respace(&mut laid, &face, xforms, block);
        let draw = |laid: &Laid, run: &Run<'_>, window: &Window| {
            draw::<I, N>(block, &face, laid, run, xforms, window)
        };
        if let Some((path, offset)) = along {
            let corner = self.window.corner;
            let window = Window {
                corner: (corner.0 - f64::from(grow[0]), corner.1 - f64::from(grow[1])),
                ..*self.window
            };
            let run = Run::Along { path, offset };
            return draw(&laid, &run, &window);
        }
        let margin = if xforms.is_empty() {
            0.0
        } else {
            animator_margin(laid.full)
        };
        let first = laid.lines.first().map_or(0.0, |l| l.baseline);
        let [left, top, _, bottom] = columns::flat(&laid, grow);
        #[allow(clippy::cast_precision_loss)]
        let origin = match fit {
            Some([left, baseline]) => [left, baseline - first],
            None => {
                let [x, y] = laid.origin(margin);
                [x + left as f32, y + top as f32]
            }
        };
        #[allow(clippy::cast_precision_loss)]
        let across = (laid.raster_size(margin).1 + top + bottom) as f32;
        let turn = columns::turn_of(&laid, across);
        draw(&laid, &Run::Straight { origin, turn }, self.window)
    }
}
