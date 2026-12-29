//! Shape layers: vector art as a layer's own picture, and the rasteriser that
//! draws one.
//!
//! # In plain terms
//!
//! A **mask** is a path drawn *on* another layer, deciding which of its pixels
//! show. A **shape layer** is a path that **is** the picture: a rectangle, an
//! ellipse, a drawn path, filled, outlined, and made of numbers rather than
//! pixels, so it stays crisp at any size. After Effects makes one whenever you
//! drag a shape tool with nothing selected, and this is the layer kind that lets
//! Lumit do the same.
//!
//! **The path type is the mask's.** One `BezierPath` in the document, one set of
//! maths, one vertex type crossing the bridge.
//!
//! **The layer's own size is the art's bounding box**, and it changes as the art
//! is edited, so anything caching "how big is this layer" has to follow the
//! document's revision.
//!
//! **The contents is a list of entries** ([`modifier::ShapeEntry`]): pieces of
//! art, the modifiers that act on the art above them, and groups of either,
//! the way After Effects lays a shape layer out. An item carries its path and
//! its paint; the trim, the offset, the repeater, the twist, the deform and
//! the smooth are entries of their own, and so stack and reorder. The
//! **combine** stays on the item: it says how this item's path joins the item
//! above it, and the run that makes is drawn once with the first item's paint.
//! Files from before the entries read as they did; `modifier` says how.
//!
//! **What is deliberately not here.** Wiggle paths, and a mitre clipped at its
//! limit rather than bevelled (SVG's `miter-clip`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::anim::Property;
use crate::mask::BezierPath;
use crate::model::LinearColour;

pub(crate) mod animation;
pub mod surface;
use geometry::{box_of, control_points, flatten_fine_within, flatten_within, Affine};
use modifier::{ShapeEntry, ShapeModifier};
use raster::{runs, walked, Art};

