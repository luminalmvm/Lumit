use lumit_core::anim::Property;
use lumit_core::shape::ends::StrokeEnds;
use lumit_core::shape::geometry::Affine;
use lumit_core::shape::gradient::StrokeGradient;
use lumit_core::shape::{colour, GradientStop, ShapeItem, MAX_GRADIENT_STOPS};
use lumit_import::report::ItemPath;

use super::paths::affine;
use super::Sx;
use crate::import::layers::linear;

struct Ramp {
    stops: Vec<(f64, [f64; 3], f64)>,
}

impl Ramp {
    fn of(stops: &[usvg::Stop]) -> Ramp {
        let mut last = 0.0f64;
        let stops = stops
            .iter()
            .map(|s| {
                last = last.max(f64::from(s.offset().get()));
                let c = s.color();
                (
                    last,
                    [c.red, c.green, c.blue].map(|v| f64::from(v) / 255.0),
                    f64::from(s.opacity().get()),
                )
            })
            .collect();
        Ramp { stops }
    }

    fn at(&self, t: f64) -> ([f64; 3], f64) {
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return ([0.0; 3], 0.0);
        };
        if t <= first.0 {
            return (first.1, first.2);
        }
        for pair in self.stops.windows(2) {
            if let [a, b] = pair {
                if t <= b.0 {
                    let span = b.0 - a.0;
                    let k = if span > 1e-9 { (t - a.0) / span } else { 1.0 };
                    let mix = |x: f64, y: f64| x + (y - x) * k;
                    return (
                        [
                            mix(a.1[0], b.1[0]),
                            mix(a.1[1], b.1[1]),
                            mix(a.1[2], b.1[2]),
                        ],
                        mix(a.2, b.2),
                    );
                }
            }
        }
        (last.1, last.2)
    }

    fn inside(&self, cx: &mut Sx, place: &ItemPath) -> Vec<GradientStop> {
        let mut inside: Vec<GradientStop> = self
            .stops
            .iter()
            .filter(|s| s.0 > 0.0 && s.0 < 1.0)
            .map(|s| GradientStop {
                position: Property::fixed(s.0 * 100.0),
                colour: colour::still(linear(s.1)),
                opacity: Property::fixed(s.2 * 100.0),
                midpoint: lumit_core::shape::gradient::middle(),
            })
            .collect();
        if inside.len() > MAX_GRADIENT_STOPS {
            cx.approximated(place, "Gradient stops");
            inside.truncate(MAX_GRADIENT_STOPS);
        }
        inside
    }
}

struct Aim {
    kind: u32,
    start: (f64, f64),
    end: (f64, f64),
    highlight: f64,
    highlight_angle: f64,
    ramp: Ramp,
}

fn aim(
    cx: &mut Sx,
    place: &ItemPath,
    paint: &usvg::Paint,
    m: &Affine,
) -> Option<Result<[f64; 3], Aim>> {
    let spread = |cx: &mut Sx, base: &usvg::BaseGradient| {
        if base.spread_method() != usvg::SpreadMethod::Pad {
            cx.approximated(place, "Gradient spread");
        }
    };
    match paint {
        usvg::Paint::Color(c) => Some(Ok([c.red, c.green, c.blue].map(|v| f64::from(v) / 255.0))),
        usvg::Paint::LinearGradient(g) => {
            spread(cx, g);
            let gm = affine(g.transform()).then(m);
            let s = (f64::from(g.x1()), f64::from(g.y1()));
            let e = (f64::from(g.x2()), f64::from(g.y2()));
            let d = (e.0 - s.0, e.1 - s.1);
            let len2 = d.0 * d.0 + d.1 * d.1;
            let start = gm.apply(s);
            let end = if len2 < 1e-12 {
                start
            } else {
                let inv = gm.inverse().0;
                let g = (
                    (inv[0] * d.0 + inv[1] * d.1) / len2,
                    (inv[2] * d.0 + inv[3] * d.1) / len2,
                );
                let g2 = g.0 * g.0 + g.1 * g.1;
                if g2 < 1e-18 {
                    gm.apply(e)
                } else {
                    (start.0 + g.0 / g2, start.1 + g.1 / g2)
                }
            };
            Some(Err(Aim {
                kind: 1,
                start,
                end,
                highlight: 0.0,
                highlight_angle: 0.0,
                ramp: Ramp::of(g.stops()),
            }))
        }
        usvg::Paint::RadialGradient(g) => {
            spread(cx, g);
            let gm = affine(g.transform()).then(m);
            if !keeps_circles(&gm) {
                cx.approximated(place, "Radial gradient");
            }
            if g.fr().get() > 0.0 {
                cx.approximated(place, "Focal radius");
            }
            let centre = (f64::from(g.cx()), f64::from(g.cy()));
            let r = f64::from(g.r().get());
            let start = gm.apply(centre);
            let radius = r * gm.scale().abs();
            let focus = gm.apply((f64::from(g.fx()), f64::from(g.fy())));
            let off = (focus.0 - start.0, focus.1 - start.1);
            let off_len = (off.0 * off.0 + off.1 * off.1).sqrt();
            Some(Err(Aim {
                kind: 2,
                start,
                end: (start.0 + radius, start.1),
                highlight: if radius > 1e-9 {
                    (off_len / radius * 100.0).min(100.0)
                } else {
                    0.0
                },
                highlight_angle: off.1.atan2(off.0).to_degrees(),
                ramp: Ramp::of(g.stops()),
            }))
        }
        usvg::Paint::Pattern(_) => {
            cx.left_out(place, "Pattern");
            None
        }
    }
}

