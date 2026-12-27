//! File > Run script: Lumit's own [`Host`] for `lumit_script`, and the thread
//! a script runs from.
//!
//! The thread that owns the host is the one `lumit_script::script::run` blocks, and
//! every `lumit` call the script makes comes back to it. Edits commit through
//! the project's store the way a shared project's threads do, so the
//! interface hears them as ordinary changes. This project's lock is only
//! taken inside a host call, never across one (docs/14 §1, `api::state`).
//!
//! While a script runs the interface sits behind a card with Stop on it, so
//! nothing else commits into the run's undo step.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};

use lumit_core::model::{Composition, Document, Layer, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::store::DocumentStore;
use lumit_core::time::CompTime;
use lumit_script::{
    script::RunOptions, ExportState, ExportStatus, Host, LibraryTemplate, ScriptError,
};
use uuid::Uuid;

use crate::api::{
    composition::CompositionReference, export::BridgeExportState, project::ProjectReference,
    script::BridgeScriptEvent, streams::BridgeStreamsArrival, BridgeError,
};
use crate::export::QueueRowState;

pub(crate) const MAX_SOURCE_BYTES: u64 = 16 << 20;

struct Running {
    stop: Arc<AtomicBool>,
    answer: Option<SyncSender<Option<String>>>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// Run the script at `path` on `project`, on a thread of its own, with
/// `comp` open in the Viewer and `args` as its `lumit.args`. False when one
/// is running already. `tell` hears what it does, and answers false when
/// nobody is listening.
pub(crate) fn start(
    project: ProjectReference,
    path: PathBuf,
    comp: Option<Uuid>,
    args: BTreeMap<String, String>,
    tell: impl Fn(BridgeScriptEvent) -> bool + Send + 'static,
) -> Result<bool, BridgeError> {
    let store = {
        let state = project.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        state.store.clone()
    };
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut running = RUNNING.lock().map_err(|_| BridgeError::WriteFailed)?;
        if running.is_some() {
            return Ok(false);
        }
        *running = Some(Running {
            stop: stop.clone(),
            answer: None,
        });
    }
    let run = move || {
        let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_file(project, store, &path, comp, args, stop, &tell)
        }))
        .unwrap_or_else(|_| finished(Vec::new(), "The script stopped unexpectedly.", None));
        // Free before saying so, so the next run can start straight away.
        if let Ok(mut running) = RUNNING.lock() {
            *running = None;
        }
        tell(end);
    };
    #[cfg(target_arch = "wasm32")]
    let spawned: std::io::Result<()> = {
        run();
        Ok(())
    };
    #[cfg(not(target_arch = "wasm32"))]
    let spawned = std::thread::Builder::new().name("script".into()).spawn(run);
    if spawned.is_err() {
        if let Ok(mut running) = RUNNING.lock() {
            *running = None;
        }
        return Ok(false);
    }
    Ok(true)
}

pub(crate) fn stop() {
    if let Ok(mut running) = RUNNING.lock() {
        if let Some(running) = running.as_mut() {
            running.stop.store(true, Ordering::Relaxed);
            running.answer = None;
        }
    }
}

/// Take the script's place for one request from a program driving Lumit, so
/// File > Run script waits for it, it never lands inside a script's undo
/// step, and Stop reaches it through `stop`. `None` while a script runs.
pub(crate) fn hold(stop: Arc<AtomicBool>) -> Option<Holding> {
    let mut running = RUNNING.lock().ok()?;
    if running.is_some() {
        return None;
    }
    *running = Some(Running { stop, answer: None });
    Some(Holding)
}

pub(crate) struct Holding;

impl Drop for Holding {
    fn drop(&mut self) {
        if let Ok(mut running) = RUNNING.lock() {
            *running = None;
        }
    }
}

/// The answer the running script is waiting for, or `None` when the person
/// cancelled.
pub(crate) fn answer(answer: Option<String>) {
    let waiting = RUNNING
        .lock()
        .ok()
        .and_then(|mut running| running.as_mut()?.answer.take());
    if let Some(waiting) = waiting {
        let _ = waiting.send(answer);
    }
}

