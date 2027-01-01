use super::{slot, BridgeExportSpec, ItemState, Source, Uuid};
use crate::api::export::session::BridgeExportPart;
use crate::export::first_file;
use lumit_core::model::{Document, MediaRef, ProjectItem};
use std::collections::HashMap;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, OnceLock, Weak};
use std::time::Duration;
use web_time::Instant;

const FILES_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Facts {
    pub stamp: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames: u64,
    pub ended: u64,
    pub project: Uuid,
    pub finished: Vec<String>,
    pub failed: Vec<String>,
    #[serde(skip)]
    pub known: bool,
    #[serde(skip)]
    pub edited: bool,
    #[serde(skip)]
    pub missing: bool,
    #[serde(skip)]
    pub earlier: bool,
}

impl Facts {
    pub(super) fn partly(&self, state: &ItemState) -> Option<BridgeExportPart> {
        let failed = matches!(state, ItemState::Failed(_));
        (failed && !self.finished.is_empty()).then(|| BridgeExportPart {
            finished: self.finished.clone(),
            failed: self.failed.clone(),
        })
    }

    pub(super) fn read(
        &mut self,
        doc: &Document,
        comp: Uuid,
        spec: &BridgeExportSpec,
        alone: bool,
    ) {
        let Some(scene) = doc.comp(comp) else {
            return;
        };
        let or = |asked: u32, own: u32| if asked == 0 { own } else { asked };
        self.known = true;
        self.project = doc.id;
        self.width = or(spec.width, scene.width);
        self.height = or(spec.height, scene.height);
        self.fps = if spec.fps > 0.0 {
            spec.fps
        } else {
            scene.frame_rate.fps()
        };
        self.frames = crate::export::to_export_spec(spec, scene.width, scene.height)
            .map_or(0, |spec| {
                lumit_render::export::frame_total(scene, &spec) as u64
            });
        if alone {
            self.stamp = stamp(doc, comp);
        }
    }

    fn is_of(&self, doc: &Document) -> bool {
        self.project.is_nil() || self.project == doc.id
    }
}

pub(super) fn now() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |at| at.as_secs())
}

fn stamp(doc: &Document, comp: Uuid) -> String {
    let mut all = blake3::Hasher::new();
    let mut out = BufWriter::new(&mut all);
    for scene in lumit_core::edits::reached_comps(doc, comp)
        .into_iter()
        .filter_map(|id| doc.comp(id))
    {
        add(&mut out, scene);
    }
    let used = lumit_core::edits::reached_items(doc, comp);
    for item in doc.items.iter().filter(|item| used.contains(&item.id())) {
        match item {
            ProjectItem::Footage(f) => add(
                &mut out,
                &(
                    f.id,
                    file_of(&f.media),
                    &f.colour_space,
                    &f.sequence,
                    &f.source_layer,
                    &f.interpretation,
                ),
            ),
            ProjectItem::Solid(solid) => add(&mut out, solid),
            ProjectItem::Folder(_) | ProjectItem::Composition(_) => {}
        }
    }
    add(
        &mut out,
        &(
            &doc.anti_aliasing,
            &doc.colour_depth,
            doc.colour_mixing,
            &doc.graph_room,
            doc.colour.config.as_ref().map(file_of),
            &doc.colour.working_space,
        ),
    );
    drop(out);
    all.finalize().to_hex().to_string()
}

fn add(out: &mut impl Write, value: &impl serde::Serialize) {
    let _ = serde_json::to_writer(out, value);
}

fn file_of(media: &MediaRef) -> String {
    media.fingerprint.as_ref().map_or_else(
        || {
            let path = media.relative_path.replace('\\', "/");
            path.rsplit('/').next().unwrap_or_default().to_owned()
        },
        |print| print.head_tail_hash.clone(),
    )
}

struct Row {
    id: u32,
    comp: Uuid,
    doc: Option<Arc<Document>>,
    spec: Option<BridgeExportSpec>,
    alone: bool,
    file: Option<PathBuf>,
    facts: Facts,
}

type Stamps = HashMap<Uuid, (Weak<Document>, String)>;