/// One piece of vector art: a path, and how it is painted.
///
/// What is done to the path, the trim and the repeater and the rest, is an
/// entry after it in the contents ([`modifier::ShapeModifier`]), not a field
/// here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeItem {
    pub id: Uuid,
    pub name: String,
    pub path: BezierPath,
    /// The colour inside the path, a property per channel so it keys. `None`
    /// draws no fill, which is how an outline-only shape is made.
    #[serde(default, with = "colour::keyed")]
    pub fill: Option<[Property; 4]>,
    /// The colour of the outline, and how wide it is in layer pixels. `None`
    /// draws no stroke.
    #[serde(default, with = "colour::keyed")]
    pub stroke: Option<[Property; 4]>,
    #[serde(default = "Property::zero", with = "crate::mask::still_or_keyed")]
    pub stroke_width: Property,
    /// 0..100, like every other opacity in the document.
    #[serde(default = "crate::paint::full", with = "crate::mask::still_or_keyed")]
    pub opacity: Property,
    /// **Dashes**: the outline's dash and gap lengths in layer pixels,
    /// alternating — dash, gap, dash, gap — and `dash_offset` is how far along
    /// the path the pattern starts, in the same pixels.
    ///
    /// Empty is a **solid** outline, which is what every stroke was before there
    /// were dashes, and is absent from the file. An odd-length list repeats
    /// itself to make an even one, which is the SVG rule and the only reading
    /// that does not leave a dash with no gap after it.
    #[serde(
        default,
        with = "crate::mask::still_or_keyed_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub dashes: Vec<Property>,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub dash_offset: Property,
    /// **A gradient fill**: 0 draws the flat [`fill`](Self::fill), 1
    /// ramps from it **linearly** to [`gradient_colour`](Self::gradient_colour),
    /// 2 ramps **radially**, `gradient_colour` sitting on the outer edge, and
    /// 4 sweeps it round the start point ([`gradient::ANGLE`]).
    ///
    /// A choice rather than a `Property`: what a ramp *is* does not tween, and
    /// a number between linear and radial would have to mean something. The
    /// two ends are colours like the fill beside them, and the two points that
    /// aim the ramp are `Property` and animate.
    #[serde(default, skip_serializing_if = "is_flat")]
    pub gradient: u32,
    /// The colour at the far end of the ramp, each channel keyable. `None` is
    /// black, which is where a gradient nobody has picked a second colour for
    /// starts.
    #[serde(
        default,
        with = "colour::keyed",
        skip_serializing_if = "Option::is_none"
    )]
    pub gradient_colour: Option<[Property; 4]>,
    /// Where the ramp starts and ends, in **layer pixels** — the art's own
    /// coordinates, the same ones its vertices are in. Linear projects onto
    /// the line between them; radial measures out from the start, the end
    /// sitting on the outer edge.
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_start_x: Property,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_start_y: Property,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_end_x: Property,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_end_y: Property,
    /// How opaque each end of the ramp is, per cent, with everything between
    /// fading evenly from one to the other. Colour and opacity ramp separately
    /// as After Effects does, so a red fading into a clear blue is a half-clear
    /// purple half way along.
    #[serde(
        default = "crate::paint::full",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_full"
    )]
    pub gradient_start_opacity: Property,
    #[serde(
        default = "crate::paint::full",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_full"
    )]
    pub gradient_end_opacity: Property,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_start_position: Property,
    #[serde(
        default = "crate::paint::full",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_full"
    )]
    pub gradient_end_position: Property,
    #[serde(
        default = "gradient::middles",
        skip_serializing_if = "gradient::are_middles"
    )]
    pub gradient_midpoints: [f64; 2],
    /// **A radial ramp's highlight**: how far its bright centre sits from
    /// the start point, per cent of the radius from -100 to 100, and at what
    /// angle from the line to the end point, degrees clockwise. 0 is centred.
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_highlight: Property,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub gradient_highlight_angle: Property,
    /// The colours the ramp passes through between its two ends, in any
    /// order, as a stop that animates can pass another. Empty is the plain
    /// two-colour ramp, and is absent from the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gradient_stops: Vec<GradientStop>,
    #[serde(default = "rgb", skip_serializing_if = "is_rgb")]
    pub gradient_mixing: u32,
    /// **A gradient outline**: the stroke's colour ramping to others across
    /// the art or along the line. `None` is the flat
    /// [`stroke`](Self::stroke) colour, and is absent from the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_gradient: Option<gradient::StrokeGradient>,
    /// **A morphing path**: the shapes this item's path is keyed to,
    /// in the layer's own time. Empty is the still [`path`](Self::path) above,
    /// which is what every shape is until somebody keys its shape, and is
    /// absent from the file.
    ///
    /// The same [`PathKeyframe`] a mask's shape keys with, and the same
    /// interpolation beneath it: two keys with the same number of points run
    /// point for point, and unequal ones have the sparser path **resampled**
    /// first — cut into as many pieces as the denser one has, by splitting its
    /// own curve, so nothing about the shape moves in the process.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_keys: Vec<crate::mask::PathKeyframe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_expression: Option<String>,
    /// **A boolean combine**: how this item joins the item **before**
    /// it in the layer's list — 0 draws it on its own, 1 unions the two, 2
    /// subtracts this one from that one, 3 keeps only what both cover and 4
    /// keeps only what one of them covers.
    ///
    /// A run of items joined this way is drawn **once**, with the paint and the
    /// modifiers of the *first* item in it: the ones after it lend their path
    /// and nothing else. A combine on the very first item of the list has
    /// nothing before it to join and draws on its own.
    #[serde(default, skip_serializing_if = "is_flat")]
    pub combine: u32,
    /// **Stroke taper**: the outline thinning towards its ends. `None` is
    /// the full width all the way along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper: Option<Taper>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_ends: Option<Box<ends::StrokeEnds>>,
    #[serde(default, skip_serializing_if = "is_shown")]
    pub keep_width: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen: Option<pen::Pen>,
    /// **A parametric shape**: the rectangle, ellipse, polygon or star this
    /// item's path is made from at every frame, so its size and corners key.
    /// `None` is a drawn path. While it is set, [`path`](Self::path) holds the
    /// shape at the head of the layer for a Lumit that reads no primitive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primitive: Option<primitive::ShapePrimitive>,
    /// **Switched off** by its eye in the Timeline: the item is not drawn,
    /// and its paint and modifiers wait, unchanged, for the eye to come back.
    #[serde(default, skip_serializing_if = "is_shown")]
    pub hidden: bool,
    /// The fill's and the outline's own eyes: each paint is left out of the
    /// picture while its colour and the rest stay as they were.
    #[serde(default, skip_serializing_if = "is_shown")]
    pub fill_hidden: bool,
    #[serde(default, skip_serializing_if = "is_shown")]
    pub stroke_hidden: bool,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// A stroke taper: the outline narrowing towards its two ends like a brush
