use std::sync::Arc;

use crate::expression::ExpressionContext;
use crate::model::{Composition, Document, Layer};

type P3 = (f64, f64, f64);

#[must_use]
pub fn layer_points(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t: f64,
    points: &[P3],
) -> Vec<(P3, P3)> {
    let context = ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    };
    let read = crate::expression::space::reader(&context, comp.id, |_| t);
    let space = crate::expression::space::space(&context, comp, layer, &|_| t, &read);
    points
        .iter()
        .map(|&p| (space.world.point(p), space.to_comp(p)))
        .collect()
}