fn run_file(
    project: ProjectReference,
    store: Arc<DocumentStore>,
    path: &Path,
    comp: Option<Uuid>,
    args: BTreeMap<String, String>,
    stop: Arc<AtomicBool>,
    tell: &dyn Fn(BridgeScriptEvent) -> bool,
) -> BridgeScriptEvent {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut source = String::new();
    let read = lumit_ingress::files::open(path)
        .and_then(|f| f.take(MAX_SOURCE_BYTES + 1).read_to_string(&mut source));
    if read.is_err() || source.len() as u64 > MAX_SOURCE_BYTES {
        return finished(Vec::new(), "The script could not be read.", None);
    }
    let mut host = AppHost::new(project, store, stop.clone(), tell);
    host.active = comp;
    let choose = |title: &str, extensions: &[String]| host.choose_file(title, extensions);
    let alert = |message: &str| {
        host.say(BridgeScriptEvent::Alert {
            message: message.into(),
        });
    };
    let dialog = |tree: Option<&str>| host.dialog(tree);
    let report = lumit_script::script::run(
        &host,
        &source,
        RunOptions {
            name,
            stop: stop.clone(),
            choose_file: &choose,
            path: Some(path.to_path_buf()),
            alert: Some(&alert),
            dialog: Some(&dialog),
            args,
            ..Default::default()
        },
    );
    match report.result {
        Ok(_) => BridgeScriptEvent::Finished {
            log: report.log,
            stopped: false,
            error: None,
            line: None,
        },
        Err(e) => BridgeScriptEvent::Finished {
            log: report.log,
            stopped: e.error == ScriptError::Stopped,
            error: Some(e.error.to_string()),
            line: e.line.and_then(|l| u32::try_from(l).ok()),
        },
    }
}

fn finished(log: Vec<String>, error: &str, line: Option<u32>) -> BridgeScriptEvent {
    BridgeScriptEvent::Finished {
        log,
        stopped: false,
        error: Some(error.into()),
        line,
    }
}

pub(crate) struct AppHost<'a> {
    pub(crate) project: ProjectReference,
    store: Arc<DocumentStore>,
    /// The export this run started last. Lumit exports one thing at a time.
    export: RefCell<Option<Export>>,
    queued: RefCell<Vec<Queued>>,
    groups: RefCell<BTreeMap<String, u32>>,
    jobs: Cell<u64>,
    stop: Arc<AtomicBool>,
    tell: &'a dyn Fn(BridgeScriptEvent) -> bool,
    pub(crate) active: Option<Uuid>,
}

impl<'a> AppHost<'a> {
    pub(crate) fn new(
        project: ProjectReference,
        store: Arc<DocumentStore>,
        stop: Arc<AtomicBool>,
        tell: &'a dyn Fn(BridgeScriptEvent) -> bool,
    ) -> Self {
        Self {
            project,
            store,
            export: RefCell::new(None),
            queued: RefCell::default(),
            groups: RefCell::default(),
            jobs: Cell::new(0),
            stop,
            tell,
            active: None,
        }
    }

    fn next_job(&self) -> u64 {
        let job = self.jobs.get() + 1;
        self.jobs.set(job);
        job
    }

    /// Tell the interface something: a message to show, a comp to open in
    /// the Viewer, a file to ask for. False when nobody is listening.
    fn say(&self, event: BridgeScriptEvent) -> bool {
        (self.tell)(event)
    }