/// stroke.
///
/// `start` and `end` are how much of the width is gone at each end, per
/// cent, and `start_length` and `end_length` how far along the line, per cent
/// of it, the narrowing runs. The two lengths are shrunk together when they
/// add up to more than the line, so the ends never cross. `ease` rounds the
/// narrowing from a straight ramp, per cent. `scope` 0 tapers each line on
/// its own; 1 runs one taper along all of them in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Taper {
    #[serde(default = "crate::paint::full", with = "crate::mask::still_or_keyed")]
    pub start: Property,
    #[serde(default = "crate::paint::full", with = "crate::mask::still_or_keyed")]
    pub end: Property,
    #[serde(default = "half", with = "crate::mask::still_or_keyed")]
    pub start_length: Property,
    #[serde(default = "half", with = "crate::mask::still_or_keyed")]
    pub end_length: Property,
    #[serde(default = "Property::zero", with = "crate::mask::still_or_keyed")]
    pub ease: Property,
    #[serde(default, skip_serializing_if = "is_flat")]
    pub scope: u32,
}

fn half() -> Property {
    Property::fixed(50.0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    /// How far along the ramp it sits, per cent. Two stops at one place make
    /// a hard edge.
    #[serde(with = "crate::mask::still_or_keyed")]
    pub position: Property,
    /// Each channel keyable, as the fill's.
    #[serde(with = "colour::channels")]
    pub colour: [Property; 4],
    /// 0..100, like the two ends.
    #[serde(default = "crate::paint::full", with = "crate::mask::still_or_keyed")]
    pub opacity: Property,
    #[serde(
        default = "gradient::middle",
        skip_serializing_if = "gradient::is_middle"
    )]
    pub midpoint: f64,
}

/// The most stops a gradient carries between its two ends. Past what a ramp
/// needs, and it keeps a wild number out of the document.
pub const MAX_GRADIENT_STOPS: usize = 16;

pub(super) fn rgb() -> u32 {
    crate::oklab::CHOSEN_RGB
}

pub(super) fn is_rgb(choice: &u32) -> bool {
    *choice == crate::oklab::CHOSEN_RGB
}

/// True for the zeroth reading of a choice — a flat fill, an item combined with
/// nothing — and so nothing written to the file.
pub(super) fn is_flat(kind: &u32) -> bool {
    *kind == 0
}

/// True for an eye that is on, which is how everything starts and so is not
/// written to the file.
pub(super) fn is_shown(hidden: &bool) -> bool {
    !*hidden
}

