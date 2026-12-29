use super::{changed, drain, facts, pump, slot, versioned, Item, ItemState, Source};
use crate::export::{frame_file, taken, to_export_spec};
use lumit_render::retained::ExportAnalyses;
use std::path::{Path, PathBuf};

type Picture = (Vec<u8>, u32, u32);

pub(crate) fn files(id: u32) -> Vec<String> {
    let (written, frames) = {
        let guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        let Some(item) = guard.queue.iter().find(|item| item.id == id) else {
            return Vec::new();
        };
        let mut written = vec![(item.out_path.clone(), item.spec.codec.clone())];
        written.extend(crate::export::also::paths(&item.out_path, &item.spec.also));
        (written, item.facts.frames as usize)
    };
    written
        .iter()
        .flat_map(|(path, codec)| {
            if codec.ends_with("_stems") {
                return taken::beside(Path::new(path), " - ");
            }
            let numbered = frame_file(path, codec, 1) != frame_file(path, codec, 2);
            let last = if numbered { frames.max(1) } else { 1 };
            (1..=last).map(|n| frame_file(path, codec, n)).collect()
        })
        .filter(|file| file.exists())
        .map(|file| file.to_string_lossy().into_owned())
        .collect()
}

pub(crate) fn to_be_written(except: Option<u32>) -> Vec<String> {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    drain(&mut guard);
    pump(&mut guard);
    let waiting = guard.queue.iter().filter(|item| {
        Some(item.id) != except && matches!(item.state, ItemState::Waiting | ItemState::Running)
    });
    waiting
        .flat_map(|item| {
            let comp = match &item.source {
                Source::Document(doc) => doc.comp(item.comp),
                _ => None,
            };
            let stems = comp.map(|comp| taken::stems_of(comp, &item.spec));
            let writes = taken::Writes {
                codec: &item.spec.codec,
                captions: item.spec.captions,
                also: &item.spec.also,
                stems: &stems.unwrap_or_default(),
            };
            writes.files(&item.out_path)
        })
        .collect()
}

pub(crate) fn picture(id: u32, edge: u32) -> Option<Picture> {
    let (source, version, comp, spec, path, done, frames) = {
        let guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        let item = guard.queue.iter().find(|item| item.id == id)?;
        let source = match &item.source {
            Source::Document(doc) => Some(doc.clone()),
            Source::Finished => None,
            Source::Job { .. } => return None,
        };
        let done = matches!(item.state, ItemState::Done { .. });
        (
            source,
            item.version.clone(),
            item.comp,
            item.spec.clone(),
            item.out_path.clone(),
            done,
            item.facts.frames,
        )
    };
    if done {
        let first = frame_file(&path, &spec.codec, 1);
        let middle = frame_file(&path, &spec.codec, frames as usize / 2 + 1);
        let at = if first == middle { frames / 2 } else { 0 };
        return decoded(middle, edge, at);
    }
    let doc = versioned(&source?, &version).ok()?;
    let scene = doc.comp(comp)?;
    let spec = to_export_spec(&spec, scene.width, scene.height).ok()?;
    if !spec.format.caps().video {
        return None;
    }
    let (start, end) = lumit_render::export::frame_span(scene, &spec);
    let scale = f64::from(edge.max(1)) / f64::from(scene.width.max(scene.height).max(1));
    let scale = scale.clamp(1e-4, 1.0) as f32;
    crate::render::thumbnail(&doc, comp, ((start + end) / 2) as u64, scale)
}

#[cfg(feature = "media")]
fn decoded(file: PathBuf, edge: u32, at: u64) -> Option<Picture> {
    let source = lumit_media::sequence::MediaSource::file(file);
    crate::media::thumb_decode(&source, edge, i64::try_from(at).ok()?)
        .map(|(width, height, rgba)| (rgba, width, height))
}

#[cfg(not(feature = "media"))]
fn decoded(_file: PathBuf, _edge: u32, _at: u64) -> Option<Picture> {
    None
}

pub(crate) fn again(id: u32) -> Option<u32> {
    let kept_doc = {
        let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        drain(&mut guard);
        let item = guard.queue.iter().find(|item| item.id == id)?;
        match &item.source {
            Source::Document(doc) => Ok(doc.clone()),
            Source::Finished => Err((item.facts.clone(), item.comp)),
            Source::Job { .. } => return None,
        }
    };
    let doc = match kept_doc {
        Ok(doc) => doc,
        Err((facts, comp)) => facts::current(&facts, comp)
            .filter(|doc| lumit_render::decode::addon_needs(doc).is_empty())?,
    };
    let open = crate::closing::is_open;
    let kept = (!open(doc.id)).then(|| ExportAnalyses::on_disk(open));
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    let at = guard.queue.iter().position(|item| item.id == id)?;
    let new = guard.next_id;
    guard.next_id += 1;
    let was = &guard.queue[at];
    let again = Item {
        id: new,
        comp_name: was.comp_name.clone(),
        kept,
        source: Source::Document(doc),
        comp: was.comp,
        spec: was.spec.clone(),
        out_path: was.out_path.clone(),
        state: ItemState::Waiting,
        paused: false,
        started: None,
        armed: false,
        version: was.version.clone(),
        group: was.group,
        relinks: was.relinks.clone(),
        facts: facts::Facts::default(),
    };
    changed();
    guard.queue.insert(at + 1, again);
    Some(new)
}
