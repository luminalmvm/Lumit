use std::sync::Arc;

use crate::camera::Place;
use crate::expression::{space, ExpressionContext};
use crate::fx::phys::carry::Rows;
use crate::fx::phys::settings::Settings;
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer};

use super::rows::{is_scene, STAY_BEHIND};

#[must_use]
pub fn stays(layer: &Layer, e: &EffectInstance) -> bool {
    layer.switches.three_d
        && e.effect.match_name == "particulate"
        && is_scene(e)
        && matches!(e.param(STAY_BEHIND), Some(EffectValue::Bool(true)))
}

#[must_use]
pub fn layer_stays(layer: &Layer) -> bool {
    let mut scene = layer.effects.iter().filter(|e| is_scene(e)).peekable();
    scene.peek().is_some() && scene.all(|e| stays(layer, e))
}

fn world(doc: &Arc<Document>, comp: &Composition, layer: &Layer, t: f64) -> (Place, [f64; 3]) {
    let context = ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    };
    let at = space::clock(comp, Some(layer.id), t);
    let read = space::reader(&context, comp.id, &at);
    let tr = &layer.transform;
    let anchor = [&tr.anchor_x, &tr.anchor_y, &tr.anchor_z].map(|p| read(layer, p));
    (
        space::space(&context, comp, layer, &at, &read).world,
        anchor,
    )
}

#[must_use]
pub fn space(doc: &Arc<Document>, comp: &Composition, layer: &Layer) -> Place {
    let (first, [ax, ay, az]) = world(doc, comp, layer, layer.start_offset.0.to_f64());
    let m = &first.m;
    let across = [
        m[1][0] * m[2][1] - m[2][0] * m[1][1],
        m[2][0] * m[0][1] - m[0][0] * m[2][1],
        m[0][0] * m[1][1] - m[1][0] * m[0][1],
    ];
    let area = across.iter().map(|v| v * v).sum::<f64>().sqrt();
    let k = if area.is_finite() && area > 1e-12 {
        area.sqrt()
    } else {
        1.0
    };
    let at = first.point((ax, ay, az));
    Place {
        m: [[k, 0.0, 0.0], [0.0, k, 0.0], [0.0, 0.0, k]],
        t: (at.0 - k * ax, at.1 - k * ay, at.2 - k * az),
        lean: crate::camera::UPRIGHT,
    }
}

fn still(p: &Place) -> bool {
    let turned =
        (0..3).any(|r| (0..3).any(|c| (p.m[r][c] - f64::from(u8::from(r == c))).abs() > 1e-9));
    !turned && [p.t.0, p.t.1, p.t.2].iter().all(|v| v.abs() < 1e-6)
}

#[must_use]
pub fn expressed(comp: &Composition, layer: &Layer) -> bool {
    let moved = |l: &Layer| {
        let t = &l.transform;
        let flat = [&t.anchor_x, &t.anchor_y, &t.anchor_z, &t.position_x];
        let more = [&t.position_y, &t.position_z, &t.scale_x, &t.scale_y];
        let rest = [&t.scale_z, &t.rotation, &t.rotation_x, &t.rotation_y];
        flat.into_iter()
            .chain(more)
            .chain(rest)
            .chain(&t.orientation)
            .any(|p| p.animation.has_expression())
    };
    let parents = crate::model::layer_parent_chain(comp, layer.id);
    moved(layer) || (comp.layers.iter()).any(|l| parents.contains(&l.id) && moved(l))
}

#[must_use]
pub fn carries(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    times: [f64; 2],
) -> Option<[Place; 2]> {
    let back = space(doc, comp, layer).invert()?;
    let made = times.map(|t| {
        let (at, [x, y, z]) = world(doc, comp, layer, t);
        at.within(&back).level_at((x, y, z))
    });
    (!made.iter().all(still)).then_some(made)
}

pub fn carry(
    (doc, comp, layer, e): (&Arc<Document>, &Composition, &Layer, &EffectInstance),
    [from, to]: [f64; 2],
    ppm: f64,
    s: &mut Settings,
) {
    if !stays(layer, e) {
        return;
    }
    let offset = layer.start_offset.0.to_f64();
    if let Some(at) = carries(doc, comp, layer, [from + offset, to + offset]) {
        s.carried_by(at.map(|p| Rows::metres(&p, ppm)));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