impl ShapeItem {
    pub fn filled(name: impl Into<String>, path: BezierPath, fill: LinearColour) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            path,
            fill: Some(colour::still(fill)),
            stroke: None,
            stroke_width: Property::zero(),
            opacity: crate::paint::full(),
            dashes: Vec::new(),
            dash_offset: Property::zero(),
            gradient: 0,
            gradient_colour: None,
            gradient_start_x: Property::zero(),
            gradient_start_y: Property::zero(),
            gradient_end_x: Property::zero(),
            gradient_end_y: Property::zero(),
            gradient_start_opacity: crate::paint::full(),
            gradient_end_opacity: crate::paint::full(),
            gradient_start_position: Property::zero(),
            gradient_end_position: crate::paint::full(),
            gradient_midpoints: gradient::middles(),
            gradient_highlight: Property::zero(),
            gradient_highlight_angle: Property::zero(),
            gradient_stops: Vec::new(),
            gradient_mixing: crate::oklab::CHOSEN_RGB,
            stroke_gradient: None,
            path_keys: Vec::new(),
            path_expression: None,
            combine: 0,
            taper: None,
            stroke_ends: None,
            keep_width: false,
            pen: None,
            primitive: None,
            hidden: false,
            fill_hidden: false,
            stroke_hidden: false,
            extra: serde_json::Map::new(),
        }
    }

    fn has_keyed_colour(&self, project: u32) -> bool {
        let ramp = self
            .stroke_gradient
            .iter()
            .flat_map(|g| g.colour.iter().chain(g.stops.iter().map(|s| &s.colour)));
        self.fill
            .iter()
            .chain(&self.stroke)
            .chain(&self.gradient_colour)
            .chain(self.gradient_stops.iter().map(|s| &s.colour))
            .chain(ramp)
            .any(|c| {
                colour::is_animated(c)
                    && crate::oklab::keyed_mixing(c).unwrap_or(project) != crate::oklab::RGB
            })
    }

    fn colours_mut(&mut self) -> impl Iterator<Item = &mut [Property; 4]> {
        let ramps = self.stroke_gradient.iter_mut().flat_map(|g| {
            g.colour
                .iter_mut()
                .chain(g.stops.iter_mut().map(|s| &mut s.colour))
        });
        self.fill
            .iter_mut()
            .chain(&mut self.stroke)
            .chain(&mut self.gradient_colour)
            .chain(self.gradient_stops.iter_mut().map(|s| &mut s.colour))
            .chain(ramps)
    }

    pub fn fill_shown(&self) -> Option<&[Property; 4]> {
        self.fill.as_ref().filter(|_| !self.fill_hidden)
    }

    pub fn stroke_shown(&self) -> Option<&[Property; 4]> {
        self.stroke.as_ref().filter(|_| !self.stroke_hidden)
    }

    /// The shape this item has at `t` — its still [`path`](Self::path) where
    /// nothing has keyed it, and the blend of the two keys either side where
    /// something has.
    ///
    /// `t` is the **layer's** clock, the one every other number on the item is
    /// read on.
    pub fn path_at(&self, t: f64) -> std::borrow::Cow<'_, BezierPath> {
        match &self.primitive {
            Some(p) => std::borrow::Cow::Owned(p.path_at(t)),
            None => crate::mask::path_at(&self.path_keys, &self.path, t),
        }
    }

    pub fn path_is_animated(&self) -> bool {
        match &self.primitive {
            Some(p) => p.is_animated(),
            None => !self.path_keys.is_empty(),
        }
    }

    /// The item's art at `t` as a polyline, once `mods` have had it: `None`
    /// when none of them changes the path (draw the bezier instead), and
    /// `Some(empty)` when a trim leaves nothing at all.
    ///
    /// The check matters: an unmodified shape is rasterised from its
    /// **bezier** rather than from a polyline of it. Flattening is exact
    /// enough to stroke with and not exact enough to make the identity case
    /// draw different pixels than it did before there were modifiers.
    pub(super) fn trimmed_within(
        &self,
        mods: &[&ShapeModifier],
        t: f64,
        tolerance: f64,
    ) -> Option<Vec<(f64, f64)>> {
        if !modifier::moves(mods, t) {
            return None;
        }
        let path = self.path_at(t);
        // A path about to be bent is walked finely, so its curves are still
        // curves once they have moved.
        let points = if modifier::reshapes(mods, t) {
            flatten_fine_within(&path, tolerance)
        } else {
            flatten_within(&path, tolerance)
        };
        if points.len() < 2 {
            return None;
        }
        Some(modifier::shaped(mods, points, path.closed, &path, t))
    }

    /// The item's bounding box in layer coordinates at `t`, with `mods`
    /// acting on it: its outline and its repeated copies included, or `None`
    /// when its path has no vertices.
    ///
    /// The **control points** bound the curve rather than the curve itself: a
    /// cubic never leaves its own control hull, so this is correct and never
    /// too small. It can be a little generous on a strongly curved path, which
    /// costs a few transparent pixels and no correctness.
    ///
    /// `t` is here because the **repeater** puts art where the path is not, and
    /// where it puts it can be keyed. A trim needs no clock, it only ever
    /// takes art away, and the box stays the untrimmed one for the reason a
    /// paint stroke's bounds give.
    pub fn bounds(&self, mods: &[&ShapeModifier], t: f64) -> Option<(f64, f64, f64, f64)> {
        let path = self.path_at(t);
        let own = box_of(control_points(&path))?;
        let ((x0, y0, x1, y1), margin) = modifier::grown(mods, own, &path, t);
        // Half the stroke, more at a mitre or a square end, sits outside the
        // path, so the box has to hold it. Inflating **before** the copies are
        // placed is what makes a scaled copy's outline fit too: the copy's
        // transform grows the margin with the art.
        let half = self.half_stroke(t);
        Self::copied(mods, t, (x0, y0, x1, y1), half + margin)
    }

    fn half_stroke(&self, t: f64) -> f64 {
        if self.stroke_shown().is_none() {
            return 0.0;
        }
        let reach = self.stroke_ends.as_deref().map_or(1.0, |e| e.reach(t));
        let stretch = self.pen.map_or(1.0, |pen| pen.reach());
        self.stroke_width.value_at(t).max(0.0) / 2.0 * reach * stretch
    }

    fn shows(&self, t: f64) -> bool {
        let inked = |colour: Option<&[Property; 4]>, gradient: bool| {
            colour.is_some_and(|c| gradient || c[3].value_at(t) > 0.0)
        };
        let filled = inked(self.fill_shown(), self.gradient != 0);
        let stroked = self.stroke_width.value_at(t) > 0.0
            && inked(self.stroke_shown(), self.stroke_gradient.is_some());
        self.opacity.value_at(t) > 0.0 && (filled || stroked)
    }

    fn drawn_bounds(&self, mods: &[&ShapeModifier], t: f64) -> Option<(f64, f64, f64, f64)> {
        const NEAR: f64 = 0.25;
        match self.trimmed_within(mods, t, NEAR) {
            Some(points) if points.len() < 2 => None,
            Some(points) => {
                let around = box_of(points.into_iter())?;
                Self::copied(mods, t, around, self.half_stroke(t) + NEAR)
            }
            None => self.bounds(mods, t),
        }
    }

    fn copied(
        mods: &[&ShapeModifier],
        t: f64,
        (x0, y0, x1, y1): (f64, f64, f64, f64),
        half: f64,
    ) -> Option<(f64, f64, f64, f64)> {
        let (x0, y0, x1, y1) = (x0 - half, y0 - half, x1 + half, y1 + half);

        // Every copy's box, unioned. One copy and the identity, every shape
        // nobody has repeated, hands back exactly the box above.
        let mut whole: Option<(f64, f64, f64, f64)> = None;
        for (m, _) in modifier::copies_at(mods, t) {
            for corner in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                let (x, y) = m.apply(corner);
                whole = Some(match whole {
                    None => (x, y, x, y),
                    Some(b) => (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)),
                });
            }
        }
        whole
    }
}