fn keeps_circles(m: &Affine) -> bool {
    let [a, b, c, d, ..] = m.0;
    let near = |x: f64, y: f64| (x - y).abs() <= 1e-4 * (x.abs() + y.abs()).max(1.0);
    (near(a, d) && near(b, -c)) || (near(a, -d) && near(b, c))
}

pub(super) fn paint_fill(
    cx: &mut Sx,
    place: &ItemPath,
    paint: &usvg::Paint,
    m: &Affine,
    item: &mut ShapeItem,
) -> bool {
    match aim(cx, place, paint, m) {
        None => false,
        Some(Ok(c)) => {
            item.fill = Some(colour::still(linear(c)));
            true
        }
        Some(Err(aim)) => {
            let (c0, a0) = aim.ramp.at(0.0);
            let (c1, a1) = aim.ramp.at(1.0);
            item.fill = Some(colour::still(linear(c0)));
            item.gradient = aim.kind;
            item.gradient_colour = Some(colour::still(linear(c1)));
            item.gradient_start_opacity = Property::fixed(a0 * 100.0);
            item.gradient_end_opacity = Property::fixed(a1 * 100.0);
            item.gradient_start_x = Property::fixed(aim.start.0);
            item.gradient_start_y = Property::fixed(aim.start.1);
            item.gradient_end_x = Property::fixed(aim.end.0);
            item.gradient_end_y = Property::fixed(aim.end.1);
            item.gradient_highlight = Property::fixed(aim.highlight);
            item.gradient_highlight_angle = Property::fixed(aim.highlight_angle);
            item.gradient_stops = aim.ramp.inside(cx, place);
            true
        }
    }
}

pub(super) fn paint_stroke(
    cx: &mut Sx,
    place: &ItemPath,
    s: &usvg::Stroke,
    m: &Affine,
    item: &mut ShapeItem,
) -> bool {
    let scale = m.scale().abs();
    if !keeps_circles(m) {
        cx.approximated(place, "Stroke width");
    }
    match aim(cx, place, s.paint(), m) {
        None => return false,
        Some(Ok(c)) => item.stroke = Some(colour::still(linear(c))),
        Some(Err(aim)) => {
            let (c0, a0) = aim.ramp.at(0.0);
            let (c1, a1) = aim.ramp.at(1.0);
            item.stroke = Some(colour::still(linear(c0)));
            item.stroke_gradient = Some(StrokeGradient {
                kind: aim.kind,
                colour: Some(colour::still(linear(c1))),
                start_x: Property::fixed(aim.start.0),
                start_y: Property::fixed(aim.start.1),
                end_x: Property::fixed(aim.end.0),
                end_y: Property::fixed(aim.end.1),
                start_opacity: Property::fixed(a0 * 100.0),
                end_opacity: Property::fixed(a1 * 100.0),
                start_position: Property::zero(),
                end_position: Property::fixed(100.0),
                midpoints: lumit_core::shape::gradient::middles(),
                highlight: Property::fixed(aim.highlight),
                highlight_angle: Property::fixed(aim.highlight_angle),
                stops: aim.ramp.inside(cx, place),
                mixing: lumit_core::oklab::CHOSEN_RGB,
                extra: serde_json::Map::new(),
            });
        }
    }
    item.stroke_width = Property::fixed(f64::from(s.width().get()) * scale);
    if let Some(dashes) = s.dasharray() {
        item.dashes = dashes
            .iter()
            .map(|d| Property::fixed(f64::from(*d) * scale))
            .collect();
        item.dash_offset = Property::fixed(f64::from(s.dashoffset()) * scale);
    }
    let cap = match s.linecap() {
        usvg::LineCap::Butt => 1,
        usvg::LineCap::Round => 2,
        usvg::LineCap::Square => 3,
    };
    let join = match s.linejoin() {
        usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => 1,
        usvg::LineJoin::Round => 2,
        usvg::LineJoin::Bevel => 3,
    };
    let limit = Property::fixed(f64::from(s.miterlimit().get()));
    item.stroke_ends = StrokeEnds::from_lottie(cap, join, limit).map(Box::new);
    if s.linejoin() == usvg::LineJoin::MiterClip {
        cx.approximated(place, "Mitre limit");
    }
    true
}
