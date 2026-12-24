use std::path::PathBuf;

use lumit_core::model::{Composition, Document, EffectInstance, Layer, LayerKind, ProjectItem};
use uuid::Uuid;

use super::{
    camera_track_effect, job_for, planar_job_for, planar_track_effect, points_job_for,
    track_points_effects, Job,
};

/// The tracks of one file `row` plays, where `layer` is `row` as the Footage
/// layer it amounts to there.
pub(super) fn warm(
    doc: &Document,
    comp: &Composition,
    row: &Layer,
    layer: &Layer,
    seen: &mut Vec<(Uuid, f64, f64)>,
    out: &mut Vec<Job>,
) {
    let LayerKind::Footage { item: media } = layer.kind else {
        return;
    };
    if camera_track_effect(layer).is_none()
        && planar_track_effect(layer).is_none()
        && track_points_effects(layer).next().is_none()
    {
        return;
    }
    let Some(footage) = doc.items.iter().find_map(|i| match i {
        ProjectItem::Footage(f) if f.id == media => Some(f),
        _ => None,
    }) else {
        return;
    };
    let (Some(fingerprint), false) = (
        footage.media.fingerprint.as_ref(),
        footage.media.absolute_path.is_empty(),
    ) else {
        return;
    };
    let (path, fingerprint) = crate::source::analysed(
        footage,
        PathBuf::from(&footage.media.absolute_path),
        fingerprint,
    );
    let fingerprint = &fingerprint;
    // One planar job per **effect instance**, because
    // two quads on one shot are two answers, so there is
    // nothing to deduplicate.
    // Each limited by its own Frames row, so it asks for the name
    // Analyse filed it under.
    let span = |fx: Option<&EffectInstance>| {
        fx.and_then(|fx| lumit_core::planes::source_span(fx, Some(row), comp))
    };
    if let Some(job) = job_for(layer, path.clone(), fingerprint, false) {
        let job = job.within(span(camera_track_effect(layer)));
        let (a, b) = job.range.unwrap_or((f64::MIN, f64::MAX));
        if seen.iter().all(|s| s.0 != media || s.2 < a || s.1 > b) {
            seen.push((media, a, b));
            out.push(job);
        }
    }
    // One per Track points instance, for the Planar track's reason.
    for fx in track_points_effects(layer) {
        let job = points_job_for(layer, fx, path.clone(), fingerprint, false);
        out.extend(job.map(|j| j.within(span(Some(fx)))));
    }
    if let Some(job) = planar_job_for(layer, path, fingerprint, false) {
        out.push(job.within(span(planar_track_effect(layer))));
    }
}