/// The bounding box of a whole layer's worth of art at `t`, or `None` when
/// there is no art in it: the layer's **natural size**.
///
/// This is the number the wireframe, hit-testing and the transform all read, and
/// it moves when the art is edited: a shape layer is the first kind whose size
/// is not fixed by its source. It can also move as the art is *played*,
/// because a keyed repeater puts copies somewhere new each frame.
///
/// **A combined run is still measured member by member**, each with the
/// modifiers the run is drawn through. Every boolean of two shapes lies
/// inside the union of the two, so the box already holds it; working the
/// combine out again here would cost the boolean a second time each frame to
/// shave transparent pixels off the edge of a layer. A subtract or an
/// intersect therefore leaves the layer bigger than its picture, which is the
/// same generosity bounding a curve by its control points already allows.
pub fn contents_bounds(contents: &[ShapeEntry], t: f64) -> Option<(f64, f64, f64, f64)> {
    let mut out: Option<(f64, f64, f64, f64)> = None;
    for art in modifier::lowered(contents) {
        let Some(b) = art.item.bounds(&art.mods, t) else {
            continue;
        };
        out = Some(match out {
            None => b,
            Some(a) => (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)),
        });
    }
    out
}

#[must_use]
pub fn drawn_bounds(contents: &[ShapeEntry], t: f64) -> Option<(f64, f64, f64, f64)> {
    let contents = morph::resolved(contents, t);
    let items = modifier::lowered(&contents);
    let mut boxes = Vec::new();
    for run in raster::runs(&items) {
        let members = items.get(run).unwrap_or_default();
        match members {
            [head, ..] if !head.item.shows(t) => {}
            [one] => boxes.extend(one.item.drawn_bounds(&one.mods, t)),
            [head, ..] => {
                let most = modifier::copies_at(&head.mods, t)
                    .iter()
                    .fold(1.0f64, |most, (copy, _)| most.max(copy.scale()));
                let edge = head.item.half_stroke(t) * most;
                let each = members.iter().filter_map(|m| m.item.bounds(&m.mods, t));
                boxes.extend(each.map(|b| (b.0 - edge, b.1 - edge, b.2 + edge, b.3 + edge)));
            }
            [] => {}
        }
    }
    boxes
        .into_iter()
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// How far an edit from `before` to `after` moves the corner of the art's
/// box at the head of the layer, px. A shape layer's own pixels start at that
/// corner, so this is how far the art moved inside them. (0, 0) when either
/// side draws nothing, as there is no corner to follow.
#[must_use]
pub fn corner_shift(before: &[ShapeEntry], after: &[ShapeEntry]) -> (f64, f64) {
    match (contents_bounds(before, 0.0), contents_bounds(after, 0.0)) {
        (Some((x0, y0, _, _)), Some((x1, y1, _, _))) => (x1 - x0, y1 - y0),
        _ => (0.0, 0.0),
    }
}

/// `masks` moved back by `shift`, every key with them, so they stay on art
/// whose box corner moved by `shift`. `None` when nothing moves.
#[must_use]
pub fn masks_on_art(
    masks: &[crate::mask::Mask],
    shift: (f64, f64),
) -> Option<Vec<crate::mask::Mask>> {
    if masks.is_empty() || shift == (0.0, 0.0) {
        return None;
    }
    let mut out = masks.to_vec();
    for mask in &mut out {
        let keyed = mask.path_keys.iter_mut().map(|key| &mut key.path);
        for path in std::iter::once(&mut mask.path).chain(keyed) {
            path_on_art(path, shift);
        }
    }
    Some(out)
}

#[must_use]
pub fn paint_on_art(
    paint: &[crate::paint::PaintStroke],
    shift: (f64, f64),
) -> Option<Vec<crate::paint::PaintStroke>> {
    if paint.is_empty() || shift == (0.0, 0.0) {
        return None;
    }
    let mut out = paint.to_vec();
    for point in out.iter_mut().flat_map(|stroke| &mut stroke.points) {
        point.0 -= shift.0;
        point.1 -= shift.1;
    }
    Some(out)
}

#[must_use]
pub fn puppet_on_art(
    puppet: Option<&crate::puppet::PuppetBlock>,
    shift: (f64, f64),
) -> Option<crate::puppet::PuppetBlock> {
    let mut out = puppet.filter(|_| shift != (0.0, 0.0))?.clone();
    for pin in &mut out.pins {
        for (axis, by) in [(&mut pin.x, shift.0), (&mut pin.y, shift.1)] {
            if let Some(shifted) = crate::anim::remapped(&axis.animation, 1.0, -by) {
                axis.animation = shifted;
            }
        }
        if let Some(rest) = &mut pin.rest {
            rest[0] -= shift.0;
            rest[1] -= shift.1;
        }
    }
    Some(out)
}

pub fn path_on_art(path: &mut crate::mask::BezierPath, shift: (f64, f64)) {
    for vertex in &mut path.vertices {
        vertex.pos.0 -= shift.0;
        vertex.pos.1 -= shift.1;
    }
}

#[must_use]
pub fn static_json(
    contents: &[ShapeEntry],
    context: &std::sync::Arc<crate::expression::ExpressionContext>,
) -> Option<std::sync::Arc<Vec<u8>>> {
    use std::sync::{Arc, LazyLock, Mutex, Weak};

    #[derive(Default)]
    struct Entries {
        doc: Weak<crate::model::Document>,
        art: std::collections::HashMap<(usize, usize), Option<Arc<Vec<u8>>>>,
        bytes: usize,
    }
    static CACHE: LazyLock<Mutex<Entries>> = LazyLock::new(Mutex::default);
    let doc = &context.document;
    let key = (contents.as_ptr() as usize, contents.len());
    {
        let cache = CACHE.lock().ok()?;
        if std::ptr::eq(cache.doc.as_ptr(), Arc::as_ptr(doc)) {
            if let Some(hit) = cache.art.get(&key) {
                return hit.clone();
            }
        }
    }

    let id = context.layer?;
    let layer = doc
        .comp(context.comp?)?
        .layers
        .iter()
        .find(|l| l.id == id)?;
    let crate::model::LayerKind::Shape { contents: original } = &layer.kind else {
        return None;
    };
    if !std::ptr::eq(original.as_slice(), contents) {
        return None;
    }
    let moving = modifier::items(contents).iter().any(|item| {
        item.path_is_animated()
            || item.path_expression.is_some()
            || item.keep_width
            || item.has_keyed_colour(doc.colour_mixing)
    });
    let json = if moving {
        None
    } else {
        let text = serde_json::to_string(contents).ok()?;
        (!text.contains("\"animation\":")).then(|| Arc::new(text.into_bytes()))
    };

    let mut cache = CACHE.lock().ok()?;
    if !std::ptr::eq(cache.doc.as_ptr(), Arc::as_ptr(doc)) {
        *cache = Entries {
            doc: Arc::downgrade(doc),
            ..Entries::default()
        };
    }
    let bytes = json.as_ref().map_or(0, |j| j.capacity());
    if cache.art.len() < 4096 && bytes <= (16 << 20) - cache.bytes {
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.art.entry(key) {
            slot.insert(json.clone());
            cache.bytes += bytes;
        }
    }
    json
}

/// `contents` as they are at `t`: every keyed or expression-driven number
/// replaced by its value then, and every keyed path by its shape then.
///
/// The frame key and the renderer both read the art through this. The key
/// hashes the art, and stored keys say the same thing at every frame, so
/// without it every frame of a moving shape had one name. And the rasteriser
/// reads numbers without the layer's context, so an expression had no `time`.
/// Art with nothing moving comes back as it was, so a still shape keeps its
/// name and its pixels.
#[must_use]
pub fn contents_at<'a>(
    contents: &'a [ShapeEntry],
    t: f64,
    context: &std::sync::Arc<crate::expression::ExpressionContext>,
) -> std::borrow::Cow<'a, [ShapeEntry]> {
    contents_with_origin(contents, t, context).0
}

