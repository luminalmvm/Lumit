use super::geometry::{
    densified, dist, flatten_path, flatten_within, polyline_path, segment_at, transform_path,
    Affine,
};
use super::gradient::{Field, ALONG, ANGLE, RADIAL};
use super::ink::{encoded, shade, Ink, Shade, Steps};
use super::modifier::{self, Lowered, ShapeModifier};
use super::{colour, GradientStop, ShapeItem, Taper, MAX_GRADIENT_STOPS};
use crate::anim::Property;
use crate::mask::BezierPath;
use crate::model::LinearColour;

/// A line the outline's brush runs along, and how wide the brush is at each
/// of its points, 0..1 of the full width. No widths is full width.
pub(super) type Pressed = (Vec<(f64, f64)>, Vec<f64>);

/// The narrowest a taper draws, as a share of the width: a taper to nothing
/// ends in a fine point rather than stopping short of where the line does.
pub(super) const TAPER_TIP: f64 = 1e-3;

impl Taper {
    /// `lines` with the brush's width at each point. Each line is cut finely
    /// enough first that the narrowing reads as a curve.
    pub(super) fn applied(&self, lines: Vec<Vec<(f64, f64)>>, t: f64) -> Vec<Pressed> {
        let share = |p: &Property| p.value_at(t).clamp(0.0, 100.0) / 100.0;
        let (start, end, ease) = (share(&self.start), share(&self.end), share(&self.ease));
        let (mut from, mut to) = (share(&self.start_length), share(&self.end_length));
        if from + to > 1.0 {
            let over = from + to;
            from /= over;
            to /= over;
        }
        let ramp = |x: f64| {
            let x = x.clamp(0.0, 1.0);
            x + (x * x * (3.0 - 2.0 * x) - x) * ease
        };
        let width = |u: f64| {
            let mut w: f64 = 1.0;
            if from > 0.0 && u < from {
                w = w.min(1.0 - start * (1.0 - ramp(u / from)));
            }
            if to > 0.0 && u > 1.0 - to {
                w = w.min(1.0 - end * (1.0 - ramp((1.0 - u) / to)));
            }
            w.max(TAPER_TIP)
        };
        let lengths: Vec<f64> = lines
            .iter()
            .map(|l| l.windows(2).map(|p| dist(p[0], p[1])).sum())
            .collect();
        let whole: f64 = lengths.iter().sum();
        let mut before = 0.0;
        lines
            .into_iter()
            .zip(lengths)
            .map(|(line, length)| {
                let (mut along, span) = if self.scope == 1 {
                    (before, whole)
                } else {
                    (0.0, length)
                };
                before += length;
                if span <= 0.0 || line.is_empty() {
                    return (line, Vec::new());
                }
                let shortest = [from, to]
                    .into_iter()
                    .filter(|&r| r > 0.0)
                    .fold(1.0f64, f64::min);
                let line = densified(&line, (shortest * span / 32.0).max(0.25));
                let mut last = line[0];
                let pressures = line
                    .iter()
                    .map(|&p| {
                        along += dist(last, p);
                        last = p;
                        width(along / span)
                    })
                    .collect();
                (line, pressures)
            })
            .collect()
    }
}

impl ShapeItem {
    /// The gradient this item's fill is drawn with at `t`, placed by `to_box`
    /// (a repeated copy carries its gradient with it) and scaled into the
    /// buffer's pixels — `None` for the flat fill every shape has until
    /// somebody ramps it. With `display` the colours mix as display values,
    /// as a browser mixes them.
    pub(super) fn ramp_at(
        &self,
        t: f64,
        to_box: &Affine,
        s: (f64, f64),
        (display, project): (bool, u32),
    ) -> Option<Ramp> {
        if self.gradient == 0 {
            return None;
        }
        let source = RampSource {
            kind: self.gradient,
            // A fill has no length to run along, so it reads that as linear.
            outline: false,
            from: colour::at(self.fill_shown()?, t),
            to: self
                .gradient_colour
                .as_ref()
                .map_or(crate::model::LinearColour::BLACK, |c| colour::at(c, t)),
            start: [&self.gradient_start_x, &self.gradient_start_y],
            end: [&self.gradient_end_x, &self.gradient_end_y],
            opacity: [&self.gradient_start_opacity, &self.gradient_end_opacity],
            position: [&self.gradient_start_position, &self.gradient_end_position],
            midpoints: self.gradient_midpoints,
            highlight: [&self.gradient_highlight, &self.gradient_highlight_angle],
            stops: &self.gradient_stops,
            display,
            blend: crate::oklab::chosen(self.gradient_mixing, project),
        };
        Some(source.ramp(t, to_box, s.0, s.1))
    }

