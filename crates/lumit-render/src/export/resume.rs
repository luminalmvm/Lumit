use super::*;
use crate::retained::ExportAnalyses;
use lumit_core::model::Composition;
use lumit_media::encode::{
    prefix::{Prefix, Settings},
    sequence_frame_path,
};
use std::path::Path;
use std::sync::Mutex;

pub mod blame;
pub mod folder;
mod left;

use folder::Folder;
pub use left::Left;

pub const NO_ROOM: &str = "there is no room to carry on";
const NO_FOLDER: &str = "the folder is missing";

pub type FreeSpace = fn(&Path) -> Option<u64>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Preparing,
    Checking,
    Mixing,
    Reusing,
    Exporting,
    Finalising,
}

#[derive(Clone, Copy, Default)]
pub struct Activity {
    pub phase: Phase,
    pub first: usize,
    pub end: usize,
    pub rate: f64,
    pub previous: usize,
    pub kept: usize,
    pub revision: u32,
    pub mixing: bool,
}

#[derive(Default)]
pub(super) struct Control {
    state: Mutex<Request>,
    pending: AtomicBool,
}

#[derive(Default)]
struct Request {
    done: bool,
    restart: bool,
    activity: Activity,
    doc: Option<(Arc<Document>, Arc<ExportAnalyses>)>,
    folder: Option<PathBuf>,
    room: Option<FreeSpace>,
    left: Option<Left>,
    blame: Option<blame::Blame>,
    landed: folder::Landed,
}

impl Control {
    fn land(&self, folder: Folder, chosen: &Path, files: &[out::File]) -> Result<(), String> {
        let wrote = out::verdict(files);
        let (mut landed, moved) = folder.deliver(chosen);
        let missing = files.iter().filter(|(_, wrote)| wrote.is_err());
        let missing =
            missing.filter_map(|(path, _)| Some(chosen.with_file_name(path.file_name()?)));
        landed.failed.extend(missing);
        if let Ok(mut state) = self.state.lock() {
            state.landed = landed;
        }
        match (wrote, moved) {
            (Err(wrote), Err(moved)) => Err(format!("{wrote}; {moved}")),
            (wrote, moved) => wrote.and(moved),
        }
    }

    fn leave(&self, left: Option<Left>, blame: Option<blame::Blame>) {
        if let Ok(mut state) = self.state.lock() {
            state.done = true;
            state.left = left;
            state.blame = blame;
        }
    }

    fn writes_in(&self, folder: &Folder) {
        if let Ok(mut state) = self.state.lock() {
            state.folder = Some(folder.path().to_path_buf());
        }
    }

    fn update(&self, change: impl FnOnce(&mut Activity)) {
        if let Ok(mut state) = self.state.lock() {
            if state.doc.is_none() {
                change(&mut state.activity);
            }
        }
    }
}

impl ExportHandle {
    pub fn activity(&self) -> Activity {
        self.control
            .state
            .lock()
            .map(|state| state.activity)
            .unwrap_or_default()
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.control.state.lock().ok()?.folder.take()
    }

    pub fn left(&self) -> Option<Left> {
        self.control.state.lock().ok()?.left.take()
    }

    pub fn landed(&self) -> folder::Landed {
        let state = self.control.state.lock();
        state.map_or_else(
            |_| Default::default(),
            |mut state| std::mem::take(&mut state.landed),
        )
    }

    pub fn blame(&self) -> Option<blame::Blame> {
        self.control.state.lock().ok()?.blame
    }

    pub fn restart_with(&self, doc: Arc<Document>) -> bool {
        self.revise(doc, true, None)
    }

    pub fn resume_with(&self, doc: Arc<Document>, room: Option<FreeSpace>) -> bool {
        self.revise(doc, false, room)
    }

