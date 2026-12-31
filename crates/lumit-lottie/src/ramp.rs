use lumit_core::anim::{Animation, Property};
use lumit_core::model::blending::CompBlending;
use lumit_core::model::{Composition, Document, LinearColour};
use lumit_core::oklab;
use lumit_core::shape::gradient::{self, ALONG, ANGLE, RADIAL};
use lumit_core::shape::{GradientStop, ShapeItem, MAX_GRADIENT_STOPS};

use crate::check::{arg, Place, Report};

pub(crate) struct Ramp<'a> {
    pub radial: bool,
    from: &'a [Property; 4],
    to: Option<&'a [Property; 4]>,
    pub start: [&'a Property; 2],
    pub end: [&'a Property; 2],
    pub highlight: [&'a Property; 2],
    opacity: [&'a Property; 2],
    position: [&'a Property; 2],
    midpoints: [f64; 2],
    stops: &'a [GradientStop],
    mixing: u32,
    display: bool,
    keys: u32,
}

pub(crate) type Point = (f64, [f64; 3], f64);

impl<'a> Ramp<'a> {
    pub fn fill(
        doc: &Document,
        comp: &Composition,
        item: &'a ShapeItem,
        report: &mut Report,
        at: &Place,
    ) -> Option<Self> {
        let from = item.fill_shown()?;
        if item.gradient == 0 {
            return None;
        }
        if item.gradient == ANGLE {
            left_out(report, at, "Angle gradient");
        }
        Some(Self {
            radial: item.gradient == RADIAL,
            from,
            to: item.gradient_colour.as_ref(),
            start: [&item.gradient_start_x, &item.gradient_start_y],
            end: [&item.gradient_end_x, &item.gradient_end_y],
            highlight: [&item.gradient_highlight, &item.gradient_highlight_angle],
            opacity: [&item.gradient_start_opacity, &item.gradient_end_opacity],
            position: [&item.gradient_start_position, &item.gradient_end_position],
            midpoints: item.gradient_midpoints,
            stops: &item.gradient_stops,
            mixing: oklab::chosen(item.gradient_mixing, doc.colour_mixing),
            display: comp.blending == CompBlending::Display,
            keys: doc.colour_mixing,
        })
    }

    pub fn outline(
        doc: &Document,
        comp: &Composition,
        item: &'a ShapeItem,
        report: &mut Report,
        at: &Place,
    ) -> Option<Self> {
        let from = item.stroke_shown()?;
        let g = item.stroke_gradient.as_ref().filter(|g| g.kind != 0)?;
        if g.kind == ALONG {
            left_out(report, at, "Gradient along the line");
            return None;
        }
        if g.kind == ANGLE {
            left_out(report, at, "Angle gradient");
        }
        Some(Self {
            radial: g.kind == RADIAL,
            from,
            to: g.colour.as_ref(),
            start: [&g.start_x, &g.start_y],
            end: [&g.end_x, &g.end_y],
            highlight: [&g.highlight, &g.highlight_angle],
            opacity: [&g.start_opacity, &g.end_opacity],
            position: [&g.start_position, &g.end_position],
            midpoints: g.midpoints,
            stops: &g.stops,
            mixing: oklab::chosen(g.mixing, doc.colour_mixing),
            display: comp.blending == CompBlending::Display,
            keys: doc.colour_mixing,
        })
    }

    pub fn colours(&self) -> impl Iterator<Item = &'a Property> + '_ {
        let stops = self
            .stops
            .iter()
            .flat_map(|s| s.colour.iter().chain([&s.position, &s.opacity]));
        self.from
            .iter()
            .chain(self.to.into_iter().flatten())
            .chain(self.opacity)
            .chain(self.position)
            .chain(stops)
    }

    pub fn points(&self, lt: f64, read: &dyn Fn(&Property) -> f64) -> Vec<Point> {
        let faded = |p: &Property| read(p).clamp(0.0, 100.0) / 100.0;
        let colour = |c: &[Property; 4]| {
            let mut v = c.each_ref().map(read);
            oklab::mix_keys(c, &mut v, lt, self.keys, read);
            v
        };
        let along = |p: &Property| read(p) / 100.0;
        let between = self
            .stops
            .iter()
            .take(MAX_GRADIENT_STOPS)
            .map(|s| (along(&s.position), s))
            .filter(|(at, _)| at.is_finite())
            .map(|(at, s)| {
                let [r, g, b, a] = colour(&s.colour);
                (at, ([r, g, b], a * faded(&s.opacity), s.midpoint))
            })
            .collect();
        let end = |[r, g, b, a]: [f64; 4], i: usize| {
            let shown = ([r, g, b], a * faded(self.opacity[i]), self.midpoints[i]);
            (along(self.position[i]), shown)
        };
        let to = self.to.map_or(LinearColour::BLACK.0.map(f64::from), colour);
        let [from_at, to_at] = self.position.map(|p| match p.animation {
            Animation::Static(at) => Some(at),
            _ => None,
        });
        let edges = (from_at, to_at) != (Some(0.0), Some(100.0));
        let points = gradient::laid([end(colour(self.from), 0), end(to, 1)], between, edges);
        let mut out = Vec::with_capacity(points.len());
        for (i, (at, (c, alpha, middle))) in points.iter().enumerate() {
            out.push((*at, *c, *alpha));
            let Some((next_at, (next, next_alpha, _))) = points.get(i + 1) else {
                break;
            };
            if edges && i == 0 {
                continue;
            }
            for (u, v) in gradient::pieces(gradient::held_middle(*middle) / 100.0) {
                let place = at + (next_at - at) * u;
                let fade = alpha + (next_alpha - alpha) * v;
                out.push((place, self.mixed([*c, *next], v), fade));
            }
        }
        out
    }

    fn mixed(&self, [a, b]: [[f64; 3]; 2], v: f64) -> [f64; 3] {
        let blend = if self.display && self.mixing == oklab::RGB {
            oklab::DISPLAY
        } else {
            self.mixing
        };
        let narrow = |c: [f64; 3]| c.map(|v| v as f32);
        oklab::mix(narrow(a), narrow(b), v as f32, blend).map(f64::from)
    }

    pub fn shown(
        &self,
        [a, b]: [[f64; 3]; 2],
        u: f64,
        display: &dyn Fn([f64; 3]) -> [f64; 3],
    ) -> [f64; 3] {
        if self.display && self.mixing == oklab::RGB {
            let (a, b) = (display(a), display(b));
            return std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u);
        }
        let narrow = |c: [f64; 3]| c.map(|v| v as f32);
        display(oklab::mix(narrow(a), narrow(b), u as f32, self.mixing).map(f64::from))
    }
}

pub(crate) fn left_out(report: &mut Report, at: &Place, label: &'static str) {
    report.left_out(
        at,
        "modifier_animated",
        format!("{label} is left out"),
        vec![arg("label", label)],
    );
}