    /// [`Self::ramp_at`] for the outline: `None` for the flat stroke colour.
    pub(super) fn stroke_ramp_at(
        &self,
        t: f64,
        to_box: &Affine,
        s: (f64, f64),
        (display, project): (bool, u32),
    ) -> Option<Ramp> {
        let g = self.stroke_gradient.as_ref().filter(|g| g.kind != 0)?;
        let source = RampSource {
            kind: g.kind,
            outline: true,
            from: colour::at(self.stroke_shown()?, t),
            to: g
                .colour
                .as_ref()
                .map_or(crate::model::LinearColour::BLACK, |c| colour::at(c, t)),
            start: [&g.start_x, &g.start_y],
            end: [&g.end_x, &g.end_y],
            opacity: [&g.start_opacity, &g.end_opacity],
            position: [&g.start_position, &g.end_position],
            midpoints: g.midpoints,
            highlight: [&g.highlight, &g.highlight_angle],
            stops: &g.stops,
            display,
            blend: crate::oklab::chosen(g.mixing, project),
        };
        Some(source.ramp(t, to_box, s.0, s.1))
    }

    /// The dash pattern at `t` in layer pixels, evened out — empty when the
    /// outline is solid, which is the ordinary case.
    ///
    /// An odd-length list is repeated (the SVG rule): `[10]` is ten on, ten off,
    /// not ten on and nothing said about the rest. A pattern whose lengths are
    /// all zero is no pattern at all.
    pub(super) fn dash_pattern_at(&self, t: f64) -> Vec<f64> {
        let mut pattern: Vec<f64> = self.dashes.iter().map(|p| p.value_at(t).max(0.0)).collect();
        if pattern.iter().all(|&d| d <= 0.0) {
            return Vec::new();
        }
        if !pattern.len().is_multiple_of(2) {
            pattern.extend_from_within(..);
        }
        pattern
    }
}

/// The layer's contents split into the pieces that draw as **one**.
///
/// An item whose [`combine`](ShapeItem::combine) is 0 starts a run of its own;
/// each item after it that names a combine joins the run in front of it, when
/// the entry above it is an item (`Lowered::joins`). The first item of a
/// group always starts a run, whatever it says, because there is nothing
/// before it to join. A layer nobody has combined is therefore one run per
/// item, which is the list this crate has always walked.
pub(super) fn runs(items: &[Lowered]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, art) in items.iter().enumerate() {
        match out.last_mut() {
            Some(run) if art.joins => run.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// The contours a combined run draws at `t`, in the art's own
/// coordinates and before the first item's offset and trim have had them.
///
/// The run is folded left to right — each item is combined with everything
/// combined so far — so three items read as `(A ∪ B) − C`, which is the order
/// they are written in. Every path is **flattened first**: the boolean works on
/// polygons, so a curve is walked into one exactly as a trim walks it.
///
/// Degenerate input is a **no-op** rather than a refusal: a member with fewer
/// than three points has no area to combine, and dropping the whole run over it
/// would make a half-drawn path erase the art it was being joined to.
fn combined_at(run: &[Lowered], t: f64, tolerance: f64) -> Vec<Vec<(f64, f64)>> {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;

    /// A polygon the boolean can be handed: closed, at least a triangle, and
    /// finite. Anything else is nothing to combine with.
    fn polygon(item: &ShapeItem, t: f64, tolerance: f64) -> Option<Vec<[f64; 2]>> {
        let points = flatten_within(&item.path_at(t), tolerance);
        let out: Vec<[f64; 2]> = points
            .iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|&(x, y)| [x, y])
            .collect();
        (out.len() >= 3).then_some(out)
    }

    let Some((first, rest)) = run.split_first() else {
        return Vec::new();
    };
    let Some(subject) = polygon(first.item, t, tolerance) else {
        return Vec::new();
    };
    let mut acc: Vec<Vec<[f64; 2]>> = vec![subject];
    for art in rest {
        let item = art.item;
        let rule = match item.combine {
            1 => OverlayRule::Union,
            2 => OverlayRule::Difference,
            3 => OverlayRule::Intersect,
            4 => OverlayRule::Xor,
            // A reading nobody wrote down draws the art it was going to
            // combine with, which is the answer that shows something.
            _ => continue,
        };
        let Some(clip) = polygon(item, t, tolerance) else {
            continue;
        };
        // **Non-zero**, the rule a shape's fill is drawn by, so a combine reads
        // each path the way the picture already shows it: a pentagram drawn
        // in one stroke has a filled middle before the union and after it.
        let shapes = acc.overlay(&vec![clip], rule, FillRule::NonZero);
        acc = shapes.into_iter().flatten().collect();
        if acc.is_empty() {
            return Vec::new();
        }
    }
    let from = first.item.path_at(t).vertices.first().map(|v| v.pos);
    let curves: Vec<[(f64, f64); 4]> = run
        .iter()
        .flat_map(|art| {
            let path = art.item.path_at(t);
            let n = path.vertices.len();
            (0..n).map(|i| segment_at(&path, i)).collect::<Vec<_>>()
        })
        .collect();
    acc.into_iter()
        .map(|mut c| {
            if let Some(from) = from {
                super::start::start_near(&mut c, [from.0, from.1], &curves);
            }
            let around = c.iter().chain(c.first());
            around.map(|&[x, y]| (x, y)).collect()
        })
        .collect()
}

/// One run of a layer's contents as it is drawn at `t`, before the repeater
/// places it. The picture and an effect walking the outline both start here,
/// so a combine, an offset and a trim mean the same thing to each.
pub(super) struct Art<'a> {
    /// The run's first item, whose paint the whole run takes.
    pub(super) item: &'a ShapeItem,
    pub(super) mods: &'a [&'a ShapeModifier],
    drawn: std::borrow::Cow<'a, BezierPath>,
    /// What a combine, an offset or a trim made of it. `None` is "nothing
    /// has changed it", which draws the bezier itself.
    lines: Option<Vec<Vec<(f64, f64)>>>,
    ring: bool,
    px: Option<f64>,
}

