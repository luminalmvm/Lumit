use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use lumit_core::model::{Document, Fingerprint, FootageItem, MediaRef, ProjectItem, SequenceRef};
use lumit_core::ops::Op;
use lumit_core::transcript::TranscriptEdit;
use lumit_media::sequence::MediaSource;
use uuid::Uuid;

use crate::api::footage::FootageReference;
use crate::api::BridgeError;

const LANES: usize = 8;

pub(crate) type Edits<'a> = dyn Fn(&Document) -> Vec<Op> + 'a;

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

struct Turn {
    id: Uuid,
    project: Uuid,
    document: Uuid,
}

static UNDER_WAY: Mutex<Vec<Turn>> = Mutex::new(Vec::new());
static ENDED: Condvar = Condvar::new();

struct Going(Uuid);

impl Going {
    fn next(project: Uuid, document: Uuid) -> Self {
        let id = Uuid::now_v7();
        let mut all = held(&UNDER_WAY);
        all.push(Turn {
            id,
            project,
            document,
        });
        while all
            .iter()
            .find(|turn| turn.project == project)
            .is_some_and(|first| first.id != id)
        {
            all = ENDED.wait(all).unwrap_or_else(PoisonError::into_inner);
        }
        Self(id)
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        held(&UNDER_WAY).retain(|turn| turn.id != self.0);
        ENDED.notify_all();
        crate::export::relinked(self.0, None);
    }
}

pub(crate) fn under_way(document: Uuid) -> Vec<Uuid> {
    held(&UNDER_WAY)
        .iter()
        .filter(|turn| turn.document == document)
        .map(|turn| turn.id)
        .collect()
}