    fn revise(&self, doc: Arc<Document>, restart: bool, room: Option<FreeSpace>) -> bool {
        let analyses = ExportAnalyses::current(&doc);
        let Ok(mut state) = self.control.state.lock() else {
            return false;
        };
        if state.done || state.doc.is_some() || self.cancel.load(Ordering::Relaxed) {
            return false;
        }
        state.restart = restart;
        state.room = room;
        state.folder = None;
        state.activity.phase = if restart {
            Phase::Preparing
        } else {
            Phase::Checking
        };
        state.doc = Some((doc, analyses));
        self.control.pending.store(true, Ordering::Release);
        drop(state);
        self.hold(false);
        true
    }
}

pub(super) struct Completed {
    folder: Folder,
    paths: Vec<PathBuf>,
    document: Arc<Document>,
    analyses: Option<Arc<ExportAnalyses>>,
    span: frame::Span,
    written: usize,
    settings: Vec<Option<Settings>>,
    sources: Sources,
}

pub(super) struct Pass<'a> {
    control: &'a Control,
    old: Option<Completed>,
    current: Option<Completed>,
    folder: Option<Folder>,
    room: Option<FreeSpace>,
    left: bool,
    into: &'a Path,
    path: PathBuf,
    stills: Vec<(PathBuf, PathBuf)>,
    incompatible: bool,
    pub(super) lost: Option<usize>,
    pub(super) skip: usize,
    pub(super) written: usize,
}

type Sources = Vec<(PathBuf, Option<(u64, std::time::SystemTime)>)>;

fn sources(doc: &Document, comp: &Composition) -> Sources {
    let mut list = Vec::new();
    for id in lumit_core::model::comp_footage_items(doc, comp) {
        if let Some(ProjectItem::Footage(f)) = doc.item(id) {
            let src = crate::headless::footage_source(f);
            list.push((crate::headless::footage_path(f), src.stamp));
            if let Some(proxy) = doc.proxy_in_use(id) {
                let path = crate::headless::media_path(proxy);
                list.push((path.clone(), file_stamp(&path)));
            }
        }
    }
    list
}

fn file_stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let path = lumit_core::connections::target(path)?;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

fn probes(doc: &Document, comp: &Composition) -> HashMap<Uuid, crate::source::SourceProbe> {
    use crate::headless::footage_source;
    use crate::headless::probing::{probe_item, seen};
    let mut map = HashMap::new();
    for id in lumit_core::model::comp_footage_items(doc, comp) {
        if let Some(ProjectItem::Footage(f)) = doc.item(id) {
            let src = footage_source(f);
            map.insert(id, seen(Some(&probe_item(&src))));
        }
    }
    map
}

impl Completed {
    fn unchanged(
        &self,
        doc: &Arc<Document>,
        comp: &Composition,
        span: &frame::Span,
        spec: &ExportSpec,
        stop: &dyn Fn() -> bool,
    ) -> usize {
        let Some(old) = self.document.comp(comp.id) else {
            return 0;
        };
        if self.span.first != span.first
            || self.span.out_fps != span.out_fps
            || self.span.fps != span.fps
            || (old.width, old.height) != (comp.width, comp.height)
            || self.document.colour != doc.colour
            || self.document.proxies != doc.proxies
            || self
                .sources
                .iter()
                .any(|(path, before)| file_stamp(path) != *before)
        {
            return 0;
        }
        let limit = self.written.min(span.total);
        if limit == 0 || stop() {
            return 0;
        }
        let current = || ExportAnalyses::current(&self.document);
        let analyses = self.analyses.clone().unwrap_or_else(current);
        let a = probes(&self.document, old);
        let b = probes(doc, comp);
        let q = spec.render.quality;
        for i in 0..limit {
            if stop() {
                return 0;
            }
            let at = self.span.time(i, old);
            let key = || crate::cache::frame_key_at(&self.document, old, at, q, &a);
            let key = analyses.with(key);
            if key.is_none()
                || key != crate::cache::frame_key_at(doc, comp, span.time(i, comp), q, &b)
            {
                return i;
            }
        }
        limit
    }