impl<'a> Art<'a> {
    /// The art of `run`, or `None` when none is left to draw: trimmed away
    /// to nothing (the first frame of a write-on), or a combine that left no
    /// art at all.
    pub(super) fn at(
        items: &'a [Lowered<'a>],
        run: std::ops::Range<usize>,
        t: f64,
    ) -> Option<Self> {
        Self::at_within(items, run, t, None)
    }

    pub(super) fn at_within(
        items: &'a [Lowered<'a>],
        run: std::ops::Range<usize>,
        t: f64,
        px: Option<f64>,
    ) -> Option<Self> {
        let members = items.get(run)?;
        let first = members.first()?;
        let (item, mods) = (first.item, first.mods.as_slice());
        let ring = members.len() > 1;
        let drawn = item.path_at(t);
        let tolerance = px.map_or(f64::INFINITY, |px| {
            let most = modifier::copies_at(mods, t)
                .iter()
                .map(|(copy, _)| copy.scale())
                .fold(1.0f64, f64::max);
            0.1 / (px * most)
        });
        let lines: Option<Vec<Vec<(f64, f64)>>> = if ring {
            Some(
                combined_at(members, t, tolerance)
                    .into_iter()
                    .map(|c| modifier::shaped(mods, c, true, &drawn, t))
                    .collect(),
            )
        } else {
            item.trimmed_within(mods, t, tolerance).map(|p| vec![p])
        };
        let lines = match lines {
            Some(lines) => {
                let lines: Vec<_> = lines.into_iter().filter(|p| p.len() >= 2).collect();
                if lines.is_empty() {
                    return None;
                }
                Some(lines)
            }
            None => None,
        };
        Some(Self {
            item,
            mods,
            drawn,
            lines,
            ring,
            px,
        })
    }

    pub(super) fn placed(&self, to_box: &Affine) -> Vec<BezierPath> {
        // A boolean's contours close on themselves; a trimmed piece has two
        // ends whatever the path it was cut from had.
        let closed = self.ring || self.drawn.closed;
        match &self.lines {
            // A trimmed piece or a boolean's contour is a polyline, and a
            // polyline is a bezier whose handles are all zero — one path
            // type, still. Closed so the fill has something to
            // fill: a half-trimmed circle fills as a half circle, exactly
            // as AE draws it.
            Some(lines) => lines
                .iter()
                .map(|points| {
                    polyline_path(
                        &points.iter().map(|&p| to_box.apply(p)).collect::<Vec<_>>(),
                        closed,
                    )
                })
                .collect(),
            None => vec![transform_path(&self.drawn, to_box)],
        }
    }

    /// The lines the outline's brush runs along for one copy's `placed`
    /// paths, cut into their dashes, each with how wide the brush is along
    /// it — empty for the full width all the way, which is every outline
    /// nobody has tapered. `scale` is how much bigger the copy draws, which
    /// its dashes grow with.
    pub(super) fn stroked(&self, placed: &[BezierPath], scale: f64, t: f64) -> Vec<Pressed> {
        self.stroked_from(self.lines(placed), scale, t)
    }

    pub(super) fn stroked_from(
        &self,
        lines: Vec<Vec<(f64, f64)>>,
        scale: f64,
        t: f64,
    ) -> Vec<Pressed> {
        let item = self.item;
        let outlined = item.stroke_shown().is_some() && item.stroke_width.value_at(t) > 0.0;
        // Dashes cut the outline into pieces, each of which is a brush run
        // of its own. A solid outline is one piece, which is the
        // same single run it always was. An item with no outline has no
        // dashes to cut it.
        let pattern: Vec<f64> = if outlined {
            item.dash_pattern_at(t).iter().map(|d| d * scale).collect()
        } else {
            Vec::new()
        };
        // The taper is laid along the whole line before the dashes cut it,
        // so each dash is as wide as the outline is where it falls.
        let lines: Vec<Pressed> = match (&item.taper, outlined) {
            (Some(taper), true) => taper.applied(lines, t),
            _ => lines.into_iter().map(|l| (l, Vec::new())).collect(),
        };
        let ends = item.stroke_ends.as_deref();
        let seamed = ends.is_some_and(|e| !e.is_round());
        let dots = ends.is_none_or(|e| e.cap != super::ends::BUTT);
        lines
            .into_iter()
            .flat_map(|(points, pressures)| {
                if pattern.is_empty() {
                    vec![(points, pressures)]
                } else {
                    let offset = item.dash_offset.value_at(t) * scale;
                    let dashes = dashed(&points, &pressures, &pattern, offset, dots);
                    if seamed {
                        joined_at_start(&points, dashes)
                    } else {
                        dashes
                    }
                }
            })
            .collect()
    }

    /// The lines the outline runs along for one copy's `placed` paths, whole,
    /// before a taper or the dashes have had them.
    pub(super) fn lines(&self, placed: &[BezierPath]) -> Vec<Vec<(f64, f64)>> {
        placed
            .iter()
            .map(|path| match &self.lines {
                Some(_) => path.vertices.iter().map(|v| v.pos).collect(),
                None => match self.px {
                    Some(px) => flatten_within(path, 0.1 / px),
                    None => flatten_path(path),
                },
            })
            .collect()
    }

    /// The item's own vertices where `to_box` places them, sorted by x, while
    /// the outline still runs through them. An offset moves it off them and a
    /// combine cuts it elsewhere, and then there are none to name.
    pub(super) fn own(&self, to_box: &Affine, t: f64) -> Option<Vec<(f64, f64)>> {
        if self.ring || modifier::displaces(self.mods, t) {
            return None;
        }
        let mut own: Vec<(f64, f64)> = self
            .drawn
            .vertices
            .iter()
            .map(|v| to_box.apply(v.pos))
            .collect();
        own.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        Some(own)
    }
}