    /// Ask the interface `question` and wait for the answer, which Stop also
    /// gives, as `None`.
    fn wait(&self, question: BridgeScriptEvent) -> Option<String> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let (answer, answered) = mpsc::sync_channel(1);
        {
            let mut running = RUNNING.lock().ok()?;
            // Under the lock, so a Stop cannot land between this and the wait.
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            running.as_mut()?.answer = Some(answer);
        }
        if !self.say(question) {
            return None;
        }
        answered.recv().ok().flatten()
    }

    fn choose_file(&self, title: &str, extensions: &[String]) -> Option<PathBuf> {
        self.wait(BridgeScriptEvent::ChooseFile {
            title: title.into(),
            extensions: extensions.to_vec(),
        })
        .map(PathBuf::from)
    }

    /// Show the script's window as `tree` describes it and wait for what the
    /// person does, or take it down.
    fn dialog(&self, tree: Option<&str>) -> Option<String> {
        match tree {
            Some(tree) => self.wait(BridgeScriptEvent::ShowDialog { tree: tree.into() }),
            None => {
                self.say(BridgeScriptEvent::CloseDialog);
                None
            }
        }
    }
}

struct Export {
    job: u64,
    path: PathBuf,
    cancelled: bool,
    total: u64,
}

struct Queued {
    job: u64,
    id: u32,
    path: PathBuf,
    cancelled: bool,
    total: u64,
}

/// The name of comp `comp` once `ops` are made: a row's version may export
/// a comp the ops add.
fn version_name(doc: &Document, comp: Uuid, ops: &[Op]) -> String {
    doc.comp(comp)
        .map(|c| c.name.clone())
        .or_else(|| {
            ops.iter().find_map(|op| match op {
                Op::AddItem { item, .. } => match &**item {
                    ProjectItem::Composition(c) if c.id == comp => Some(c.name.clone()),
                    _ => None,
                },
                _ => None,
            })
        })
        .unwrap_or_default()
}

pub(crate) const TEMPLATES_FOLDER: &str = "Graphics templates";

pub(crate) fn template_library() -> Vec<LibraryTemplate> {
    crate::api::template::library::list_templates()
        .into_iter()
        .map(|t| LibraryTemplate {
            name: t.name,
            group: t.group,
            path: PathBuf::from(t.path),
            id: t.id,
            version: t.version,
            width: t.width,
            height: t.height,
            seconds: t.seconds,
            controls: t.controls,
            missing_fonts: t.missing_fonts,
        })
        .collect()
}

pub(crate) fn not_saved(e: BridgeError) -> ScriptError {
    match e {
        BridgeError::EmptyName => ScriptError::BadArgs("A graphics template needs a name.".into()),
        BridgeError::ExportFailed(why) => ScriptError::Failed(why),
        _ => failed("The graphics template could not be saved."),
    }
}

pub(crate) fn name_taken(
    doc: &Document,
    comp: Uuid,
    name: &str,
    group: &str,
) -> Result<(), ScriptError> {
    let ours = doc
        .comp(comp)
        .and_then(|c| c.template())
        .and_then(|t| t.library);
    match crate::api::template::library::template_at(name.trim().to_owned(), group.to_owned()) {
        Some(there) if Some(there) != ours => Err(ScriptError::BadArgs(format!(
            "The library already has a graphics template called {}.",
            name.trim()
        ))),
        _ => Ok(()),
    }
}

pub(crate) fn not_brought(path: &Path) -> ScriptError {
    ScriptError::Failed(format!(
        "{} could not be opened as a graphics template.",
        path.display()
    ))
}

fn failed(message: &str) -> ScriptError {
    ScriptError::Failed(message.into())
}

/// A file Lumit can't read is refused rather than imported, as After Effects'
/// importFile throws for one, so a script can catch it and say which.
#[cfg(feature = "media")]
pub(crate) fn unreadable(path: &Path) -> ScriptError {
    ScriptError::Failed(format!("{} could not be read.", path.display()))
}

/// The file footage item `item` reads, found in `state` so it can be probed
/// once the project is let go.
#[cfg(feature = "media")]
pub(crate) fn footage_source(
    state: &crate::api::state::LumitBridgeState,
    item: Uuid,
) -> Option<lumit_media::sequence::MediaSource> {
    match state.store.snapshot().item(item) {
        Some(lumit_core::model::ProjectItem::Footage(f)) => {
            crate::api::footage::FootageReference::resolve_source(state, f)
        }
        _ => None,
    }
}

