use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lumit_core::model::{Document, Fingerprint, FootageItem, MediaRef, ProjectItem, SequenceRef};
use lumit_core::ops::Op;
use lumit_core::transcript::TranscriptEdit;
use lumit_media::sequence::MediaSource;
use uuid::Uuid;

use crate::api::footage::FootageReference;
use crate::api::BridgeError;

const LANES: usize = 8;

struct Pick {
    file: PathBuf,
    span_name: Option<String>,
    becomes: Option<Option<SequenceRef>>,
}

struct Found {
    was: MediaRef,
    file: PathBuf,
    fingerprint: Option<Fingerprint>,
    same_file: bool,
    source: MediaSource,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn relink(
    of: &FootageReference,
    path: String,
    off_thread: bool,
) -> Result<(), BridgeError> {
    static TURN: Mutex<()> = Mutex::new(());

    if path.trim().is_empty() {
        return Err(BridgeError::MediaPathUnresolved);
    }
    let _turn = off_thread.then(|| held(&TURN));
    let (doc, project) = of.snapshot()?;
    let Some(ProjectItem::Footage(target)) = doc.item(of.id) else {
        return Err(BridgeError::InvalidItem);
    };
    let pick = pick(target, PathBuf::from(path));
    let found = found(of, &doc, project.as_deref(), target, &pick, off_thread);

    let own_step = off_thread && !cfg!(target_arch = "wasm32");
    while !commit(of, &pick, &found, own_step)? {
        std::thread::sleep(Duration::from_millis(10));
    }

    if !off_thread {
        for found in found.into_values() {
            crate::probe::request(found.source);
        }
    }
    Ok(())
}

fn commit(
    of: &FootageReference,
    pick: &Pick,
    found: &HashMap<Uuid, Found>,
    own_step: bool,
) -> Result<bool, BridgeError> {
    let Ok(state) = of.project() else {
        return Ok(true);
    };
    let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
    if own_step && !state.store.begin_own_undo_group() {
        return Ok(false);
    }
    let now = state.store.snapshot();
    let ops = ops(&now, state.path.as_deref(), of.id, pick, found);
    let op = match ops.len() {
        0 | 1 => ops.into_iter().next(),
        _ => Some(Op::Batch { ops }),
    };
    let done = op.map(|op| state.store.commit(op)).transpose();
    if own_step {
        state.store.end_undo_group();
    }
    done.map_err(BridgeError::OpError)?;
    Ok(true)
}

#[cfg(feature = "media")]
fn pick(target: &FootageItem, file: PathBuf) -> Pick {
    let named = lumit_project::file_name_of(&target.media.relative_path);
    let reload = named.is_some_and(|n| file.file_name() == Some(n.as_ref()));
    let is_run = target.sequence.is_some();
    let run = lumit_media::sequence::is_still(&file)
        .then(|| lumit_media::sequence::detect(&file))
        .flatten()
        .filter(|run| is_run || run.count > 1);
    let becomes =
        (is_run != run.is_some() && !reload).then(|| run.as_ref().map(|_| SequenceRef::default()));
    match run.filter(|_| is_run || !reload) {
        Some(run) => Pick {
            span_name: Some(run.display_name()),
            file: run.first,
            becomes,
        },
        None => Pick {
            file,
            span_name: None,
            becomes,
        },
    }
}

#[cfg(not(feature = "media"))]
fn pick(_: &FootageItem, file: PathBuf) -> Pick {
    Pick {
        file,
        span_name: None,
        becomes: None,
    }
}

fn found(
    of: &FootageReference,
    doc: &Document,
    project: Option<&Path>,
    target: &FootageItem,
    pick: &Pick,
    off_thread: bool,
) -> HashMap<Uuid, Found> {
    let mapping = FootageReference::stored_path(project, target)
        .and_then(|old| lumit_project::path_mapping(&old, &pick.file));

    let moved_to = |item: &FootageItem, place: Option<&Path>| {
        if item.id == target.id {
            return Some(pick.file.clone());
        }
        if place.is_some_and(Path::is_file) {
            return None;
        }
        let moved = mapping
            .as_ref()
            .zip(FootageReference::stored_path(project, item))
            .and_then(|(mapping, old)| lumit_project::apply_mapping(mapping, &old));
        let beside = pick.file.parent().map(|folder| {
            let name = lumit_project::file_name_of(&item.media.relative_path)
                .unwrap_or(item.name.as_str());
            folder.join(name)
        });
        moved.into_iter().chain(beside).find(|file| file.is_file())
    };
    let look = |item: &FootageItem| {
        let place = FootageReference::resolve_in(project, item);
        let file = moved_to(item, place.as_deref())?;
        let sequence = pick.becomes.as_ref().filter(|_| item.id == target.id);
        let source = match sequence {
            Some(sequence) => {
                let mut item = item.clone();
                item.sequence = sequence.clone();
                FootageReference::source_file(file.clone(), &item)
            }
            None => FootageReference::source_file(file.clone(), item),
        };
        #[cfg(feature = "media")]
        {
            use crate::probe::{last_known, reads, Probed};
            if off_thread || matches!(last_known(&source), Some(Probed::Unreadable)) {
                let _ = reads(&source);
            }
        }
        #[cfg(not(feature = "media"))]
        let _ = off_thread;
        Some(Found {
            was: item.media.clone(),
            fingerprint: lumit_project::fingerprint_path(&file).ok(),
            same_file: place.as_ref() == Some(&file),
            file,
            source,
        })
    };

    let waiting = Mutex::new(doc.items.iter().filter_map(|item| match item {
        ProjectItem::Footage(item) => Some(item),
        _ => None,
    }));
    let found = Mutex::new(HashMap::new());
    let work = || loop {
        let Some(item) = held(&waiting).next() else {
            return;
        };
        if of.project().is_err() {
            return;
        }
        if let Some(one) = look(item) {
            held(&found).insert(item.id, one);
        }
    };
    let lanes = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(LANES)
        .min(doc.items.len());
    std::thread::scope(|scope| {
        for _ in 1..lanes {
            let _ = std::thread::Builder::new()
                .name("lumit-relink".into())
                .spawn_scoped(scope, work);
        }
        work();
    });
    found.into_inner().unwrap_or_else(PoisonError::into_inner)
}

fn ops(
    doc: &Document,
    project: Option<&Path>,
    target: Uuid,
    pick: &Pick,
    found: &HashMap<Uuid, Found>,
) -> Vec<Op> {
    let mut ops = Vec::new();
    for (index, item) in doc.items.iter().enumerate() {
        let ProjectItem::Footage(item) = item else {
            continue;
        };
        let Some(found) = found.get(&item.id) else {
            continue;
        };
        let is_target = item.id == target;
        let untouched = found.was == item.media;
        if !is_target && !untouched {
            continue;
        }

        let mut media = item.media.clone();
        media.absolute_path = found.file.to_string_lossy().into_owned();
        if let Some(relative) = project
            .and_then(Path::parent)
            .and_then(|dir| lumit_project::relative_between(dir, &found.file))
        {
            media.relative_path = relative;
        }
        media.fingerprint.clone_from(&found.fingerprint);

        if let Some(name) = pick.span_name.as_ref().filter(|_| is_target) {
            let automatic = FootageReference::stored_path(project, item)
                .is_some_and(|first| lumit_media::sequence::is_named_for(&item.name, &first));
            if automatic && *name != item.name {
                ops.push(Op::RenameItem {
                    id: item.id,
                    name: name.clone(),
                });
            }
        }
        let becomes = pick.becomes.as_ref().filter(|_| is_target);
        let kind = becomes.map(|sequence| {
            let mut new = item.clone();
            let was = lumit_project::file_name_of(&item.media.relative_path);
            if item.name.contains('[') || was == Some(item.name.as_str()) {
                let file = found.file.file_name().map(|n| n.to_string_lossy());
                let name = pick.span_name.clone();
                if let Some(name) = name.or(file.map(|n| n.into_owned())) {
                    new.name = name;
                }
            }
            new.sequence.clone_from(sequence);
            new.media = media.clone();
            new
        });

        let same_file = found.same_file && untouched;
        if same_file && kind.is_none() && media.fingerprint == item.media.fingerprint {
            continue;
        }
        let (now, was) = (&media.fingerprint, &item.media.fingerprint);
        let changed = now.as_ref().zip(was.as_ref());
        let changed = changed.is_some_and(|(a, b)| a.head_tail_hash != b.head_tail_hash);
        ops.push(Op::SetMediaRef {
            id: item.id,
            media: Box::new(media),
        });
        if let Some(new) = kind {
            ops.push(Op::RemoveItem { id: item.id });
            ops.push(Op::AddItem {
                index,
                item: Box::new(ProjectItem::Footage(new)),
            });
        }
        if changed && doc.proxy(item.id).is_some() {
            ops.push(Op::SetItemProxy {
                id: item.id,
                proxy: None,
            });
        }
        if changed && doc.transcripts.contains_key(&item.id) {
            ops.push(Op::EditTranscript {
                item: item.id,
                edit: Box::new(TranscriptEdit::Set(None)),
            });
        }
    }
    ops
}