/// One stroked line as a path for an effect to walk: closed where it comes
/// back to its start, with a vertex at each end and at each of `own`, the
/// item's own vertices. With no `own` to go by a vertex is wherever the line
/// turns. The joints along a straight run are never vertices.
pub(super) fn walked(
    mut points: Vec<(f64, f64)>,
    own: Option<&[(f64, f64)]>,
) -> crate::mask::MaskPolyline {
    points.dedup();
    if points.len() < 2 {
        return crate::mask::MaskPolyline::default();
    }
    let closed = points.len() > 2 && points.first() == points.last();
    let n = points.len() - usize::from(closed);
    let at = |j: usize| points.get(j % n).copied().unwrap_or_default();
    let corners = (0..n)
        .filter(|&i| {
            if !closed && (i == 0 || i + 1 == n) {
                return true;
            }
            let b = at(i);
            match own {
                // Cutting a line moves a point by a rounding error, so near
                // enough is the same place.
                Some(own) => {
                    const NEAR: f64 = 1e-6;
                    let from = own.partition_point(|v| v.0 < b.0 - NEAR);
                    own.iter()
                        .skip(from)
                        .take_while(|v| v.0 <= b.0 + NEAR)
                        .any(|v| (v.1 - b.1).abs() <= NEAR)
                }
                None => {
                    let (a, c) = (at(i + n - 1), at(i + 1));
                    let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
                    // The sine of the turn, with a doubling back counted too.
                    let straight = u.0.hypot(u.1) * v.0.hypot(v.1) * 1e-3;
                    (u.0 * v.1 - u.1 * v.0).abs() > straight || u.0 * v.0 + u.1 * v.1 < 0.0
                }
            }
        })
        .collect();
    let points: Vec<[f32; 2]> = points.iter().map(|p| [p.0 as f32, p.1 as f32]).collect();
    let mut arc = Vec::with_capacity(points.len());
    let mut far = 0.0f32;
    arc.push(far);
    for pair in points.windows(2) {
        if let [a, b] = pair {
            far += (b[0] - a[0]).hypot(b[1] - a[1]);
        }
        arc.push(far);
    }
    crate::mask::MaskPolyline {
        points,
        arc,
        closed,
        corners,
        ..Default::default()
    }
}

