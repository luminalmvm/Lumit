use super::{slot, BridgeExportSpec, Item, ItemState, Run, Source, Uuid};
use lumit_core::{model::Document, ops::Op};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::Path;
use std::sync::{mpsc, Arc, OnceLock};

#[derive(Serialize, Deserialize)]
struct Saved {
    documents: Vec<Arc<Document>>,
    groups: Vec<(u32, String, bool)>,
    jobs: Vec<Job>,
}

#[derive(Serialize, Deserialize)]
struct Job {
    document: usize,
    comp: Uuid,
    comp_name: String,
    spec: BridgeExportSpec,
    path: String,
    state: ItemState,
    paused: bool,
    version: Vec<Op>,
    group: Option<u32>,
}

impl Saved {
    fn capture(run: &Run) -> Self {
        let mut documents = Vec::new();
        let mut jobs = Vec::new();
        for item in &run.queue {
            let Source::Document(doc) = &item.source else {
                continue;
            };
            let document = documents
                .iter()
                .position(|d| Arc::ptr_eq(d, doc))
                .unwrap_or_else(|| {
                    documents.push(doc.clone());
                    documents.len() - 1
                });
            jobs.push(Job {
                document,
                comp: item.comp,
                comp_name: item.comp_name.clone(),
                spec: item.spec.clone(),
                path: item.out_path.clone(),
                state: item.state.clone(),
                paused: item.paused,
                version: item.version.clone(),
                group: item.group,
            });
        }
        let groups = run
            .groups
            .iter()
            .filter(|(id, _, _)| jobs.iter().any(|j| j.group == Some(*id)))
            .cloned()
            .collect();
        Self {
            documents,
            jobs,
            groups,
        }
    }

    fn install(self, run: &mut Run) -> bool {
        if self.jobs.iter().any(|j| {
            self.documents
                .get(j.document)
                .and_then(|d| d.comp(j.comp))
                .is_none()
        }) {
            return false;
        }
        let mut groups = std::collections::BTreeMap::new();
        for (old, name, enabled) in self.groups {
            groups.insert(old, run.next_id);
            run.groups.push((run.next_id, name, enabled));
            run.next_id += 1;
        }
        for job in self.jobs {
            let interrupted = matches!(job.state, ItemState::Running);
            run.queue.push(Item {
                id: run.next_id,
                relinks: Vec::new(),
                comp_name: job.comp_name,
                source: Source::Document(self.documents[job.document].clone()),
                comp: job.comp,
                spec: job.spec,
                out_path: job.path,
                state: if interrupted {
                    ItemState::Waiting
                } else {
                    job.state
                },
                paused: interrupted || job.paused,
                armed: false,
                started: None,
                version: job.version,
                group: job.group.and_then(|id| groups.get(&id).copied()),
            });
            run.next_id += 1;
        }
        true
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let pending = path.with_extension("tmp");
        let mut writer = BufWriter::new(File::create(&pending)?);
        serde_json::to_writer(&mut writer, self)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        std::fs::rename(pending, path)
    }
}

type Request = Option<mpsc::SyncSender<bool>>;
static WRITER: OnceLock<mpsc::SyncSender<Request>> = OnceLock::new();

pub(super) fn changed() {
    if let Some(writer) = WRITER.get() {
        let _ = writer.try_send(None);
    }
}

pub(crate) fn flush() -> bool {
    let Some(writer) = WRITER.get() else {
        return false;
    };
    let (tx, rx) = mpsc::sync_channel(1);
    writer.send(Some(tx)).is_ok() && rx.recv().unwrap_or(false)
}

pub(crate) fn restore() -> bool {
    let Some(dir) = lumit_project::library_home::delivery_dir() else {
        return false;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let Ok(owner) = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("queue.lock"))
    else {
        return false;
    };
    if owner.try_lock().is_err() {
        return false;
    }
    let path = dir.join("queue-v1.json");
    match File::open(&path) {
        Ok(file) => {
            let Ok(saved) = serde_json::from_reader::<_, Saved>(BufReader::new(file)) else {
                return false;
            };
            let mut run = slot().lock().unwrap_or_else(|e| e.into_inner());
            if run.running || !saved.install(&mut run) {
                return false;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    let (tx, rx) = mpsc::sync_channel::<Request>(1);
    let worker = std::thread::Builder::new()
        .name("export-history".into())
        .spawn(move || {
            let _owner = owner;
            while let Ok(reply) = rx.recv() {
                let snapshot = Saved::capture(&slot().lock().unwrap_or_else(|e| e.into_inner()));
                let saved = snapshot.write(&path).is_ok();
                if let Some(reply) = reply {
                    let _ = reply.send(saved);
                }
            }
        });
    worker.is_ok() && WRITER.set(tx).is_ok()
}
