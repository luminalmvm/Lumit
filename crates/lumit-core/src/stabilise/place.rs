//! Where a layer's pixels land on its comp's picture, as a matrix.
//!
//! In plain terms: the Viewer draws a stabilised layer's points over the
//! picture, and a Reverse puts one layer's shake back on another layer that
//! may sit, scale and turn differently. Both need the layer's own pixels in the
//! comp's, which is the compositor's placement: the same parent walk and
//! camera the render draws the layer with. A 2D layer's placement is exactly a
//! matrix; a 3D one's is the picture's stretch of it, which a stabiliser's
//! small moves never tell apart.

use std::sync::Arc;

use super::motion::{four_point, Mat3};
use crate::expression::ExpressionContext;
use crate::model::{Composition, Document, Layer};
use crate::sequence::effect_stack::is_intrinsic;
use crate::sequence::geometry::{read_group, sized_by};

/// `layer`'s own pixels to `comp`'s at comp time `t`. `None` when the layer
/// is placed edge on, with no area on the picture.
#[must_use]
pub fn layer_to_comp(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t: f64,
) -> Option<Mat3> {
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
    // Any four points in general position settle the map; a square a hundred
    // pixels across keeps the numbers well scaled.
    let probe = [[0.0, 0.0], [100.0, 0.0], [0.0, 100.0], [100.0, 100.0]];
    let clip = layer.effects.iter().find(|e| is_intrinsic(e)).map(|e| {
        let (g, sized) = (read_group(e), sized_by(e));
        let pair = |x, y| [read(layer, x), read(layer, y)];
        (
            pair(&g.anchor_x, &g.anchor_y),
            pair(&g.scale_x, &g.scale_y),
            read(layer, &g.rotation).to_radians().sin_cos(),
            pair(&g.position_x, &g.position_y),
            sized,
        )
    });
    let to = probe.map(|p| {
        let p = clip.map_or(p, |(anchor, scale, (sin, cos), at, sized)| {
            let x = (p[0] - anchor[0]) * scale[0] * sized.0 / 100.0;
            let y = (p[1] - anchor[1]) * scale[1] * sized.1 / 100.0;
            [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]
        });
        let q = space.to_comp((p[0], p[1], 0.0));
        [q.0, q.1]
    });
    four_point(probe, to)
}