/// What a ramp is made of at one instant, borrowed from a fill's numbers or
/// an outline's gradient: the reading, the two ends, the two points that aim
/// it and the stops between.
pub(super) struct RampSource<'a> {
    pub(super) kind: u32,
    /// Drawn on an outline, which alone can be ramped along its own line.
    pub(super) outline: bool,
    pub(super) from: crate::model::LinearColour,
    pub(super) to: crate::model::LinearColour,
    pub(super) start: [&'a Property; 2],
    pub(super) end: [&'a Property; 2],
    pub(super) opacity: [&'a Property; 2],
    pub(super) position: [&'a Property; 2],
    pub(super) midpoints: [f64; 2],
    /// How far off the start point a radial ramp's centre is, per cent, and
    /// at what angle from the axis, degrees.
    pub(super) highlight: [&'a Property; 2],
    pub(super) stops: &'a [GradientStop],
    /// Mix the colours as display values, for a comp that blends in display.
    pub(super) display: bool,
    pub(super) blend: u32,
}

impl RampSource<'_> {
    /// The ramp at `t`, placed by `to_box` and scaled into the buffer's
    /// pixels.
    pub(super) fn ramp(&self, t: f64, to_box: &Affine, sx: f64, sy: f64) -> Ramp {
        let (from, to) = (self.from, self.to);
        let place = |p: [&Property; 2]| {
            let (x, y) = to_box.apply((p[0].value_at(t), p[1].value_at(t)));
            (x * sx, y * sy)
        };
        let (start, end) = (place(self.start), place(self.end));
        let axis = (end.0 - start.0, end.1 - start.1);
        // One epsilon on the squared length, so the linear and the radial
        // reading degenerate at exactly the same point — the Gradient effect's
        // rule, and for the same reason.
        let len2 = (axis.0 * axis.0 + axis.1 * axis.1).max(1e-6);
        // Each end's opacity goes into its colour's alpha, so the table fades
        // as it mixes.
        let faded = |p: &Property| (p.value_at(t).clamp(0.0, 100.0) / 100.0) as f32;
        let from_alpha = from.0[3] * faded(self.opacity[0]);
        let to_alpha = to.0[3] * faded(self.opacity[1]);
        let along = |p: &Property| p.value_at(t) / 100.0;
        let middle = |at: f64| super::gradient::held_middle(at) / 100.0;
        let between = self
            .stops
            .iter()
            .take(MAX_GRADIENT_STOPS)
            .map(|s| (along(&s.position), s))
            .filter(|(at, _)| at.is_finite())
            .map(|(at, stop)| {
                let c = colour::at(&stop.colour, t).0;
                let alpha = c[3] * faded(&stop.opacity);
                (at, ([c[0], c[1], c[2], alpha], middle(stop.midpoint)))
            })
            .collect();
        let ends = [
            (
                along(self.position[0]),
                (
                    [from.0[0], from.0[1], from.0[2], from_alpha],
                    middle(self.midpoints[0]),
                ),
            ),
            (
                along(self.position[1]),
                (
                    [to.0[0], to.0[1], to.0[2], to_alpha],
                    middle(self.midpoints[1]),
                ),
            ),
        ];
        let points: Vec<Placed> = super::gradient::laid(ends, between, false)
            .into_iter()
            .map(|(at, (colour, middle))| (at as f32, colour, middle))
            .collect();
        let lut = kept_table(&points, (self.display, self.blend));
        let shape = match self.kind {
            RADIAL => RampShape::Radial,
            ANGLE => RampShape::Angle,
            ALONG if self.outline => RampShape::Along,
            _ => RampShape::Linear,
        };
        // The highlight sits on a ray from the start point, never quite on
        // the edge, where the ramp would have no inside left.
        let off = (self.highlight[0].value_at(t) / 100.0).clamp(-0.99, 0.99);
        let focal = (shape == RampShape::Radial && off != 0.0).then(|| {
            let radius = len2.sqrt();
            let turn = axis.1.atan2(axis.0) + self.highlight[1].value_at(t).to_radians();
            let f = (turn.cos() * radius * off, turn.sin() * radius * off);
            (f, f.0 * f.0 + f.1 * f.1 - len2)
        });
        Ramp {
            shape,
            focal,
            start,
            axis,
            inv_len2: 1.0 / len2,
            inv_len: 1.0 / len2.sqrt(),
            turn: axis.1.atan2(axis.0),
            lut,
        }
    }
}

type Table = std::sync::Arc<Steps>;
type TableName = (Vec<([u32; 5], u64)>, bool, u32);
type Placed = (f32, Shade, f64);

fn kept_table(points: &[Placed], (display, blend): (bool, u32)) -> Table {
    static KEPT: std::sync::Mutex<Vec<(TableName, Table)>> = std::sync::Mutex::new(Vec::new());
    const MOST: usize = 64;
    let bits = |(at, c, middle): &Placed| {
        let place = [*at, c[0], c[1], c[2], c[3]].map(f32::to_bits);
        (place, middle.to_bits())
    };
    let name = (points.iter().map(bits).collect(), display, blend);
    if let Ok(mut kept) = KEPT.lock() {
        if let Some(i) = kept.iter().position(|(n, _)| *n == name) {
            kept[..=i].rotate_right(1);
            return std::sync::Arc::clone(&kept[0].1);
        }
    }
    let made = Table::new(Steps::new(table(points, display, blend)));
    if let Ok(mut kept) = KEPT.lock() {
        kept.truncate(MOST - 1);
        kept.insert(0, (name, Table::clone(&made)));
    }
    made
}

fn table(points: &[Placed], display: bool, blend: u32) -> Vec<Shade> {
    let mut lut = vec![[0.0f32; 4]; RAMP_STEPS];
    let mut piece = 0;
    for (i, cell) in lut.iter_mut().enumerate() {
        let u = i as f32 / (RAMP_STEPS - 1) as f32;
        // The piece of the ramp this step falls in. Stepping past a stop
        // as soon as it is reached is what makes two at one place an edge.
        while piece + 2 < points.len() && u >= points[piece + 1].0 {
            piece += 1;
        }
        let (a_at, a, middle) = points[piece];
        let (b_at, b, _) = points[piece + 1];
        let span = b_at - a_at;
        let v = if span > 0.0 {
            let v = ((u - a_at) / span).clamp(0.0, 1.0);
            super::gradient::toward(f64::from(v), middle) as f32
        } else {
            1.0
        };
        let [r, g, bl] = crate::oklab::mix([a[0], a[1], a[2]], [b[0], b[1], b[2]], v, blend);
        let mix = crate::model::LinearColour([r, g, bl, a[3] + (b[3] - a[3]) * v]);
        *cell = if display && blend == crate::oklab::RGB {
            let shown = |c: usize| {
                let (from, to) = (encoded(a[c]), encoded(b[c]));
                from + (to - from) * v
            };
            [shown(0), shown(1), shown(2), mix.0[3].clamp(0.0, 1.0)]
        } else {
            shade(mix)
        };
    }
    lut
}

/// A gradient worked out for one drawn copy: the ramp's geometry in the
/// **buffer's** own pixels, and the colours it runs through as a lookup table.
///
/// A table rather than a lerp per pixel because the two ends are scene-linear
/// and the buffer is 8-bit: mixing has to happen in linear and be encoded
/// after, which is a transcendental per pixel done honestly and a table lookup
/// done sensibly. 256 steps is finer than the 8-bit result can show.
pub(super) struct Ramp {
    shape: RampShape,
    /// A radial ramp's centre, off the start point, and its squared distance
    /// from it less the squared radius. `None` is centred.
    focal: Option<((f64, f64), f64)>,
    start: (f64, f64),
    axis: (f64, f64),
    inv_len2: f64,
    inv_len: f64,
    /// The direction of the end point from the start, radians, where an
    /// angle ramp begins.
    turn: f64,
    lut: Table,
}

/// How a pixel finds its place on a ramp.
#[derive(Clone, Copy, PartialEq)]
enum RampShape {
    Linear,
    Radial,
    /// How far round the start point the pixel is, clockwise from the end
    /// point.
    Angle,
    /// How far along the outline's own line the pixel is, which the pixel
    /// alone cannot say: the outline's painter measures it.
    Along,
}

const RAMP_STEPS: usize = 4096;

impl Ramp {
    /// Whether the ramp runs along the outline's line rather than across the
    /// picture.
    pub(super) fn along(&self) -> bool {
        self.shape == RampShape::Along
    }

    fn level(&self) -> bool {
        self.shape == RampShape::Linear && self.axis.0 == 0.0
    }

    /// The colour at a pixel centre, `[r, g, b]` encoded and the alpha 0..1.
    pub(super) fn at(&self, x: f64, y: f64) -> ([f32; 3], f32) {
        self.at_place(self.place(x, y))
    }

    #[inline(always)]
    fn place(&self, x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - self.start.0, y - self.start.1);
        // The Gradient effect's two readings (docs/08 §3.35): linear projects
        // onto the axis, radial measures how far out you are with the end
        // point on the outer edge. Both reciprocals were floored against one
        // epsilon when the ramp was built, so a zero-length axis is one flat
        // colour rather than a division by zero (docs/14 §4).
        match self.shape {
            RampShape::Radial => match self.focal {
                None => (dx * dx + dy * dy).sqrt() * self.inv_len,
                // How far the pixel is from the centre, as a share of the way
                // from the centre through it to the outer edge.
                Some((f, c)) => {
                    let (ex, ey) = (dx - f.0, dy - f.1);
                    let (a, b) = (ex * ex + ey * ey, f.0 * ex + f.1 * ey);
                    let reach = (b * b - a * c).sqrt() - b;
                    if reach > 0.0 {
                        a / reach
                    } else {
                        0.0
                    }
                }
            },
            // y grows downwards, so a growing angle turns clockwise.
            RampShape::Angle => {
                ((dy.atan2(dx) - self.turn) / std::f64::consts::TAU).rem_euclid(1.0)
            }
            _ => (dx * self.axis.0 + dy * self.axis.1) * self.inv_len2,
        }
    }

    #[inline(always)]
    fn steps(&self, x: usize, y: f64) -> [usize; AT_ONCE] {
        let (start, dy) = (self.start.0, y - self.start.1);
        match (self.shape, self.focal) {
            (RampShape::Radial, None) => {
                let down = dy * dy;
                stepped(x, |x| {
                    let dx = x - start;
                    (dx * dx + down).sqrt() * self.inv_len
                })
            }
            (RampShape::Linear, _) => {
                let down = dy * self.axis.1;
                stepped(x, |x| ((x - start) * self.axis.0 + down) * self.inv_len2)
            }
            _ => stepped(x, |x| self.place(x, y)),
        }
    }

    /// The colour `u` of the way along the ramp, 0..1.
    pub(super) fn at_place(&self, u: f64) -> ([f32; 3], f32) {
        let c = self.lut.shades[step(u)];
        ([c[0], c[1], c[2]], c[3])
    }
}

#[inline(always)]
fn step(u: f64) -> usize {
    let u = u.clamp(0.0, 1.0) * (RAMP_STEPS - 1) as f64;
    let whole = u as i64;
    (whole + i64::from(u - whole as f64 >= 0.5)) as usize
}

#[inline(always)]
fn stepped(x: usize, place: impl Fn(f64) -> f64) -> [usize; AT_ONCE] {
    let mut steps = [0; AT_ONCE];
    for (i, s) in steps.iter_mut().enumerate() {
        *s = step(place((x + i) as f64 + 0.5));
    }
    steps
}

const AT_ONCE: usize = 16;

pub(super) fn painter<'a, I: Ink<N> + 'a, const N: usize>(
    colour: LinearColour,
    ramp: Option<&'a Ramp>,
    field: Option<&'a Field>,
    opacity: f32,
) -> impl Fn(&mut [u8], usize, usize, &[u8]) + Sync + 'a {
    let [r, g, b, alpha] = shade(colour);
    let flat = I::colour([r, g, b]);
    let alpha = alpha * opacity;
    let mut whole = [0u8; N];
    I::over(&mut whole, flat, 1.0);
    let plain = ramp.filter(|r| r.lut.opaque && field.is_none() && opacity >= 1.0);
    let some = move |dst: &mut [u8], y: usize, x: usize, row: &[u8]| {
        let pixels = dst.chunks_exact_mut(N).zip(row);
        if let Some(ramp) = ramp {
            for (i, (px, &c)) in pixels.enumerate() {
                if c != 0 {
                    let (colour, alpha) = match field {
                        Some(field) => ramp.at_place(field.place(x + i, y)),
                        None => ramp.at((x + i) as f64 + 0.5, y as f64 + 0.5),
                    };
                    I::over(
                        px,
                        I::colour(colour),
                        f32::from(c) / 255.0 * opacity * alpha,
                    );
                }
            }
        } else {
            for (px, &c) in pixels {
                if c == 255 && alpha >= 1.0 {
                    px.copy_from_slice(&whole);
                } else if c != 0 {
                    I::over(px, flat, f32::from(c) / 255.0 * alpha);
                }
            }
        }
    };
    move |dst: &mut [u8], y: usize, x: usize, row: &[u8]| {
        let level = plain
            .filter(|r| row.len() >= AT_ONCE && r.level())
            .map(|r| {
                let place = r.place(x as f64 + 0.5, y as f64 + 0.5);
                I::solid(&r.lut)[step(place)]
            });
        let same = level.or((ramp.is_none() && alpha >= 1.0).then_some(whole));
        let parts = dst.chunks_mut(AT_ONCE * N).zip(row.chunks(AT_ONCE));
        for (i, (dst, row)) in parts.enumerate() {
            let x = x + i * AT_ONCE;
            let covered = row
                .first_chunk::<AT_ONCE>()
                .map(|r| u128::from_ne_bytes(*r));
            match (covered, same, plain) {
                (Some(0), ..) => {}
                (Some(u128::MAX), Some(same), _) => {
                    for px in dst.chunks_exact_mut(N) {
                        px.copy_from_slice(&same);
                    }
                }
                (Some(u128::MAX), None, Some(ramp)) => {
                    let solid = I::solid(&ramp.lut);
                    let steps = ramp.steps(x, y as f64 + 0.5);
                    for (px, step) in dst.chunks_exact_mut(N).zip(steps) {
                        px.copy_from_slice(&solid[step]);
                    }
                }
                _ => some(dst, y, x, row),
            }
        }
    }
}

fn joined_at_start(points: &[(f64, f64)], mut dashes: Vec<Pressed>) -> Vec<Pressed> {
    let near = |a: Option<&(f64, f64)>, b: Option<&(f64, f64)>| match (a, b) {
        (Some(a), Some(b)) => dist(*a, *b) <= 1e-9,
        _ => false,
    };
    let ring = points.len() > 2 && near(points.first(), points.last());
    let from_start = near(dashes.first().and_then(|d| d.0.first()), points.first());
    let to_end = near(dashes.last().and_then(|d| d.0.last()), points.last());
    if !(ring && from_start && to_end && dashes.len() > 1) {
        return dashes;
    }
    let (head, head_pressures) = dashes.remove(0);
    if let Some((tail, tail_pressures)) = dashes.last_mut() {
        tail.extend(head.into_iter().skip(1));
        tail_pressures.extend(head_pressures.into_iter().skip(1));
    }
    dashes
}

/// The most pieces one dashed outline is cut into.
///
/// A pattern fine enough to need more than this is, at any size a stroke is
/// drawn at, a solid line to the eye — and cutting it into a hundred thousand
/// pieces would cost a frame to draw something indistinguishable from one
/// piece. Past the ceiling the outline is drawn **solid** rather than truncated,
/// because a stroke that stopped half way along would be a visible wrong answer
/// where a solid one is an invisible one.
const MAX_DASHES: usize = 4096;

const DOT: f64 = 1e-3;

/// `points` cut into its dashes: the "on" pieces of `pattern` (dash, gap, dash,
/// gap, in the polyline's own units), started `offset` along the path.
///
/// The cutting is the length-measured cut a trim makes. `pressures` is cut with
/// the points, so a dash keeps the width the line had where it falls. With
/// `dots` a dash of no length still draws its caps.
pub(super) fn dashed(
    points: &[(f64, f64)],
    pressures: &[f64],
    pattern: &[f64],
    offset: f64,
    dots: bool,
) -> Vec<Pressed> {
    let whole = || vec![(points.to_vec(), pressures.to_vec())];
    let cycle: f64 = pattern.iter().sum();
    if pattern.is_empty() || cycle <= 0.0 || points.len() < 2 {
        return whole();
    }
    let total: f64 = points
        .windows(2)
        .map(|p| ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt())
        .sum();
    if total <= 0.0 || (total / cycle) * pattern.len() as f64 > MAX_DASHES as f64 {
        return whole();
    }

    let mut out = Vec::new();
    // Start inside the cycle *before* the path, so the first dash can be part
    // way through when the offset says so.
    let mut at = -offset.rem_euclid(cycle);
    let mut i = 0usize;
    while at < total {
        let length = pattern[i % pattern.len()];
        let end = at + length;
        let to = if dots { end.max(at + DOT) } else { end };
        if i.is_multiple_of(2) && to > at && to > 0.0 {
            let piece = crate::paint::trimmed_with(
                points,
                pressures,
                at.max(0.0) / total * 100.0,
                to.min(total) / total * 100.0,
            );
            if piece.0.len() >= 2 {
                out.push(piece);
            }
        }
        at = end;
        i += 1;
    }
    out
}