pub(super) fn look() {
    static ASK: OnceLock<mpsc::SyncSender<()>> = OnceLock::new();
    if cfg!(any(test, target_arch = "wasm32")) {
        return;
    }
    let ask = ASK.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("export-facts".into())
            .spawn(move || watch(&rx));
        tx
    });
    let _ = ask.try_send(());
}

fn watch(asked: &mpsc::Receiver<()>) {
    let mut stamps = Stamps::new();
    let mut looked: Option<Instant> = None;
    while asked.recv().is_ok() {
        let files = looked.is_none_or(|at| at.elapsed() >= FILES_EVERY);
        if files {
            looked = Some(Instant::now());
        }
        pass(&mut stamps, files);
    }
}

fn pass(stamps: &mut Stamps, files: bool) {
    let mut rows = rows(files);
    stamps.retain(|comp, _| rows.iter().any(|row| row.comp == *comp));
    if rows.is_empty() {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if files {
        super::carry::look_again();
    }
    let open = open_documents();
    for row in &mut rows {
        if let (Some(spec), Some(doc)) = (&row.spec, &row.doc) {
            row.facts.read(doc, row.comp, spec, row.alone);
        }
        if let Some(file) = &row.file {
            row.facts.missing = !lumit_media::exists(file);
        }
        let current =
            (open.iter()).find(|doc| row.facts.is_of(doc) && doc.comp(row.comp).is_some());
        row.facts.edited = row.alone
            && !row.facts.stamp.is_empty()
            && current.is_some_and(|doc| {
                !row.doc.as_ref().is_some_and(|was| Arc::ptr_eq(was, doc))
                    && stamp_now(stamps, doc, row.comp) != row.facts.stamp
            });
    }
    write_back(rows);
}

fn stamp_now(stamps: &mut Stamps, doc: &Arc<Document>, comp: Uuid) -> String {
    match stamps.get(&comp) {
        Some((of, stamp)) if std::ptr::eq(of.as_ptr(), Arc::as_ptr(doc)) => stamp.clone(),
        _ => {
            let stamp = stamp(doc, comp);
            stamps.insert(comp, (Arc::downgrade(doc), stamp.clone()));
            stamp
        }
    }
}

fn rows(files: bool) -> Vec<Row> {
    let guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    guard
        .queue
        .iter()
        .filter(|item| !matches!(item.source, Source::Job { .. }))
        .map(|item| {
            let doc = match &item.source {
                Source::Document(doc) => Some(doc.clone()),
                _ => None,
            };
            let done = matches!(item.state, ItemState::Done { .. });
            Row {
                id: item.id,
                comp: item.comp,
                doc,
                spec: (!item.facts.known).then(|| item.spec.clone()),
                alone: item.group.is_none(),
                file: (files && done).then(|| first_file(&item.out_path, &item.spec.codec)),
                facts: item.facts.clone(),
            }
        })
        .collect()
}

fn open_documents() -> Vec<Arc<Document>> {
    crate::api::state::lookup::open()
        .iter()
        .filter_map(|project| Some(project.read().ok()?.store.snapshot()))
        .collect()
}

fn write_back(rows: Vec<Row>) {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    for row in rows {
        let Some(item) = guard.queue.iter_mut().find(|item| item.id == row.id) else {
            continue;
        };
        let same = match (&item.source, &row.doc) {
            (Source::Document(now), Some(was)) => Arc::ptr_eq(now, was),
            (source, was) => was.is_none() && matches!(source, Source::Finished),
        };
        let stale = match &row.spec {
            Some(spec) => *spec != item.spec,
            None => !item.facts.known,
        };
        if !same || stale {
            continue;
        }
        item.facts = Facts {
            ended: item.facts.ended,
            earlier: item.facts.earlier,
            finished: std::mem::take(&mut item.facts.finished),
            failed: std::mem::take(&mut item.facts.failed),
            ..row.facts
        };
    }
}

pub(super) fn current(facts: &Facts, comp: Uuid) -> Option<Arc<Document>> {
    open_documents()
        .into_iter()
        .find(|doc| facts.is_of(doc) && doc.comp(comp).is_some())
}

#[cfg(all(test, feature = "media"))]
pub(crate) fn pass_for_test() {
    pass(&mut Stamps::new(), true);
}