pub fn settle_path_expressions(
    entries: &mut [ShapeEntry],
    t: f64,
    context: &std::sync::Arc<crate::expression::ExpressionContext>,
) -> Option<(f64, f64)> {
    let mut written = false;
    modifier::items_mut(entries, &mut |item| {
        written |= item.path_expression.is_some()
    });
    if !written {
        return None;
    }
    let corner = contents_bounds(entries, t).map_or((0.0, 0.0), |(x, y, ..)| (x, y));
    let mut origin = None;
    modifier::items_mut(entries, &mut |item| {
        if let (None, Some(e)) = (&item.primitive, item.path_expression.take()) {
            if let Ok(mut path) = crate::expression::path::evaluate(&e, context) {
                origin = Some(corner);
                for vertex in &mut path.vertices {
                    vertex.pos.0 += corner.0;
                    vertex.pos.1 += corner.1;
                }
                item.path = path;
                item.path_keys.clear();
            }
        }
    });
    origin
}

pub fn contents_with_origin<'a>(
    contents: &'a [ShapeEntry],
    t: f64,
    context: &std::sync::Arc<crate::expression::ExpressionContext>,
) -> (std::borrow::Cow<'a, [ShapeEntry]>, Option<(f64, f64)>) {
    // Keyed paths are settled first and their keys dropped, so the walk below
    // never carries them. They hold nothing it changes, and a drawn morph can
    // be megabytes of keys, which every frame then sent through JSON and back.
    let paths_move = modifier::items(contents)
        .iter()
        .any(|item| item.path_is_animated() || item.path_expression.is_some());
    let mixing = context.document.colour_mixing;
    let colours_move = modifier::items(contents)
        .into_iter()
        .any(|item| item.has_keyed_colour(mixing));
    let mut origin = None;
    let settled: std::borrow::Cow<'a, [ShapeEntry]> = if paths_move || colours_move {
        let mut entries = contents.to_vec();
        origin = settle_path_expressions(&mut entries, t, context);
        modifier::items_mut(&mut entries, &mut |item| {
            if item.path_is_animated() {
                item.path = item.path_at(t).into_owned();
                item.path_keys.clear();
            }
            for c in item.colours_mut() {
                let read = |p: &Property| p.value_at(t);
                let mut v = c.each_ref().map(read);
                if crate::oklab::mix_keys(c, &mut v, t, mixing, &read) {
                    for (channel, v) in c.iter_mut().zip(v).take(3) {
                        *channel = Property::fixed(v);
                    }
                }
            }
        });
        entries.into()
    } else {
        contents.into()
    };
    (frozen::at(settled, t, context), origin)
}

