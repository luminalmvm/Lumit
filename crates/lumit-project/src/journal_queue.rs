use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::OnceLock;

use lumit_core::model::{MediaRef, ProjectItem};
use lumit_core::ops::Op;

use crate::JournalFile;

const DEPTH: usize = 64;

enum Job {
    Append(JournalFile, Box<Op>),
    Flush(Option<PathBuf>, SyncSender<()>),
}

type Unwritten = HashMap<PathBuf, (JournalFile, Vec<u8>)>;

fn writer() -> Option<&'static SyncSender<Job>> {
    static WRITER: OnceLock<Option<SyncSender<Job>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (tx, rx) = sync_channel::<Job>(DEPTH);
            std::thread::Builder::new()
                .name("lumit-journal".into())
                .spawn(move || run(&rx))
                .ok()
                .map(|_| tx)
        })
        .as_ref()
}

fn run(rx: &Receiver<Job>) {
    let mut unwritten = Unwritten::new();
    while let Ok(first) = rx.recv() {
        let mut pending: Option<JournalFile> = None;
        let mut lines = Vec::new();
        for job in std::iter::once(first).chain(rx.try_iter().take(DEPTH)) {
            match job {
                Job::Append(file, op) => {
                    if pending.as_ref().is_some_and(|j| {
                        j.path != file.path || !std::sync::Arc::ptr_eq(&j.restore, &file.restore)
                    }) {
                        write(pending.take(), &mut lines, &mut unwritten);
                    }
                    if let Ok(line) = line(*op) {
                        lines.extend_from_slice(line.as_bytes());
                        lines.push(b'\n');
                        pending = Some(file);
                    }
                }
                Job::Flush(settled, done) => {
                    write(pending.take(), &mut lines, &mut unwritten);
                    let waiting: Vec<_> =
                        unwritten.values().map(|(file, _)| file.clone()).collect();
                    for file in waiting {
                        write(Some(file), &mut lines, &mut unwritten);
                    }
                    if let Some(path) = settled {
                        unwritten.remove(&path);
                    }
                    let _ = done.send(());
                }
            }
        }
        write(pending, &mut lines, &mut unwritten);
    }
}

fn write(pending: Option<JournalFile>, lines: &mut Vec<u8>, unwritten: &mut Unwritten) {
    if let Some(file) = pending {
        let mut all = unwritten
            .remove(&file.path)
            .map_or_else(Vec::new, |(_, lines)| lines);
        all.append(lines);
        if file.write_lines(&all).is_err() {
            unwritten.insert(file.path.clone(), (file, all));
        }
    }
    lines.clear();
}

pub fn keep_paths(op: &mut Op) {
    each_media(op, &mut |media| {
        if !media.absolute_path.is_empty() {
            let whole = media.absolute_path.clone().into();
            media.extra.insert("absolute_path".into(), whole);
        }
    });
}

pub(crate) fn line(mut op: Op) -> Result<String, serde_json::Error> {
    keep_paths(&mut op);
    serde_json::to_string(&op).map(|line| line + "\n")
}

pub(crate) fn find_media(op: &mut Op) {
    let cache = crate::cache_dir();
    each_media(op, &mut |media| {
        if media.waiting() {
            return;
        }
        let path = Path::new(&media.absolute_path);
        if lumit_ingress::files::is_file(path)
            && !cache.as_ref().is_some_and(|c| path.starts_with(c))
        {
            media.relative_path.clone_from(&media.absolute_path);
        }
    });
}

fn each_media(op: &mut Op, act: &mut impl FnMut(&mut MediaRef)) {
    match op {
        Op::Batch { ops } => ops.iter_mut().for_each(|op| each_media(op, act)),
        Op::AddItem { item, .. } => {
            if let ProjectItem::Footage(footage) = &mut **item {
                act(&mut footage.media);
            }
        }
        Op::SetMediaRef { media, .. } => act(media),
        Op::SetItemProxy {
            proxy: Some(proxy), ..
        } => act(&mut proxy.media),
        Op::SetColourConfig {
            config: Some(config),
        } => act(config),
        _ => {}
    }
}

pub(crate) fn flush() {
    wait_for(None);
}

pub(crate) fn settle(path: &Path) {
    wait_for(Some(path.to_path_buf()));
}

fn wait_for(settled: Option<PathBuf>) {
    let Some(tx) = writer() else {
        return;
    };
    let (done, wait) = sync_channel(1);
    if tx.send(Job::Flush(settled, done)).is_ok() {
        let _ = wait.recv();
    }
}

impl JournalFile {
    pub fn append_later(&self, op: Op) {
        let job = Job::Append(self.clone(), Box::new(op));
        let job = match writer() {
            Some(tx) => match tx.send(job) {
                Ok(()) => return,
                Err(failed) => failed.0,
            },
            None => job,
        };
        if let Job::Append(file, op) = job {
            let _ = file.append(&op);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn rename(n: usize) -> Op {
        Op::RenameItem {
            id: uuid::Uuid::nil(),
            name: n.to_string(),
        }
    }

    fn names(ops: &[Op]) -> Vec<String> {
        ops.iter()
            .filter_map(|op| match op {
                Op::RenameItem { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn queued_edits_land_in_order_before_any_read_or_close() {
        let dir = tempfile::tempdir().unwrap();
        let journal = JournalFile::at_path(dir.path().join("doc").join("ops.jsonl"));
        let other = JournalFile::at_path(dir.path().join("other").join("ops.jsonl"));
        let count = DEPTH * 3;
        for n in 0..count {
            journal.append_later(rename(n));
            if n % 50 == 0 {
                other.append_later(rename(n));
            }
        }
        journal.append(&rename(count)).unwrap();
        let wanted: Vec<String> = (0..=count).map(|n| n.to_string()).collect();
        assert_eq!(names(&journal.read().unwrap()), wanted);
        assert_eq!(names(&other.read().unwrap()), ["0", "50", "100", "150"]);

        journal.append_later(rename(0));
        journal.mark_closed();
        assert!(!journal.ended_badly());
        journal.append_later(rename(1));
        assert_eq!(names(&journal.read().unwrap()), ["1"]);
        assert!(journal.ended_badly());

        journal.append_later(rename(2));
        let saved = journal.size();
        journal.append_later(rename(3));
        journal.forget(saved).unwrap();
        assert_eq!(names(&journal.read().unwrap()), ["3"]);
    }
}