    fn checkpoints(&self, limit: usize, total: usize, stop: &dyn Fn() -> bool) -> usize {
        if limit == 0 {
            return 0;
        }
        let fed = limit.min(total.saturating_sub(1));
        let mut common: Option<Vec<usize>> = None;
        for (file, settings) in self.paths.iter().zip(&self.settings) {
            if let Some(settings) = settings {
                let Ok(prefix) = Prefix::open(file, settings) else {
                    return 0;
                };
                let points = prefix.checkpoints(settings, fed, stop);
                if let Some(existing) = common.as_mut() {
                    existing.retain(|i| points.binary_search(i).is_ok());
                } else {
                    common = Some(points);
                }
            }
        }
        common.map_or(limit, |v| v.last().copied().unwrap_or(0))
    }

    fn copied(&self, into: &Path) -> u64 {
        if self.folder.path().parent() != Some(into) {
            return self.folder.bytes();
        }
        let files = self.paths.iter().zip(&self.settings);
        files
            .filter(|(_, settings)| settings.is_some())
            .filter_map(|(path, _)| Some(std::fs::metadata(path).ok()?.len()))
            .sum()
    }

    fn fits(&self, skip: usize, into: &Path, room: Option<u64>) -> bool {
        let copied = self.copied(into) as f64 * skip as f64 / self.written.max(1) as f64;
        room.is_none_or(|room| copied <= room as f64)
    }

    fn missing(&self) -> Option<String> {
        let mut gone = self
            .sources
            .iter()
            .filter(|(path, before)| before.is_some() && file_stamp(path).is_none());
        let name = gone.next()?.0.file_name()?;
        Some(format!("{} is missing", name.to_string_lossy()))
    }
}