/// The outlines a layer's art draws at `t`, as one run for an effect to walk
/// in the pixels of the layer's own picture: every line the picture strokes,
/// in list order, once a combine, an offset, a trim and the dashes have had
/// it, with each copy its repeater draws. An item with no paint is followed
/// too, which is how a guide path for points is drawn.
///
/// A line's vertices are its two ends and the item's own vertices that fall on
/// it. An offset or a combine leaves no telling which those were, so there a
/// vertex is wherever the line turns, and a curve has one at every joint.
#[must_use]
pub fn outline_at(contents: &[ShapeEntry], t: f64) -> crate::mask::MaskPolyline {
    let mut out = crate::mask::MaskPolyline::default();
    // The picture's corner is the corner of the art's box.
    let Some((x0, y0, ..)) = contents_bounds(contents, t) else {
        return out;
    };
    let to_box = Affine::translation(-x0, -y0);
    let contents = morph::resolved(contents, t);
    let items = modifier::lowered(&contents);
    for run in runs(&items) {
        let Some(art) = Art::at(&items, run, t) else {
            continue;
        };
        for (copy, _) in modifier::copies_at(art.mods, t) {
            let place = copy.then(&to_box);
            let own = art.own(&place, t);
            for (line, _) in art.stroked(&art.placed(&place), copy.scale(), t) {
                if out.points.len() >= crate::fx::points::CAP_HARD as usize {
                    return out;
                }
                out.append(&walked(line, own.as_deref()));
            }
        }
    }
    out
}

