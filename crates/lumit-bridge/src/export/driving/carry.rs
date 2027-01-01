use super::{
    changed, facts, pump, slot, versioned, BridgeExportSpec, Item, ItemState, Run, Source,
};
use crate::api::export::session::{BridgeExportFault, BridgeExportStopped};
use crate::export::frame_file;
use crate::export::taken::{free_beside, Writes};
use crate::framecache::disk::free_bytes;
use lumit_core::{connections::permits, model::Document, ops::Op};
use lumit_media::exists;
use lumit_render::export::resume::folder::finish_moving;
use lumit_render::export::resume::{Left, NO_ROOM};
use lumit_render::export::{frame_total, Carried};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const NEXT_TO_NOTHING: u64 = 32 << 20;

pub(super) struct Kept {
    left: Left,
    full: bool,
    needs: u64,
    free: u64,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Tries {
    pub(super) folders: Vec<PathBuf>,
    pub(super) over: bool,
    #[serde(default)]
    pub(super) began: u64,
}

pub(super) fn note(run: &mut Run) {
    let folder = run.handle.as_ref().and_then(|handle| handle.folder());
    let current = run.queue.iter_mut().find(|i| Some(i.id) == run.current);
    if let (Some(folder), Some(item)) = (folder, current) {
        item.tries.folders.push(folder);
        changed();
    }
}

pub(super) fn aim(run: &mut Run, index: usize, carrying: bool) {
    let others = run.queue.iter().enumerate().filter(|(n, _)| *n != index);
    let others: Vec<_> = others.map(|(_, item)| item.out_path.clone()).collect();
    let item = &mut run.queue[index];
    if !matches!(item.source, Source::Document(_)) {
        return;
    }
    let writes = Writes {
        codec: &item.spec.codec,
        captions: item.spec.captions,
        also: &item.spec.also,
        stems: &[],
    };
    let there = writes.there(&item.out_path).is_some();
    if !carrying {
        item.tries = Tries {
            over: there,
            ..Tries::default()
        };
    }
    item.tries.began = facts::now();
    if there && !item.tries.over {
        item.out_path = free_beside(item.out_path.clone(), |path| {
            writes.there(path).is_some() || writes.claimed(path, &others).is_some()
        });
    }
}

impl Kept {
    pub(super) fn after(run: &Run, out_path: &str, error: &str) -> Option<Self> {
        let left = run.handle.as_ref()?.left()?;
        let free = free_bytes(Path::new(out_path));
        let copy = error == NO_ROOM;
        let folder = Path::new(out_path).parent()?;
        Some(Self {
            full: copy || free.is_some_and(|free| free < NEXT_TO_NOTHING),
            needs: if copy { left.needs(folder) } else { 0 },
            free: free.unwrap_or(0),
            left,
        })
    }

    pub(super) fn carried(self) -> Carried {
        (self.left, free_bytes)
    }