#[cfg(feature = "media")]
pub(crate) fn footage_info(
    source: lumit_media::sequence::MediaSource,
) -> Option<lumit_script::FootageInfo> {
    use lumit_core::time::{Duration, FrameRate, Rational};
    let info = crate::probe::held_or_probed(source)?;
    let video = info.video.as_ref();
    let runs = info.runs_as_video();
    let rate = video.filter(|_| runs).and_then(|v| {
        FrameRate::new(
            u32::try_from(v.fps_num).ok()?,
            u32::try_from(v.fps_den).ok()?,
        )
        .ok()
    });
    // A whole number of frames on the file's own rate, so 127 frames at 30
    // are 127/30 seconds exactly. Sound alone is read to the millisecond.
    let duration = match rate {
        Some(rate) => {
            let frames = (info.duration_seconds * rate.fps()).round() as i64;
            rate.time_of_frame(frames.max(1))
                .ok()
                .map(|t| Duration(t.0))
        }
        None if video.is_none() => Rational::from_f64_on_grid(info.duration_seconds, 1000)
            .ok()
            .map(Duration),
        None => None,
    };
    Some(lumit_script::FootageInfo {
        width: video.map_or(0, |v| v.width),
        height: video.map_or(0, |v| v.height),
        frame_rate: rate,
        duration,
    })
}

