use std::sync::Arc;

use uuid::Uuid;

use super::{PlanarTrackStore, Quad};
use crate::anim::Property;
use crate::expression::ExpressionContext;
use crate::group::retime::stilled;
use crate::model::{Composition, Document, Layer, LayerKind};
use crate::sequence::Clip;
use crate::stabilise::motion::{apply, invert, mul, Mat3};
use crate::stabilise::place::layer_to_comp;
use crate::time::{layer_time, Rational};

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub time: Rational,
    at: f64,
    frame: i64,
    quad: Quad,
}

fn carried(m: &Mat3, quad: Quad) -> Option<Quad> {
    let [a, b, c, d] = quad.map(|p| apply(m, p));
    Some([a?, b?, c?, d?])
}

pub(super) fn to_comp(doc: &Arc<Document>, c: &Composition, layer: Uuid, t: f64) -> Option<Mat3> {
    let c = &*stilled(c, t);
    layer_to_comp(doc, c, c.layers.iter().find(|l| l.id == layer)?, t)
}

fn seen(
    doc: &Arc<Document>,
    c: &Composition,
    tracked: Uuid,
    effect: Uuid,
    t: f64,
) -> Option<(f64, Mat3)> {
    let still = &*stilled(c, t);
    let row = still.layers.iter().find(|l| l.id == tracked)?;
    let placed = layer_to_comp(doc, still, row, t)?;
    let clips = match &row.kind {
        LayerKind::Sequence { clips } if row.effects.iter().all(|e| e.id != effect) => clips,
        _ => return Some((super::tracked_source_time(doc, c, tracked, t)?.1, placed)),
    };
    let lt = layer_time(t, row.start_offset.0);
    let clip = clips
        .playing(lt)
        .find(|c| c.effects.iter().any(|e| e.id == effect))?;
    let context = Arc::new(ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(c.id),
        layer: Some(tracked),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    });
    let placed = placement(clip, lt, &context).map_or(placed, |own| mul(&placed, &own));
    Some((clip.held_source_time(lt), placed))
}

fn placement(clip: &Clip, lt: f64, context: &Arc<ExpressionContext>) -> Option<Mat3> {
    let own = &clip.placement.as_deref()?.transform;
    let at = lt - clip.place_start.to_f64();
    let read = |p: &Property| p.value_in(at, context);
    let (fit_x, fit_y) = clip.sizing_factors();
    let (sin, cos) = read(&own.rotation).to_radians().sin_cos();
    let sx = read(&own.scale_x) / 100.0 * fit_x;
    let sy = read(&own.scale_y) / 100.0 * fit_y;
    let (ax, ay) = (read(&own.anchor_x), read(&own.anchor_y));
    let (a, b, c, d) = (sx * cos, -sy * sin, sx * sin, sy * cos);
    Some([
        [a, b, read(&own.position_x) - a * ax - b * ay],
        [c, d, read(&own.position_y) - c * ax - d * ay],
        [0.0, 0.0, 1.0],
    ])
}

pub(super) fn onto(sample: &Sample, space: impl Fn(f64) -> Option<Mat3>) -> Option<Quad> {
    carried(&invert(&space(sample.at)?)?, sample.quad)
}

pub(super) fn reference(
    doc: &Arc<Document>,
    c: &Composition,
    tracked: Uuid,
    effect: Uuid,
    samples: &[Sample],
    store: &dyn PlanarTrackStore,
) -> Option<Sample> {
    let first = store.planar_range(effect)?.first_frame;
    let nearest = samples
        .iter()
        .min_by_key(|s| s.frame.saturating_sub(first).unsigned_abs())?;
    let (_, placed) = seen(doc, c, tracked, effect, nearest.at)?;
    Some(Sample {
        quad: carried(&placed, store.planar_corners(effect, first)?)?,
        ..*nearest
    })
}

/// The tracked quad at every composition frame of `layer`'s own extent, placed
/// on the comp, with the **layer** time a key on `layer` would carry it at.
///
/// One walk, shared by the two gestures below, because they differ only in what
/// they do with the corners: which source moment a frame reads, how a frame
/// outside the track clamps into it, and which time a key lands at are one
/// answer, and two copies of it would be two chances to drift apart.
///
/// `None` when nothing has been tracked under `effect`, when the layer holds no
/// frames, or when no frame of it could be read.
pub(super) fn quads(
    doc: &Arc<Document>,
    c: &Composition,
    tracked: Uuid,
    effect: Uuid,
    layer: &Layer,
    store: &dyn PlanarTrackStore,
) -> Option<Vec<Sample>> {
    let range = store.planar_range(effect)?;
    if !range.fps.is_finite() || range.fps <= 0.0 || range.last_frame < range.first_frame {
        return None;
    }

    let rate = c.frame_rate;
    let first = rate.frame_at(layer.in_point);
    let last = rate.frame_at(layer.out_point);
    if last <= first {
        return None;
    }

    let mut out = Vec::with_capacity(usize::try_from(last - first).unwrap_or(0));
    for n in first..last {
        let Ok(ct) = rate.time_of_frame(n) else {
            continue;
        };
        let t = ct.0.to_f64();
        let Some((st, placed)) = seen(doc, c, tracked, effect, t) else {
            continue;
        };
        if !st.is_finite() {
            continue;
        }
        let asked = crate::pixels::nearest_frame(st, range.fps);
        #[allow(clippy::cast_possible_truncation)]
        let asked = asked.clamp(i64::MIN as f64, i64::MAX as f64) as i64;
        let Some(quad) =
            store.planar_corners(effect, asked.clamp(range.first_frame, range.last_frame))
        else {
            continue;
        };
        // Keyframe times are **layer** time — the target layer's, since these
        // keys live on the target layer — which is what every property is
        // evaluated at.
        let Ok(time) = ct.0.checked_sub(layer.start_offset.0) else {
            continue;
        };
        let Some(quad) = carried(&placed, quad) else {
            continue;
        };
        out.push(Sample {
            time,
            at: t,
            frame: asked,
            quad,
        });
    }
    (!out.is_empty()).then_some(out)
}