    pub(super) fn said(&self) -> BridgeExportStopped {
        BridgeExportStopped {
            frames: self.left.frames as u64,
            total: self.left.total as u64,
            full: self.full,
            needs: self.needs,
            free: self.free,
        }
    }
}

pub(super) fn fault(run: &Run) -> Option<BridgeExportFault> {
    let blame = run.handle.as_ref()?.blame()?;
    Some(BridgeExportFault {
        layer: blame.layer,
        frame: blame.frame as u64,
    })
}

pub(super) fn landed(run: &Run) -> (Vec<String>, Vec<String>) {
    let Some(handle) = run.handle.as_ref() else {
        return Default::default();
    };
    let landed = handle.landed();
    let named = |files: Vec<std::path::PathBuf>| {
        let files = files.iter().map(|file| file.to_string_lossy());
        files.map(|file| file.into_owned()).collect()
    };
    (named(landed.files), named(landed.failed))
}

pub(crate) fn carry_on(id: u32, out_path: Option<String>) -> bool {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    let kept = |item: &&mut Item| item.id == id && item.left.is_some();
    let Some(item) = guard.queue.iter_mut().find(kept) else {
        return false;
    };
    if let Some(path) = out_path.filter(|path| *path != item.out_path) {
        item.out_path = path;
        item.tries.over = false;
    }
    item.facts = facts::Facts::default();
    item.state = ItemState::Waiting;
    item.fault = None;
    item.paused = false;
    item.armed = true;
    guard.running = true;
    changed();
    pump(&mut guard);
    true
}

pub(super) struct Before {
    pub(super) id: u32,
    pub(super) doc: Arc<Document>,
    pub(super) version: Vec<Op>,
    pub(super) comp: Uuid,
    pub(super) spec: BridgeExportSpec,
    pub(super) path: String,
    pub(super) tries: Tries,
    pub(super) interrupted: bool,
}

fn looked_for(item: &Item) -> bool {
    let idle = match item.state {
        ItemState::Failed(_) => true,
        ItemState::Waiting => item.paused && !item.armed,
        _ => false,
    };
    idle && item.left.is_none() && !item.tries.folders.is_empty()
}

pub(super) fn look_again() {
    let waits: Vec<_> = {
        let run = slot().lock().unwrap_or_else(|p| p.into_inner());
        let waits = run.queue.iter().filter(|item| looked_for(item));
        waits.filter_map(|item| Before::of(item, false)).collect()
    };
    for before in waits {
        if !before.tries.folders.iter().any(|folder| exists(folder)) {
            continue;
        }
        let id = before.id;
        before.find();
        let mut run = slot().lock().unwrap_or_else(|p| p.into_inner());
        let left = run.queue.iter_mut().find(|item| item.id == id);
        if let Some(item) = left.filter(|item| looked_for(item)) {
            item.tries.folders.retain(|folder| away(folder));
            changed();
        }
    }
}

fn away(folder: &Path) -> bool {
    !permits(folder) || !folder.parent().is_some_and(Path::exists)
}

impl Tries {
    pub(super) fn keep_out_of_reach(&mut self) {
        self.folders.retain(|f| exists(f) || away(f));
    }
}

impl Before {
    pub(super) fn of(item: &Item, interrupted: bool) -> Option<Self> {
        let Source::Document(doc) = &item.source else {
            return None;
        };
        Some(Self {
            id: item.id,
            doc: doc.clone(),
            version: item.version.clone(),
            comp: item.comp,
            spec: item.spec.clone(),
            path: item.out_path.clone(),
            tries: item.tries.clone(),
            interrupted,
        })
    }

    pub(super) fn landed(&self, frames: usize) -> Option<(ItemState, u64)> {
        let folder = self.tries.folders.last()?;
        if !permits(folder) || !permits(Path::new(&self.path)) {
            return None;
        }
        let moved = finish_moving(folder, Path::new(&self.path), self.tries.over);
        if let Some(Err(why)) = moved {
            return (!away(folder)).then(|| (ItemState::Failed(why), facts::now()));
        }
        let ended = |path: &str, codec: &str| {
            let last = std::fs::metadata(frame_file(path, codec, frames)).ok()?;
            let ended = last.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
            Some(ended.ok()?.as_secs())
        };
        let mut ends = vec![ended(&self.path, &self.spec.codec)?];
        for (path, codec) in crate::export::also::paths(&self.path, &self.spec.also) {
            ends.push(ended(&path, &codec)?);
        }
        let gone = self.interrupted
            && !folder.exists()
            && ends.iter().all(|ended| *ended >= self.tries.began);
        let ended = ends.into_iter().max()?;
        (moved.is_some() || gone).then(|| {
            let done = ItemState::Done {
                seconds: ended.saturating_sub(self.tries.began) as u32,
                bytes: crate::export::also::bytes(&self.path, &self.spec.also),
            };
            (done, ended)
        })
    }

    pub(super) fn find(self) {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(doc) = versioned(&self.doc, &self.version) else {
            return;
        };
        let Some(comp) = doc.comp(self.comp) else {
            return;
        };
        let Ok(spec) = crate::export::to_export_spec(&self.spec, comp.width, comp.height) else {
            return;
        };
        if let Some((state, ended)) = self.landed(frame_total(comp, &spec)) {
            let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
            for item in guard.queue.iter_mut().filter(|item| item.id == self.id) {
                let same = item.out_path == self.path && item.spec == self.spec;
                if same && looked_for(item) {
                    item.state = state.clone();
                    item.paused = false;
                    item.tries = Tries::default();
                    item.facts.ended = ended;
                    item.facts.earlier = true;
                    changed();
                }
            }
            return;
        }
        let Some(left) = Left::find(&self.tries.folders, &doc, self.comp, &spec) else {
            return;
        };
        let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        for item in guard.queue.iter_mut().filter(|item| item.id == self.id) {
            let same = item.out_path == self.path && item.spec == self.spec;
            if same && matches!(item.state, ItemState::Waiting | ItemState::Failed(_)) {
                item.paused |= matches!(item.state, ItemState::Waiting) && !item.armed;
                item.left = Some(Kept {
                    left,
                    full: false,
                    needs: 0,
                    free: 0,
                });
                break;
            }
        }
    }
}