impl Pass<'_> {
    pub(super) fn phase(&self, phase: Phase, mixing: bool) {
        self.control.update(|a| {
            a.phase = phase;
            a.mixing = mixing;
        });
    }

    pub(super) fn changing(&self) -> bool {
        self.control.pending.load(Ordering::Acquire)
    }

    pub(super) fn prepare(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        span: &frame::Span,
        spec: &ExportSpec,
        cancel: &AtomicBool,
    ) -> Result<usize, String> {
        let folder = self.folder.take().ok_or("missing export folder")?;
        self.current = Some(Completed {
            folder,
            paths: outputs::paths(&self.path, spec).collect(),
            document: doc.clone(),
            analyses: Some(ExportAnalyses::current(doc)),
            span: frame::Span::of(comp, spec),
            written: 0,
            settings: Vec::new(),
            sources: sources(doc, comp),
        });
        if let Some(old) = &self.old {
            if let Some(why) = old.missing().filter(|_| self.left) {
                return Err(why);
            }
            let stop = || cancel.load(Ordering::Relaxed);
            let limit = old.unchanged(doc, comp, span, spec, &stop);
            self.skip = old.checkpoints(limit, span.total, &stop);
            let room = self.room.and_then(|free| free(self.into));
            if !old.fits(self.skip, self.into, room) {
                if self.left {
                    return Err(NO_ROOM.into());
                }
                self.skip = 0;
            }
        }
        if self.skip == 0 {
            self.old = None;
        }
        self.control.update(|a| {
            a.first = span.first;
            a.end = span.end;
            a.rate = span.out_fps;
            a.kept = self.skip;
            a.phase = Phase::Preparing;
        });
        Ok(self.skip)
    }

    pub(super) fn attach(&mut self, outs: &mut [out::Out]) -> Result<Vec<Option<Prefix>>, String> {
        let current = self.current.as_mut().ok_or("missing export pass")?;
        for out in outs.iter() {
            current.settings.push(match &out.sink {
                write::Sink::Video { encoder, .. } => Some(
                    encoder
                        .prefix_settings()
                        .ok_or("missing encoder configuration")?,
                ),
                _ => None,
            });
        }
        current.describe();
        if self.skip == 0 {
            return Ok(Vec::new());
        }
        let old = self.old.as_ref().ok_or("missing paused export")?;
        if old.settings != current.settings {
            self.incompatible = true;
            return Err("encoder configuration changed".into());
        }
        outs.iter()
            .zip(old.paths.iter().zip(&old.settings))
            .map(|(out, (path, settings))| match settings {
                Some(settings) => Prefix::open(path, settings)
                    .map(Some)
                    .map_err(|e| e.to_string()),
                None => {
                    self.stills.push((path.clone(), out.path.clone()));
                    Ok(None)
                }
            })
            .collect()
    }

    pub(super) fn reused(&mut self) -> Option<Completed> {
        self.stills.clear();
        self.old.take()
    }

    pub(super) fn copy_stills(&self, frame: usize) -> Result<(), String> {
        for (from, to) in &self.stills {
            let from = sequence_frame_path(from, frame);
            let to = sequence_frame_path(to, frame);
            std::fs::hard_link(&from, &to)
                .or_else(|_| std::fs::rename(&from, &to))
                .or_else(|_| std::fs::copy(&from, &to).map(|_| ()))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn place(path: &Path) -> Result<(&Path, &std::ffi::OsStr), String> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok((dir, path.file_name().ok_or("missing export filename")?))
}

pub(super) fn why(path: &Path, error: String) -> String {
    let gone = error != "cancelled"
        && own_footage::permitted(path).is_ok()
        && place(path).is_ok_and(|(dir, _)| !dir.exists());
    if gone {
        NO_FOLDER.into()
    } else {
        error
    }
}

fn check(doc: &Document, comp_id: Uuid, path: &Path, spec: &ExportSpec) -> Result<(), String> {
    own_footage::permitted(path)?;
    outputs::check(spec)?;
    let targets = own_footage::files(doc, comp_id, path, spec)?;
    let in_the_way = |target: &PathBuf| {
        let why = folder::replaceable(target).err()?;
        Some(folder::could_not_replace(target, &why))
    };
    let mut refused = Ok(());
    for file in folder::whole_files(targets, |target| target) {
        match file.iter().find_map(in_the_way) {
            Some(why) => refused = refused.and(Err(why)),
            None => return Ok(()),
        }
    }
    refused
}

fn all_failed(files: &[out::File]) -> bool {
    !files.is_empty() && files.iter().all(|(_, wrote)| wrote.is_err())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn once(
    doc: &Arc<Document>,
    comp_id: Uuid,
    audio: &[AudioJob],
    path: &Path,
    spec: &ExportSpec,
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
    control: &Control,
) -> Result<(), String> {
    let (dir, name) = place(path)?;
    check(doc, comp_id, path, spec)?;
    own_footage::check(doc, comp_id, audio, path, spec)?;
    folder::clear_left(dir, false);
    let folder = Folder::beside(dir)?;
    control.writes_in(&folder);
    let staged = folder.path().join(name);
    let stop = || cancel.load(Ordering::Relaxed);
    let mut files = captions::write_files(doc, comp_id, &staged, spec, &stop);
    let stems = sound_only::write_stems(doc, comp_id, audio, &staged, spec, cancel)?;
    let wrote = deliver::run(doc, comp_id, audio, &staged, spec, tx, cancel, None)?;
    if stop() {
        return Err("cancelled".into());
    }
    files.extend(stems);
    files.extend(
        wrote
            .into_iter()
            .map(|file| (staged.clone(), file.map(|_| ()))),
    );
    if all_failed(&files) {
        return out::verdict(&files);
    }
    control.land(folder, path, &files)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    mut doc: Arc<Document>,
    comp_id: Uuid,
    mut audio: Vec<AudioJob>,
    path: &Path,
    spec: &ExportSpec,
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
    control: &Control,
    left: Option<(Left, FreeSpace)>,
) -> Result<(), String> {
    let (dir, name) = place(path)?;
    if let Err(why) = check(&doc, comp_id, path, spec) {
        control.leave(left.map(|(left, _)| left), None);
        return Err(why);
    }
    folder::clear_left(dir, false);
    let mut carried = left.is_some();
    let (mut old, mut room) = match left {
        Some((left, free)) => (Some(left.kept), Some(free)),
        None => (None, None),
    };
    let mut analyses = ExportAnalyses::current(&doc);
    let stop = || cancel.load(Ordering::Relaxed);
    loop {
        let _held = analyses.hold();
        if stop() {
            return Err("cancelled".into());
        }
        let ready = own_footage::check(&doc, comp_id, &audio, path, spec);
        let folder = match ready.and_then(|()| Folder::beside(dir)) {
            Ok(folder) => folder,
            Err(why) => {
                control.leave(old.filter(|_| carried).and_then(Completed::left), None);
                return Err(why);
            }
        };
        control.writes_in(&folder);
        let staged = folder.path().join(name);
        let mut pass = Pass {
            control,
            old,
            current: None,
            folder: Some(folder),
            room,
            left: carried,
            into: dir,
            path: staged.clone(),
            stills: vec![],
            incompatible: false,
            lost: None,
            skip: 0,
            written: 0,
        };
        let deliver = || {
            let mut beside = captions::write_files(&doc, comp_id, &staged, spec, &stop);
            let stems = sound_only::write_stems(&doc, comp_id, &audio, &staged, spec, cancel)?;
            beside.extend(stems);
            let wrote = deliver::run(
                &doc,
                comp_id,
                &audio,
                &staged,
                spec,
                tx,
                cancel,
                Some(&mut pass),
            )?;
            if pass.changing() {
                return Ok((Vec::new(), Vec::new()));
            }
            let wrote = fit::run(&doc, comp_id, &audio, &staged, spec, wrote, tx, cancel)?;
            Ok((wrote, beside))
        };
        let delivered: Result<_, String> =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(deliver))
                .unwrap_or_else(|_| Err("the export stopped unexpectedly".into()));
        if pass.incompatible {
            old = None;
            continue;
        }
        let (mut files, beside) = match delivered {
            Ok(files) => files,
            Err(mut why) => {
                if !stop() {
                    let lost = pass.lost.zip(pass.current.as_ref());
                    let blamed = lost.and_then(|(at, now)| {
                        blame::find(&now.document, comp_id, &now.span, at, spec)
                    });
                    let blame = blamed.map(|(blame, words)| {
                        let said = format!("frame {} could not be drawn", blame.frame);
                        why = match why.strip_prefix(&said) {
                            Some(rest) => {
                                format!("{words} could not draw frame {}{rest}", blame.frame)
                            }
                            None => format!("{words}: {why}"),
                        };
                        blame
                    });
                    let kept = pass.old.take().or(pass.current.take());
                    control.leave(kept.and_then(Completed::left), blame);
                }
                return Err(why);
            }
        };
        if stop() {
            return Err("cancelled".into());
        }
        if all_failed(&files) {
            return out::verdict(&files);
        }
        files.extend(beside);
        let mut result = pass.current.take().ok_or("missing export pass")?;
        result.written = pass.written;
        let next = {
            let mut request = control.state.lock().map_err(|_| "export closed")?;
            control.pending.store(false, Ordering::Release);
            request.done = request.doc.is_none();
            let restart = request.restart;
            if !request.done {
                request.activity.previous = result.written;
                request.activity.revision = request.activity.revision.wrapping_add(1);
                request.activity.mixing = false;
                request.activity.kept = 0;
            }
            let room = request.room;
            request.doc.take().map(|doc| (doc, restart, room))
        };
        if let Some(((latest, kept), restart, free)) = next {
            analyses = kept;
            let _ = tx.send(ExportEvent::Progress { frame: 0, total: 0 });
            old = (!restart).then_some(result);
            carried = false;
            room = free;
            doc = apply_render_overrides(&latest, &spec.render_options()).unwrap_or(latest);
            let comp = doc.comp(comp_id).ok_or("composition missing")?;
            audio = crate::headless::AudioJobsBuilder::new().audio_jobs(&doc, comp);
        } else {
            return control.land(result.folder, path, &files);
        }
    }
}

#[cfg(test)]
mod tests;