impl Host for AppHost<'_> {
    fn store(&self) -> &DocumentStore {
        &self.store
    }

    fn new_key_side(&self) -> lumit_core::anim::SideInterp {
        crate::api::new_keys::side()
    }

    fn path(&self) -> Option<PathBuf> {
        self.project.path().ok().flatten().map(PathBuf::from)
    }

    fn stopped(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn blender_scene(&self, path: &Path) -> Result<String, ScriptError> {
        lumit_scene::blender::to_jsx(path, &self.stop)
            .map_err(|e| ScriptError::Failed(e.to_string()))
    }

    fn press(&self, action: lumit_script::Action) -> Result<(), ScriptError> {
        crate::script_action::press(self.project.id, action, &self.stop)
    }

    fn unsaved(&self) -> Option<bool> {
        self.project.is_dirty().ok()
    }

    fn pack(
        &self,
        path: &Path,
        collect: bool,
        allowed: &dyn Fn(&Path) -> Result<(), ScriptError>,
    ) -> Result<serde_json::Value, ScriptError> {
        crate::packing::script_copy(
            self,
            path,
            collect,
            self.path().as_deref(),
            allowed,
            &self.stop,
        )
    }

    fn save(&self, path: Option<&Path>) -> Result<PathBuf, ScriptError> {
        let to = path.map(|p| p.to_string_lossy().into_owned());
        match self.project.save(to.unwrap_or_default()) {
            Ok(written) => Ok(PathBuf::from(written)),
            Err(BridgeError::NoProjectPath) => Err(ScriptError::BadArgs(
                "The project has not been saved yet, so it needs a path.".into(),
            )),
            Err(_) => Err(failed("The project could not be saved.")),
        }
    }

    fn import_footage(&self, paths: &[PathBuf]) -> Result<Vec<Uuid>, ScriptError> {
        let could_not =
            |path: &Path| ScriptError::Failed(format!("{} could not be imported.", path.display()));
        // Every file is read before any is added, so a refused one leaves
        // nothing half imported.
        let items = paths
            .iter()
            .map(|path| {
                if !path.exists() {
                    return Err(ScriptError::NotFound(format!(
                        "{} could not be found.",
                        path.display()
                    )));
                }
                let item = ProjectReference::footage_from_disk(&path.to_string_lossy())
                    .map_err(|_| could_not(path))?;
                #[cfg(feature = "media")]
                {
                    let state = self.project.state().map_err(|_| could_not(path))?;
                    // Probed outside the project's lock.
                    let source = {
                        let state = state.read().map_err(|_| could_not(path))?;
                        crate::api::footage::FootageReference::resolve_source(&state, &item)
                    };
                    if !source.is_some_and(crate::probe::reads) {
                        return Err(unreadable(path));
                    }
                }
                Ok(item)
            })
            .collect::<Result<Vec<_>, _>>()?;
        // Each file is its own commit, and the call is one undo step.
        self.store.begin_undo_group();
        let ids = items
            .into_iter()
            .zip(paths)
            .map(|(item, path)| {
                self.project
                    .file_footage(item)
                    .map(|footage| footage.id())
                    .map_err(|_| could_not(path))
            })
            .collect();
        self.store.end_undo_group();
        ids
    }

    fn footage_layers(&self, comp: &Composition, item: Uuid) -> Result<Vec<Layer>, ScriptError> {
        let state = self
            .project
            .state()
            .map_err(|_| failed("The project is closed."))?;
        // Probed first and kept, so reading the file is not done under the
        // project's lock.
        #[cfg(feature = "media")]
        {
            let source = {
                let state = state.read().map_err(|_| failed("The project is closed."))?;
                match state.store.snapshot().item(item) {
                    Some(lumit_core::model::ProjectItem::Footage(f)) => {
                        crate::api::footage::FootageReference::resolve_source(&state, f)
                    }
                    _ => None,
                }
            };
            if let Some(source) = source {
                let _ = crate::probe::ensure_probed(source);
            }
        }
        let state = state.read().map_err(|_| failed("The project is closed."))?;
        let doc = state.store.snapshot();
        let (layer, beside) = CompositionReference::footage_layers(
            &state,
            &doc,
            comp,
            item,
            false,
            false,
            BridgeStreamsArrival::First,
        )
        .map_err(|_| failed("That footage cannot be placed."))?;
        Ok(std::iter::once(layer).chain(beside).collect())
    }

    fn export_vector(
        &self,
        comp: Uuid,
        out: &Path,
        settings: &lumit_lottie::settings::Settings,
    ) -> Result<Vec<String>, ScriptError> {
        let doc = self.store().snapshot();
        let path = self.path();
        crate::vector_host::write_to(&doc, path.as_deref(), comp, settings, out)
            .map_err(ScriptError::Failed)
    }

    fn export_start(&self, comp: Uuid, out: Option<&Path>) -> Result<u64, ScriptError> {
        self.export_with(comp, out, lumit_script::ExportOptions::default())
    }

    fn save_export_preset(&self, name: &str, spec: serde_json::Value) -> Result<(), ScriptError> {
        crate::script_export::save(name, spec)
    }

    fn export_with(
        &self,
        comp: Uuid,
        out: Option<&Path>,
        options: lumit_script::ExportOptions,
    ) -> Result<u64, ScriptError> {
        let settings = crate::script_export::settings(options)?;
        let spec = crate::export::from_export_spec(&settings)
            .ok_or_else(|| failed("This build of Lumit cannot export."))?;
        let reference = CompositionReference::new(self.project.id, comp);
        let out = match out {
            Some(out) => out.to_string_lossy().into_owned(),
            None => {
                let project = self.path().ok_or_else(|| {
                    ScriptError::BadArgs(
                        "The project has not been saved yet, so the export needs a path.".into(),
                    )
                })?;
                let name = reference
                    .composition()
                    .map(|c| c.name.clone())
                    .map_err(|_| failed("That comp has gone."))?;
                let file = crate::api::export::export_preset(String::new(), name, "{comp}".into())
                    .default_name;
                project
                    .with_file_name(file)
                    .with_extension(settings.format.extension())
                    .to_string_lossy()
                    .into_owned()
            }
        };
        // Never over a file that is there already.
        let out = crate::export::with_format_extension(&out, &spec.codec);
        let out = if crate::export::taken::path_taken(&out, &spec.codec, spec.captions, &spec.also)
        {
            crate::export::taken::free_path(&out, &spec.codec, spec.captions, &spec.also)
        } else {
            out
        };
        reference
            .start_export(spec, out.clone())
            .map_err(|e| match e {
                BridgeError::ExportFailed(why) => ScriptError::Failed(why),
                BridgeError::AddonMissing => {
                    failed("The comp needs an addon that is not installed.")
                }
                _ => failed("The export could not start."),
            })?;
        let job = self.next_job();
        *self.export.borrow_mut() = Some(Export {
            job,
            path: PathBuf::from(out),
            cancelled: false,
            total: 0,
        });
        Ok(job)
    }

    // Queued as Export rows queues them, from the project as it is now, so
    // the project itself never holds a row's version.
    fn export_version(
        &self,
        comp: Uuid,
        ops: Vec<Op>,
        out: &Path,
    ) -> Result<(u64, PathBuf), ScriptError> {
        let spec = crate::export::from_export_spec(&lumit_render::export::ExportSpec::default())
            .ok_or_else(|| failed("This build of Lumit cannot export."))?;
        let doc = self.store.snapshot();
        if !lumit_render::decode::addon_needs(&doc).is_empty() {
            return Err(failed("The comp needs an addon that is not installed."));
        }
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir).map_err(|e| {
                ScriptError::Failed(format!("{} could not be made: {e}.", dir.display()))
            })?;
        }
        // Never over a file that is there already.
        let path = crate::export::with_format_extension(&out.to_string_lossy(), &spec.codec);
        let path =
            if crate::export::taken::path_taken(&path, &spec.codec, spec.captions, &spec.also) {
                crate::export::taken::free_path(&path, &spec.codec, spec.captions, &spec.also)
            } else {
                path
            };
        let name = version_name(&doc, comp, &ops);
        let group = *self
            .groups
            .borrow_mut()
            .entry(name.clone())
            .or_insert_with(|| crate::export::queue_group(name.clone(), true));
        let id = crate::export::queue_add_version(doc, comp, name, &spec, &path, ops, group)
            .map_err(ScriptError::Failed)?;
        crate::export::queue_start();
        let job = self.next_job();
        let path = PathBuf::from(path);
        self.queued.borrow_mut().push(Queued {
            job,
            id,
            path: path.clone(),
            cancelled: false,
            total: 0,
        });
        Ok((job, path))
    }

    fn template_library(&self) -> Vec<LibraryTemplate> {
        template_library()
    }

    fn template_bring(&self, path: &Path) -> Result<Uuid, ScriptError> {
        self.project
            .place_template(path.to_string_lossy().into_owned(), TEMPLATES_FOLDER.into())
            .map(|comp| comp.id)
            .map_err(|_| not_brought(path))
    }

    fn template_save(
        &self,
        comp: Uuid,
        name: &str,
        group: &str,
        pack_fonts: bool,
    ) -> Result<PathBuf, ScriptError> {
        name_taken(&self.store().snapshot(), comp, name, group)?;
        CompositionReference::new(self.project.id, comp)
            .save_template(name.into(), group.into(), pack_fonts)
            .map(PathBuf::from)
            .map_err(not_saved)
    }

    fn export_status(&self, job: u64) -> Result<ExportStatus, ScriptError> {
        if let Some(queued) = self.queued.borrow_mut().iter_mut().find(|q| q.job == job) {
            let row = crate::export::queue_list()
                .into_iter()
                .find(|row| row.id == queued.id);
            let (state, done, message) = match row.map(|row| row.state) {
                Some(QueueRowState::Waiting) => (ExportState::Running, 0, None),
                Some(QueueRowState::Running { frame, total, .. }) => {
                    queued.total = total;
                    (ExportState::Running, frame, None)
                }
                Some(QueueRowState::Done { .. }) => (ExportState::Done, queued.total, None),
                None => (ExportState::Cancelled, 0, None),
                Some(QueueRowState::Failed(_)) if queued.cancelled => {
                    (ExportState::Cancelled, 0, None)
                }
                Some(QueueRowState::Failed(why)) => (ExportState::Failed, 0, Some(why)),
            };
            return Ok(ExportStatus {
                state,
                done,
                total: queued.total,
                path: queued.path.clone(),
                message,
            });
        }
        let mut export = self.export.borrow_mut();
        let export = export
            .as_mut()
            .filter(|e| e.job == job)
            .ok_or_else(|| ScriptError::NotFound(format!("There is no export {job}.")))?;
        let (state, done, message) = match crate::api::export::export_poll() {
            BridgeExportState::Idle => (ExportState::Running, 0, None),
            BridgeExportState::Running { frame, total, .. } => {
                export.total = total;
                (ExportState::Running, frame, None)
            }
            BridgeExportState::Done { path } => {
                export.path = PathBuf::from(path);
                (ExportState::Done, export.total, None)
            }
            BridgeExportState::Failed { .. } if export.cancelled => {
                (ExportState::Cancelled, 0, None)
            }
            BridgeExportState::Failed { error } => (ExportState::Failed, 0, Some(error)),
        };
        Ok(ExportStatus {
            state,
            done,
            total: export.total,
            path: export.path.clone(),
            message,
        })
    }

    fn export_cancel(&self, job: u64) -> Result<(), ScriptError> {
        if let Some(queued) = self.queued.borrow_mut().iter_mut().find(|q| q.job == job) {
            queued.cancelled = true;
            crate::export::queue_cancel(queued.id);
            return Ok(());
        }
        let mut export = self.export.borrow_mut();
        let export = export
            .as_mut()
            .filter(|e| e.job == job)
            .ok_or_else(|| ScriptError::NotFound(format!("There is no export {job}.")))?;
        export.cancelled = true;
        crate::api::export::export_cancel();
        Ok(())
    }

    // On the script's own thread, from a snapshot, so the project's lock is
    // not held while it renders.
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    fn export_frame(
        &self,
        comp: Uuid,
        frame: u64,
        out: &Path,
        options: lumit_script::FrameOptions,
    ) -> Result<(u32, u32), ScriptError> {
        if crate::export::export_running() {
            return Err(failed("Another export is still running."));
        }
        crate::script_export::frame(self.store.snapshot(), comp, frame, out, options, &self.stop)
    }

    fn render_frame(
        &self,
        comp: Uuid,
        frame: u64,
        scale: f32,
        out: &Path,
    ) -> Result<(u32, u32), ScriptError> {
        crate::render::save_frame(&self.store.snapshot(), comp, frame, scale, out, &self.stop)
            .map_err(ScriptError::Failed)
    }

    fn open_comp(&self, comp: Uuid) -> Result<bool, ScriptError> {
        Ok(self.say(BridgeScriptEvent::OpenComp {
            comp: CompositionReference::new(self.project.id, comp),
        }))
    }

    fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    fn active_comp(&self) -> Option<Uuid> {
        self.active
    }

    fn source_length(&self, comp: Uuid, layer: &Layer) -> Option<lumit_core::time::Duration> {
        crate::api::layer::LayerReference::new(self.project.id, comp, layer.id).source_length(layer)
    }

    fn follow_copies(&self, doc: &Document, comp: &Composition, ops: &mut [Op]) {
        lumit_render::passes::follow_link_copies(doc, comp, ops);
    }

    fn source_size(&self, comp: Uuid, layer: &Layer) -> Option<(u32, u32)> {
        crate::api::layer::LayerReference::new(self.project.id, comp, layer.id).source_size(layer)
    }

    // Probed outside the project's lock, as placing footage is.
    #[cfg(feature = "media")]
    fn footage_info(&self, item: Uuid) -> Option<lumit_script::FootageInfo> {
        let state = self.project.state().ok()?;
        let source = footage_source(&*state.read().ok()?, item)?;
        footage_info(source)
    }

    fn model_file(&self, item: Uuid) -> Result<lumit_script::ModelFile, ScriptError> {
        crate::script_models::model_file(&self.store().snapshot(), item)
    }

    fn model_rows(
        &self,
        doc: &lumit_core::model::Document,
        layer: &Layer,
    ) -> Result<lumit_script::ModelRows, ScriptError> {
        crate::script_models::model_rows(doc, layer)
    }

    fn model_kind(
        &self,
        doc: &lumit_core::model::Document,
        layer: &Layer,
        rows: lumit_script::ModelRows,
    ) -> Result<lumit_core::model::LayerKind, ScriptError> {
        crate::script_models::model_kind(doc, layer, rows)
    }

    fn first_lights(&self, comp: &Composition) -> Vec<Layer> {
        crate::script_models::first_lights(comp)
    }

    fn colour_config(&self, path: &Path) -> Result<lumit_core::model::MediaRef, ScriptError> {
        crate::script_models::colour_config(self.path().as_deref(), path)
    }

    fn parent_ops(
        &self,
        comp: Uuid,
        layer: Uuid,
        parent: Option<Uuid>,
        at: CompTime,
    ) -> Vec<lumit_core::ops::Op> {
        let doc = self.store().snapshot();
        lumit_render::build::parent_ops(&doc, comp, layer, parent, at.0.to_f64())
    }
}

