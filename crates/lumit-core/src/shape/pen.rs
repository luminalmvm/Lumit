use std::borrow::Cow;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::modifier::{items, items_mut, ShapeEntry};
use super::{contents_bounds, contents_with_origin};
use crate::expression::ExpressionContext;
use crate::model::{self, LayerKind};

const LEAST: f64 = 0.01;
const EXACT: f64 = 1e6;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pen([f64; 3]);

impl Pen {
    #[must_use]
    pub fn of(x: (f64, f64, f64), y: (f64, f64, f64)) -> Option<Pen> {
        let dot = |a: (f64, f64, f64), b: (f64, f64, f64)| a.0 * b.0 + a.1 * b.1 + a.2 * b.2;
        let a = dot(x, x).sqrt().max(LEAST);
        let b = dot(x, y) / a;
        let d = (dot(y, y) - b * b).max(0.0).sqrt().max(LEAST);
        let pen = [a, b, d].map(|v| (v * EXACT).round() / EXACT);
        (pen.iter().all(|v| v.is_finite()) && pen != [1.0, 0.0, 1.0]).then_some(Pen(pen))
    }

    fn on(context: &Arc<ExpressionContext>, t: f64) -> Option<Pen> {
        let comp = context.document.comp(context.comp?)?;
        let layer = comp.layers.iter().find(|l| Some(l.id) == context.layer)?;
        if !matches!(layer.kind, LayerKind::Shape { .. }) {
            return None;
        }
        let read = model::context_reader(context, context.comp_time);
        let own = model::placement(layer, context.comp_time, &read).place();
        let pinned = crate::tracking::links(comp, layer);
        let pinned = pinned.iter().any(|(_, child)| child.pin_fit().is_some());
        let store = crate::track::solve_store().filter(|_| pinned);
        let solves = store.map(|store| (&context.document, store));
        let parents =
            model::parent_placement::placements_on_clocks(comp, layer, t, context, solves);
        let whole = parents
            .into_iter()
            .rev()
            .fold(own, |place, (_, outer)| place.within(&outer.place()));
        Pen::of(whole.vector((1.0, 0.0, 0.0)), whole.vector((0.0, 1.0, 0.0)))
    }

    pub(super) fn stretch(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let [a, b, d] = self.0;
        (a * x + b * y, d * y)
    }

    pub(super) fn back(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let [a, b, d] = self.0;
        let y = y / d;
        ((x - b * y) / a, y)
    }

    pub(super) fn reach(&self) -> f64 {
        let [a, b, d] = self.0;
        (1.0 / a).hypot(b / (a * d)).max(1.0 / d)
    }

    pub(super) fn around(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|p| self.stretch(p));
        let least =
            |of: fn((f64, f64)) -> f64| corners.map(of).into_iter().fold(f64::MAX, f64::min);
        let most = |of: fn((f64, f64)) -> f64| corners.map(of).into_iter().fold(f64::MIN, f64::max);
        [least(|p| p.0), least(|p| p.1), most(|p| p.0), most(|p| p.1)]
    }
}

pub fn contents_drawn<'a>(
    contents: &'a [ShapeEntry],
    (lt, t): (f64, f64),
    context: &Arc<ExpressionContext>,
) -> (Cow<'a, [ShapeEntry]>, Option<(f64, f64)>) {
    let (mut art, origin) = contents_with_origin(contents, lt, context);
    if !items(&art).iter().any(|item| item.keep_width) {
        return (art, origin);
    }
    let Some(pen) = Pen::on(context, t) else {
        return (art, origin);
    };
    let origin = origin.or_else(|| contents_bounds(&art, lt).map(|(x, y, ..)| (x, y)));
    items_mut(art.to_mut(), &mut |item| {
        item.pen = item.keep_width.then_some(pen);
    });
    (art, origin)
}
