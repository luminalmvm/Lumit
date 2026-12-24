//! A tracked surface placed on the comp, and carried from there into the
//! layer its keys are written to.

use std::sync::Arc;

use uuid::Uuid;

use super::{PlanarTrackStore, Quad};
use crate::model::{Composition, Document, Layer};
use crate::stabilise::motion::{apply, invert, Mat3};
use crate::stabilise::place::layer_to_comp;
use crate::time::Rational;

/// The surface at one comp frame, in comp pixels.
#[derive(Clone, Copy)]
pub(super) struct Sample {
    /// The target layer's own time, which its keys are at.
    pub time: Rational,
    at: f64,
    frame: i64,
    quad: Quad,
}

fn carried(m: &Mat3, quad: Quad) -> Option<Quad> {
    let [a, b, c, d] = quad.map(|p| apply(m, p));
    Some([a?, b?, c?, d?])
}

/// `sample`'s corners in the pixels `space` takes to the comp's at its moment.
pub(super) fn onto(sample: &Sample, space: impl Fn(f64) -> Option<Mat3>) -> Option<Quad> {
    carried(&invert(&space(sample.at)?)?, sample.quad)
}

/// The track's first frame, placed as the comp places it when it shows that
/// frame, or the nearest one it does show.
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
    let shot = c.layers.iter().find(|l| l.id == tracked)?;
    let placed = layer_to_comp(doc, c, shot, nearest.at)?;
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

    let shot = c.layers.iter().find(|l| l.id == tracked)?;
    let mut out = Vec::with_capacity(usize::try_from(last - first).unwrap_or(0));
    for n in first..last {
        let Ok(ct) = rate.time_of_frame(n) else {
            continue;
        };
        let t = ct.0.to_f64();
        let Some((_, st)) = super::tracked_source_time(doc, c, tracked, t) else {
            continue;
        };
        if !st.is_finite() {
            continue;
        }
        let asked = (st * range.fps).round();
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
        let Some(quad) = layer_to_comp(doc, c, shot, t).and_then(|m| carried(&m, quad)) else {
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
