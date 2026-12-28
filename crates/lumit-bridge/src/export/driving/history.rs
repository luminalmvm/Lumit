use super::{slot, BridgeExportSpec, Item, ItemState, Run, Source, Uuid};
use lumit_core::{model::Document, ops::Op};
use lumit_render::export::resume::folder::clear_left;
use lumit_render::retained::ExportAnalyses;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, OnceLock};

const QUEUE: &str = "queue-v1.json";
const UNREADABLE: &str = "queue-v1.unreadable.json";
const SNAPSHOT: &str = ".queued.lum";

type Group = (u32, String, bool);

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    groups: Vec<Group>,
    jobs: Vec<Value>,
}

#[derive(Serialize, Deserialize)]
struct Job {
    #[serde(default)]
    document: String,
    comp: Uuid,
    comp_name: String,
    spec: BridgeExportSpec,
    path: String,
    state: ItemState,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    version: Vec<Op>,
    #[serde(default)]
    group: Option<u32>,
}

#[derive(Default)]
struct Queue {
    groups: Vec<Group>,
    jobs: Vec<(Arc<Document>, Job)>,
}

impl Queue {
    fn capture(run: &Run) -> Self {
        let mut jobs = Vec::new();
        for item in &run.queue {
            let Source::Document(doc) = &item.source else {
                continue;
            };
            if matches!(item.state, ItemState::Done { .. }) {
                continue;
            }
            let job = Job {
                document: String::new(),
                comp: item.comp,
                comp_name: item.comp_name.clone(),
                spec: item.spec.clone(),
                path: item.out_path.clone(),
                state: item.state.clone(),
                paused: item.paused,
                version: item.version.clone(),
                group: item.group,
            };
            jobs.push((doc.clone(), job));
        }
        let groups = run
            .groups
            .iter()
            .filter(|(id, _, _)| jobs.iter().any(|(_, j)| j.group == Some(*id)))
            .cloned()
            .collect();
        Self { groups, jobs }
    }

    fn install(self, run: &mut Run) -> BTreeSet<PathBuf> {
        let mut stopped = BTreeSet::new();
        let mut groups = BTreeMap::new();
        for (old, name, enabled) in self.groups {
            groups.insert(old, run.next_id);
            run.groups.push((run.next_id, name, enabled));
            run.next_id += 1;
        }
        for (doc, job) in self.jobs {
            let interrupted = matches!(job.state, ItemState::Running);
            if interrupted {
                stopped.extend(Path::new(&job.path).parent().map(Path::to_path_buf));
            }
            run.queue.push(Item {
                id: run.next_id,
                relinks: Vec::new(),
                kept: Some(ExportAnalyses::on_disk(crate::closing::shares_items)),
                comp_name: job.comp_name,
                source: Source::Document(doc),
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
        stopped
    }
}

struct Store {
    dir: PathBuf,
    held: Vec<(Arc<Document>, String)>,
}

impl Store {
    fn load(&mut self) -> Queue {
        let path = self.dir.join(QUEUE);
        let read = File::open(&path)
            .and_then(|file| Ok(serde_json::from_reader::<_, Saved>(BufReader::new(file))?));
        let saved = match read {
            Ok(saved) => saved,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    let _ = std::fs::rename(&path, self.dir.join(UNREADABLE));
                }
                return Queue::default();
            }
        };
        let mut jobs = Vec::new();
        for job in saved.jobs {
            let Ok(job) = serde_json::from_value::<Job>(job) else {
                continue;
            };
            if let Some(doc) = self.document(&job.document) {
                if doc.comp(job.comp).is_some() {
                    jobs.push((doc, job));
                }
            }
        }
        Queue {
            groups: saved.groups,
            jobs,
        }
    }

    fn document(&mut self, name: &str) -> Option<Arc<Document>> {
        if let Some((doc, _)) = self.held.iter().find(|(_, held)| held == name) {
            return Some(doc.clone());
        }
        let (doc, _) = lumit_project::open(&self.dir.join(Path::new(name).file_name()?)).ok()?;
        let doc = Arc::new(doc);
        self.held.push((doc.clone(), name.to_owned()));
        Some(doc)
    }

    fn save(&mut self, queue: Queue) -> Result<(), String> {
        let Queue { groups, jobs } = queue;
        self.held
            .retain(|(held, _)| jobs.iter().any(|(doc, _)| Arc::ptr_eq(doc, held)));
        let mut saved = Saved {
            groups,
            jobs: Vec::with_capacity(jobs.len()),
        };
        for (doc, mut job) in jobs {
            job.document = self.snapshot(&doc)?;
            let job = serde_json::to_value(job).map_err(|e| e.to_string())?;
            saved.jobs.push(job);
        }
        write(&self.dir.join(QUEUE), &saved).map_err(|e| e.to_string())?;
        self.tidy();
        Ok(())
    }

    fn snapshot(&mut self, doc: &Arc<Document>) -> Result<String, String> {
        if let Some((_, name)) = self.held.iter().find(|(held, _)| Arc::ptr_eq(held, doc)) {
            return Ok(name.clone());
        }
        let name = format!("{}{SNAPSHOT}", Uuid::now_v7());
        lumit_project::save(doc, &self.dir.join(&name)).map_err(|e| e.to_string())?;
        self.held.push((doc.clone(), name.clone()));
        Ok(name)
    }

    fn tidy(&self) {
        for file in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = file.file_name();
            let name = name.to_string_lossy();
            let snapshot = name
                .strip_prefix('.')
                .and_then(|temp| temp.rsplit_once(".tmp-"))
                .filter(|(_, pid)| pid.parse::<u32>().is_ok())
                .map_or(name.as_ref(), |(file, _)| file);
            let ours = snapshot
                .strip_suffix(SNAPSHOT)
                .is_some_and(|id| Uuid::try_parse(id).is_ok());
            if ours && !self.held.iter().any(|(_, held)| *held == name) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

fn write(path: &Path, saved: &Saved) -> io::Result<()> {
    let pending = path.with_extension("tmp");
    let mut writer = BufWriter::new(File::create(&pending)?);
    serde_json::to_writer(&mut writer, saved)?;
    writer.flush()?;
    writer.get_ref().sync_all()?;
    drop(writer);
    lumit_ingress::files::rename(&pending, path)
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
    let mut store = Store {
        dir,
        held: Vec::new(),
    };
    let queue = store.load();
    let stopped = queue.install(&mut slot().lock().unwrap_or_else(|e| e.into_inner()));
    let (tx, rx) = mpsc::sync_channel::<Request>(1);
    let worker = std::thread::Builder::new()
        .name("export-history".into())
        .spawn(move || {
            let _owner = owner;
            while let Ok(reply) = rx.recv() {
                let queue = Queue::capture(&slot().lock().unwrap_or_else(|e| e.into_inner()));
                let saved = store.save(queue).is_ok();
                if let Some(reply) = reply {
                    let _ = reply.send(saved);
                }
            }
        });
    let saving = worker.is_ok() && WRITER.set(tx).is_ok();
    for folder in stopped {
        clear_left(&folder);
    }
    saving
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