pub(crate) fn relink(
    of: &FootageReference,
    path: String,
    off_thread: bool,
) -> Result<(), BridgeError> {
    if path.trim().is_empty() {
        return Err(BridgeError::MediaPathUnresolved);
    }
    let going = match off_thread {
        true => Some(Going::next(of.project, of.snapshot()?.0.id)),
        false => None,
    };
    let (doc, project) = of.snapshot()?;
    let Some(ProjectItem::Footage(target)) = doc.item(of.id) else {
        return Err(BridgeError::InvalidItem);
    };
    let pick = pick(target, PathBuf::from(path));
    let found = found(of, &doc, project.as_deref(), target, &pick, off_thread);

    commit(of, &pick, &found, going.as_ref())?;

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
    going: Option<&Going>,
) -> Result<(), BridgeError> {
    let Ok(state) = of.project() else {
        return Ok(());
    };
    let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
    let project = state.path.clone();
    let ops_for = |doc: &Document| ops(doc, project.as_deref(), of.id, pick, found);
    let ops = ops_for(&state.store.snapshot());
    let op = match ops.len() {
        0 | 1 => ops.into_iter().next(),
        _ => Some(Op::Batch { ops }),
    };
    if let Some(op) = op {
        match going {
            Some(_) => state.store.commit_apart(op),
            None => state.store.commit(op),
        }
        .map_err(BridgeError::OpError)?;
    }
    drop(state);
    if let Some(Going(id)) = going {
        crate::export::relinked(*id, Some(&ops_for));
    }
    Ok(())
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
    let shared = of
        .project()
        .is_ok_and(|state| state.read().is_ok_and(|state| state.store.is_shared()));

    let moved_to = |item: &FootageItem, place: Option<&Path>| {
        if item.id == target.id {
            return Some(pick.file.clone());
        }
        if item.media.by_name_only() || item.media.waiting() {
            return None;
        }
        if place.is_some_and(Path::is_file) {
            return None;
        }
        let moved = mapping
            .as_ref()
            .zip(FootageReference::stored_path(project, item))
            .and_then(|(mapping, old)| lumit_project::apply_mapping(mapping, &old));
        let beside = pick.file.parent().and_then(|folder| {
            let name = lumit_project::file_name_of(&item.media.relative_path)
                .or_else(|| lumit_project::file_name_of(&item.name))?;
            let file = folder.join(name);
            (file.parent() == Some(folder)).then_some(file)
        });
        let same = |file: &Path| match &item.media.fingerprint {
            Some(print) if shared => lumit_project::fingerprint_path(file)
                .is_ok_and(|found| found.likely_same_content(print)),
            _ => true,
        };
        let mut files = moved.into_iter().chain(beside);
        files.find(|file| lumit_core::connections::permits(file) && file.is_file() && same(file))
    };
    let look = |item: &FootageItem| {
        let place = FootageReference::resolve_in(project, item);
        let file = moved_to(item, place.as_deref())?;
        let sequence = pick.becomes.as_ref().filter(|_| item.id == target.id);
        let source = match sequence {
            Some(sequence) => {
                let mut item = item.clone();
                item.sequence = sequence.clone();
                FootageReference::source_at(file.clone(), &item)
            }
            None => FootageReference::source_at(file.clone(), item),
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
        let edited = found.was.relative_path != item.media.relative_path
            || found.was.fingerprint != item.media.fingerprint;
        if !is_target && edited {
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
        media.extra.remove(MediaRef::SENT_BY_NAME);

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

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::api::{project::ProjectReference, state::LumitBridgeState};
    use crate::export::{
        queue_add, queue_document_for_test, queue_list, queue_remove, QueueRowState,
    };

    struct Moved {
        dir: tempfile::TempDir,
        project: ProjectReference,
        picked: FootageReference,
        sibling: FootageReference,
    }

    impl Moved {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("temp dir");
            for folder in ["old", "new", "sent"] {
                std::fs::create_dir(dir.path().join(folder)).expect("a folder");
            }
            let project = LumitBridgeState::new_project(None).expect("a new project");
            let import = |name: &str| {
                let old = dir.path().join("old").join(name);
                let item = project
                    .import_footage(old.to_string_lossy().into_owned())
                    .expect("imported");
                std::fs::write(dir.path().join("new").join(name), name).expect("a file");
                item
            };
            let (picked, sibling) = (import("depth.mov"), import("world.mov"));
            Self {
                dir,
                project,
                picked,
                sibling,
            }
        }

        fn at(&self, folder: &str, name: &str) -> PathBuf {
            self.dir.path().join(folder).join(name)
        }

        fn found(&self) -> (Pick, HashMap<Uuid, Found>) {
            let (doc, path) = self.picked.snapshot().expect("read");
            let Some(ProjectItem::Footage(target)) = doc.item(self.picked.id) else {
                panic!("footage");
            };
            let pick = pick(target, self.at("new", "depth.mov"));
            let found = found(&self.picked, &doc, path.as_deref(), target, &pick, true);
            (pick, found)
        }

        fn going(&self) -> Going {
            let (doc, _) = self.picked.snapshot().expect("read");
            Going::next(self.project.id, doc.id)
        }
    }

    #[test]
    fn relinking_looks_for_the_other_clips_in_the_picked_folder() {
        let moved = Moved::new();
        let (away, near) = (moved.at("sent", "mine.txt"), moved.at("new", "mine.txt"));
        std::fs::write(&away, b"mine").expect("a file");
        std::fs::write(&near, b"mine").expect("a file");
        let other = Some(lumit_core::model::Fingerprint {
            size: 4,
            mtime_secs: 0,
            head_tail_hash: "00".into(),
        });
        let (doc, path) = moved.picked.snapshot().expect("read");
        let Some(ProjectItem::Footage(target)) = doc.item(moved.picked.id) else {
            panic!("footage");
        };
        let pick = pick(target, moved.at("new", "depth.mov"));
        let shared = |on: bool| {
            let state = moved.project.state().expect("state");
            let state = state.read().expect("read");
            if on {
                state.store.share(false, std::sync::Arc::new(|_| {}));
            } else {
                state.store.unshare();
            }
        };
        let taken = |name: &str, print: &Option<lumit_core::model::Fingerprint>, sent: bool| {
            let mut doc = Document::clone(&doc);
            let clip = doc.items.iter_mut().find_map(|item| match item {
                ProjectItem::Footage(clip) if clip.id == moved.sibling.id => Some(clip),
                _ => None,
            });
            let clip = clip.expect("the other clip");
            clip.name = name.into();
            clip.media.relative_path = String::new();
            clip.media.absolute_path = String::new();
            clip.media.fingerprint = print.clone();
            if sent {
                let mark = lumit_core::model::MediaRef::SENT_BY_NAME.to_owned();
                clip.media.extra.insert(mark, true.into());
            }
            let path = path.as_deref();
            let mut found = found(&moved.picked, &doc, path, target, &pick, true);
            found.remove(&moved.sibling.id).map(|found| found.file)
        };
        let own = lumit_project::fingerprint_path(&near).ok();
        let whole = away.to_string_lossy().into_owned();
        for on in [false, true] {
            shared(on);
            assert_eq!(taken(&whole, &own, false), Some(near.clone()), "{on}");
            assert_eq!(taken("../sent/mine.txt", &own, false), Some(near.clone()));
            assert_eq!(taken("..", &own, false), None);
            assert_eq!(taken("mine.txt", &None, true), None);
        }
        assert_eq!(taken("mine.txt", &other, false), None, "shared");
        shared(false);
        assert_eq!(taken("mine.txt", &other, false), Some(near), "their own");
    }

    #[test]
    fn a_stand_in_arriving_meanwhile_does_not_stop_a_clip_being_relinked() {
        let moved = Moved::new();
        let (pick, found) = moved.found();

        let stand_in = moved.at("sent", "world.mov");
        std::fs::write(&stand_in, b"small").expect("a stand-in");
        {
            let state = moved.project.state().expect("state");
            let state = state.read().expect("read");
            let sent = stand_in.to_string_lossy().into_owned();
            state.store.place_media(&[(moved.sibling.id, sent)]);
        }

        commit(&moved.picked, &pick, &found, Some(&moved.going())).expect("landed");
        assert_eq!(
            PathBuf::from(moved.sibling.file_path().expect("a path")),
            moved.at("new", "world.mov"),
        );
    }

    #[test]
    fn an_export_queued_during_a_relink_waits_for_it_and_reads_what_it_found() {
        let _queue = crate::api::tests::export_queue_test();
        let moved = Moved::new();
        let (pick, found) = moved.found();
        let going = moved.going();

        let (doc, _) = moved.picked.snapshot().expect("read");
        let add = || {
            let spec = crate::api::export::BridgeExportSpec::default();
            let out = "never.mp4";
            queue_add(doc.clone(), Uuid::nil(), "Gone".into(), &spec, out, true).unwrap()
        };
        let rows = [add(), add()];
        let waits = |id| {
            let row = queue_list().into_iter().find(|row| row.id == id);
            matches!(row.map(|row| row.state), Some(QueueRowState::Waiting))
        };
        assert!(rows.iter().all(|id| waits(*id)));

        commit(&moved.picked, &pick, &found, Some(&going)).expect("landed");
        drop(going);
        assert!(
            !rows.iter().any(|id| waits(*id)),
            "the queue goes on by itself"
        );
        for id in rows {
            let doc = queue_document_for_test(id).expect("a document");
            for (item, name) in [(&moved.picked, "depth.mov"), (&moved.sibling, "world.mov")] {
                let Some(ProjectItem::Footage(item)) = doc.item(item.id) else {
                    panic!("footage");
                };
                assert_eq!(
                    PathBuf::from(&item.media.absolute_path),
                    moved.at("new", name)
                );
            }
            queue_remove(id);
        }
    }

    #[test]
    fn a_relink_waits_only_for_those_of_its_own_project() {
        let first = Going::next(Uuid::from_u128(1), Uuid::nil());
        drop(Going::next(Uuid::from_u128(2), Uuid::nil()));

        let (landed, seen) = std::sync::mpsc::channel();
        let later = std::thread::spawn(move || {
            let turn = Going::next(Uuid::from_u128(1), Uuid::nil());
            landed.send(()).expect("told");
            drop(turn);
        });
        let soon = std::time::Duration::from_millis(100);
        assert!(seen.recv_timeout(soon).is_err(), "the first has not landed");
        drop(first);
        later.join().expect("ended");
        assert!(seen.try_recv().is_ok());
    }
}