/// Draw `contents` into a fresh `w`×`h` RGBA buffer whose extent is the box
/// `(min_x, min_y)`–`(max_x, max_y)` in layer coordinates.
///
/// Items are drawn in order, each filled and then stroked, so an item's own
/// outline sits over its own fill. The buffer starts transparent: a shape layer
/// is its art and nothing else.
///
/// `t` is the **layer's** own clock, the one its masks and its paint are
/// read on: it is what a keyframed trim is sampled at.
// The box is four numbers and the raster is two; bundling them into a struct
// nobody else holds would be a name for an argument list, not a type.
#[allow(clippy::too_many_arguments)]
pub fn rasterise_contents(
    contents: &[ShapeEntry],
    w: u32,
    h: u32,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    t: f64,
) -> Vec<u8> {
    rasterise_contents_in(
        contents,
        w,
        h,
        (min_x, min_y, max_x, max_y),
        t,
        (false, crate::oklab::OKLAB),
        false,
    )
}

/// [`rasterise_contents`], with gradients mixing their colours as display
/// values when `display` is set, for a layer in a comp that blends in display.
pub fn rasterise_contents_in(
    contents: &[ShapeEntry],
    w: u32,
    h: u32,
    (min_x, min_y, max_x, max_y): (f64, f64, f64, f64),
    t: f64,
    mix: (bool, u32),
    deep: bool,
) -> Vec<u8> {
    let bounds = (min_x, min_y, max_x, max_y);
    if deep {
        draw::contents::<ink::Sixteen, 8>(contents, (w, h), bounds, t, mix)
    } else {
        draw::contents::<ink::Eight, 4>(contents, (w, h), bounds, t, mix)
    }
}

#[must_use]
pub fn needs_depth(contents: &[ShapeEntry], t: f64) -> bool {
    draw::deep(contents, t)
}

mod bend;
pub mod colour;
mod coverage;
mod draw;
pub mod ends;
pub mod expand;
mod frozen;
pub mod geometry;
pub mod gradient;
pub mod ink;
pub mod letters;
pub mod modifier;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod modifier_tests;
pub mod morph;
pub mod pen;
pub mod primitive;
mod raster;
pub mod solid;
mod start;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
