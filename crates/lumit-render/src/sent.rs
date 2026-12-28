//! Analyses made on another machine, for a project shared with it: depth and
//! mattes, a Roto brush's mattes, and tracks.
//!
//! Each is kept in this machine's own sidecar folder under the name this
//! machine gives it, so a warm pass reads it as if it had been made here and
//! nobody runs it again. A depth or matte file is named for the pack and the
//! card that made it, which another machine may not share, so it is filed
//! again under this one's name rather than copied.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use lumit_core::comp_graph::CompGraph;
use lumit_core::model::{Document, EffectInstance, Layer, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use uuid::Uuid;

use crate::{planes, roto, sidecar, track};

#[must_use]
pub fn files(doc: &Document) -> Vec<(Uuid, PathBuf)> {
    let mut out = Vec::new();
    if let Some(dir) = planes::cache_dir() {
        out.extend(planes::warm_jobs(doc).into_iter().filter_map(|job| {
            let key = planes::filed::filed(&dir, &job).or(job.key)?;
            Some((job.instance, dir.join(key.file_name())))
        }));
    }
    if let Some(dir) = roto::cache_dir() {
        out.extend(roto::warm_jobs(doc).into_iter().filter_map(|job| {
            let key = roto::filed::filed(&dir, &job).or(job.key)?;
            Some((job.instance, dir.join(key.file_name())))
        }));
    }
    if let Some(dir) = track::cache_dir() {
        let jobs = tracks(doc).into_iter();
        out.extend(jobs.filter_map(|(id, job)| Some((id, dir.join(job.key?.file_name())))));
    }
    out
}

fn tracks(doc: &Document) -> Vec<(Uuid, track::Job)> {
    let mut seen = HashSet::new();
    let filed = |job: track::Job| {
        let first = seen.insert(job.media);
        let id = if first { job.media } else { named(&job)? };
        Some((id, job))
    };
    track::warm_jobs(doc)
        .into_iter()
        .filter_map(filed)
        .collect()
}

fn named(job: &track::Job) -> Option<Uuid> {
    let mut h = blake3::Hasher::new();
    h.update(job.media.as_bytes());
    h.update(job.key?.file_name().as_bytes());
    let mut id = [0u8; 16];
    id.copy_from_slice(h.finalize().as_bytes().get(..16)?);
    Some(uuid::Builder::from_custom_bytes(id).into_uuid())
}

/// Keep `bytes`, another machine's file for the analysis filed under `id`,
/// as this machine's own, and read it into the store before answering, as
/// opening the project would. False when it is not one, or `doc` has no such
/// analysis.
#[must_use]
pub fn adopt(doc: &Document, id: Uuid, bytes: &[u8]) -> bool {
    let never = AtomicBool::new(false);
    match keep(doc, id, bytes) {
        Some(Kept::Plane(job)) => planes::run(job, &never),
        Some(Kept::Brush(job)) => roto::run(job, &never),
        Some(Kept::Track(job)) => track::run(job, &never),
        None => return false,
    }
    true
}

enum Kept {
    Plane(planes::PlaneJob),
    Brush(roto::RotoJob),
    Track(track::Job),
}

/// Write `bytes` into this machine's sidecar folder for the analysis filed
/// under `id`, and nothing more: the store the open project reads is left as
/// it is. For a file a later export reads, such as one in another process.
/// False when it is not one, or `doc` has no such analysis.
#[must_use]
pub fn write(doc: &Document, id: Uuid, bytes: &[u8]) -> bool {
    keep(doc, id, bytes).is_some()
}

fn keep(doc: &Document, id: Uuid, bytes: &[u8]) -> Option<Kept> {
    let plane = planes::warm_jobs(doc)
        .into_iter()
        .find(|job| job.instance == id);
    if let Some(job) = plane {
        let (dir, key) = (planes::cache_dir()?, job.key?);
        let body = sidecar::unframe(bytes, planes::MAGIC, planes::FORMAT_VERSION);
        let record = body.and_then(|body| bincode::deserialize::<planes::Record>(body).ok());
        let run = record.and_then(planes::record_to_run)?;
        planes::write_sidecar(&dir, key, &run);
        return Some(Kept::Plane(job));
    }
    let brush = roto::warm_jobs(doc)
        .into_iter()
        .find(|job| job.instance == id);
    if let Some(job) = brush {
        let (dir, key) = (roto::cache_dir()?, job.key?);
        let small = bytes.len() as u64 <= roto::MAX_SIDECAR_BYTES;
        let run = small.then(|| roto::decode(bytes, None)).flatten();
        let run = run.and_then(roto::record_to_run)?;
        roto::write_sidecar(&dir, key, &run);
        return Some(Kept::Brush(job));
    }
    // A track is named by the shot and its settings alone, the same on every
    // machine, so the file is kept as it came once it says it is that one.
    let (job, bytes) = track::warm_jobs(doc)
        .into_iter()
        .filter(|job| job.media == id || named(job) == Some(id))
        .find_map(|mut job| {
            if job.kind == track::JobKind::Bake {
                job.key = Some(track::AnalysisKey::bake(doc.id, job.media));
            }
            let bytes = track::refiled(&job, bytes)?;
            Some((job, bytes))
        })?;
    let (dir, key) = (track::cache_dir()?, job.key?);
    sidecar::write(&dir, &key.file_name(), &bytes);
    Some(Kept::Track(job))
}

#[must_use]
pub fn introduced(op: &Op) -> HashSet<Uuid> {
    let mut ids = HashSet::new();
    worn(op, &mut ids);
    ids.retain(|id| planes::analysed(*id).is_none() && roto::propagated(*id).is_none());
    ids
}

fn worn(op: &Op, ids: &mut HashSet<Uuid>) {
    match op {
        Op::Batch { ops } => ops.iter().for_each(|op| worn(op, ids)),
        Op::AddItem { item, .. } => {
            if let ProjectItem::Composition(comp) = &**item {
                comp.layers.iter().for_each(|layer| on_layer(layer, ids));
                comp.graph.iter().for_each(|graph| on_graph(graph, ids));
            }
        }
        Op::AddLayer { layer, .. } => on_layer(layer, ids),
        Op::SetLayerEffects { effects, .. } => on_stack(effects, ids),
        Op::SetSequenceClips { clips, .. } => clips.iter().for_each(|c| on_stack(&c.effects, ids)),
        Op::SetCompGraph { graph, .. } => on_graph(graph, ids),
        _ => {}
    }
}

fn on_layer(layer: &Layer, ids: &mut HashSet<Uuid>) {
    on_stack(&layer.effects, ids);
    if let LayerKind::Sequence { clips, .. } = &layer.kind {
        clips.iter().for_each(|c| on_stack(&c.effects, ids));
    }
}

fn on_stack(effects: &[EffectInstance], ids: &mut HashSet<Uuid>) {
    let planes = lumit_core::planes::analyses(effects);
    ids.extend(
        planes
            .chain(lumit_core::roto::brushes(effects))
            .map(|e| e.id),
    );
}

fn on_graph(graph: &CompGraph, ids: &mut HashSet<Uuid>) {
    ids.extend(graph.analysis_boxes().map(|(e, _, _)| e.id));
}

#[must_use]
pub fn read(doc: &Document, ids: &HashSet<Uuid>) -> bool {
    let never = AtomicBool::new(false);
    for job in planes::warm_jobs(doc) {
        if ids.contains(&job.instance) {
            planes::run(job, &never);
        }
    }
    for job in roto::warm_jobs(doc) {
        if ids.contains(&job.instance) {
            roto::run(job, &never);
        }
    }
    ids.iter()
        .any(|id| planes::analysed(*id).is_some() || roto::propagated(*id).is_some())
}

/// Read every analysis `doc` has in this machine's sidecar folders and not
/// in the stores into them, on this thread. Opening a project does the same on threads of its
/// own, which an export that starts straight after would race.
pub fn warm(doc: &Document) {
    let never = AtomicBool::new(false);
    for job in planes::warm_jobs(doc) {
        if planes::analysed(job.instance).is_none() {
            planes::run(job, &never);
        }
    }
    for job in roto::warm_jobs(doc) {
        if roto::propagated(job.instance).is_none() {
            roto::run(job, &never);
        }
    }
    let mut tracks = track::warm_jobs(doc);
    tracks.retain(|job| track::progress(job.media).is_none());
    for job in tracks {
        track::run(job, &never);
    }
}