const MAX_LISTED: usize = 500;
const MAX_DEPTH: usize = 4;

/// The `.js` and `.jsx` files in `folder` and the folders inside it, as paths
/// under it with `/` between the parts. Each folder's names are in order, with
/// its folders among its files. Hidden ones are left out.
pub(crate) fn list(folder: &Path) -> Vec<String> {
    fn walk(folder: &Path, under: &str, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        let mut names: Vec<(String, PathBuf)> = entries
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(name, _)| !name.starts_with('.'))
            .collect();
        names.sort_by_cached_key(|(name, _)| name.to_lowercase());
        for (name, path) in names {
            if out.len() >= MAX_LISTED {
                return;
            }
            let at = format!("{under}{name}");
            if path.is_dir() {
                if depth < MAX_DEPTH {
                    walk(&path, &format!("{at}/"), depth + 1, out);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("js") || e.eq_ignore_ascii_case("jsx"))
            {
                out.push(at);
            }
        }
    }
    let mut out = Vec::new();
    walk(folder, "", 1, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::api::state::LumitBridgeState;

    // Stop pressed while a script waits for a file, or in its window, must
    // end the run, not leave it waiting for an answer that never comes. One
    // test, as only one script runs at a time.
    #[test]
    #[allow(clippy::expect_used)]
    fn stop_ends_a_script_waiting_for_a_file_or_in_its_window() {
        let dir = tempfile::tempdir().expect("temp dir");
        for (name, script) in [
            (
                "wait.js",
                "lumit.chooseFile(\"Pick\", [\"json\"]);\nwhile (true) {}\n",
            ),
            (
                "window.jsx",
                "var w = new Window(\"dialog\", \"Options\");\nw.show();\nwhile (true) {}\n",
            ),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, script).expect("script written");
            let project = LumitBridgeState::new_project(None).expect("a new project");
            let (heard, hearing) = mpsc::channel();
            let started = start(project, path, None, BTreeMap::new(), move |event| {
                heard.send(event).is_ok()
            })
            .expect("started");
            assert!(started);
            let wait = Duration::from_secs(20);
            let asked = hearing.recv_timeout(wait).expect("asked");
            assert!(
                matches!(
                    asked,
                    BridgeScriptEvent::ChooseFile { .. } | BridgeScriptEvent::ShowDialog { .. }
                ),
                "{asked:?}"
            );
            stop();
            let ended = loop {
                match hearing.recv_timeout(wait).expect("the run ended") {
                    BridgeScriptEvent::CloseDialog => {}
                    ended => break ended,
                }
            };
            assert!(
                matches!(ended, BridgeScriptEvent::Finished { stopped: true, .. }),
                "{ended:?}"
            );
        }
    }
}
