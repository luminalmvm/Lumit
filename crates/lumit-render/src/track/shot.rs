use std::path::PathBuf;

use lumit_core::model::{Composition, Document, EffectInstance, Layer, LayerKind, ProjectItem};
use lumit_core::planes::sources;
use uuid::Uuid;

use super::{
    camera_track_effect, job_for, planar_job_for, planar_track_effect, points_job_for,
    track_points_effects, Job,
};

pub(super) fn warm(
    doc: &Document,
    comp: &Composition,
    row: &Layer,
    seen: &mut Vec<(Uuid, f64, f64)>,
    out: &mut Vec<Job>,
) {
    if tracks(row) {
        for shown in sources::of_layer(row) {
            warm_file(doc, comp, row, &shown, seen, out);
        }
    }
    for shown in sources::on_clips(row).filter(tracks) {
        warm_file(doc, comp, row, &shown, seen, out);
    }
}

fn tracks(layer: &Layer) -> bool {
    camera_track_effect(layer).is_some()
        || planar_track_effect(layer).is_some()
        || track_points_effects(layer).next().is_some()
}

/// The tracks of one file `row` plays, where `layer` is `row` as the Footage
/// layer it amounts to there.
fn warm_file(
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
    let Some(footage) = doc.items.iter().find_map(|i| match i {
        ProjectItem::Footage(f) if f.id == media => Some(f),
        _ => None,
    }) else {
        return;
    };
    let (Some(fingerprint), Some(path)) =
        (footage.media.fingerprint.as_ref(), footage.media.resolved())
    else {
        return;
    };
    let (path, fingerprint) = crate::source::analysed(footage, PathBuf::from(path), fingerprint);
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
        let job = job.repaired(super::repair::removed_on(layer));
        let (a, b) = job.range.unwrap_or((f64::MIN, f64::MAX));
        let filed = job.media;
        if seen.iter().all(|s| s.0 != filed || s.2 < a || s.1 > b) {
            seen.push((filed, a, b));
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
