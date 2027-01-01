//! Packing a project's footage into its `.lum` (docs/01-GLOSSARY.md: Packed
//! project): which files a save offers, where an open reads them back out to,
//! and the flag that stops a long one.
//!
//! Runs on the frb worker thread that is saving or opening. No project lock is
//! held across any of it.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use lumit_core::model::Document;
use lumit_core::model::{packed_id, MediaRef, ProjectItem};
use lumit_project::pack::PackSource;
use uuid::Uuid;

/// Set to stop the pack, unpack, open or import in flight. One flag for the
/// process, because one project is open at a time and these never overlap,
/// and each job clears it as it starts.
static CANCEL: AtomicBool = AtomicBool::new(false);

pub(crate) fn script_copy(
    host: &dyn lumit_script::Host,
    path: &Path,
    collect: bool,
    previous: Option<&Path>,
    allowed: &dyn Fn(&Path) -> Result<(), lumit_script::ScriptError>,
    stop: &AtomicBool,
) -> Result<serde_json::Value, lumit_script::ScriptError> {
    use lumit_script::ScriptError;
    let target = std::path::absolute(path).map_err(|e| ScriptError::BadArgs(e.to_string()))?;
    if target.symlink_metadata().is_ok() {
        return Err(ScriptError::BadArgs(format!(
            "{} is already there. Give a new file.",
            target.display()
        )));
    }
    let doc = host.store().snapshot();
    let dir = target.parent().unwrap_or(Path::new("."));
    let project = host.path();
    let from = project.as_deref().and_then(Path::parent).unwrap_or(dir);
    let footage = doc.items.iter().filter_map(|item| match item {
        ProjectItem::Footage(f) => Some((f.id, &f.media)),
        _ => None,
    });
    for media in footage
        .clone()
        .map(|(_, media)| media)
        .chain(doc.proxies.values().map(|p| &p.media))
        .chain(doc.colour.config.iter())
    {
        if media.absolute_path.is_empty() {
            allowed(&from.join(&media.relative_path))?;
        } else {
            allowed(Path::new(&media.absolute_path))?;
        }
    }
    for (_, file) in doc.effect_files() {
        allowed(Path::new(file))?;
    }
    let files = sources(&doc, from, true);
    for file in files.iter().flat_map(|s| &s.files) {
        allowed(file)?;
    }
    if collect {
        return crate::script_collect::write(&doc, dir, &files, stop);
    }
    let copy = lumit_project::rebase_for_save(&doc, dir);
    let mut shown = None;
    let packed =
        lumit_project::pack::save_packed(&copy, &target, previous, &files, &mut |done, total| {
            let tenth = done.saturating_mul(10).checked_div(total).unwrap_or(0);
            if shown != Some(tenth) {
                note!("Packing {}%", tenth * 10);
                shown = Some(tenth);
            }
            !stop.load(Ordering::Relaxed)
        })
        .map_err(|e| {
            ScriptError::Failed(format!("{} could not be packed: {e}.", target.display()))
        })?;
    let left_out: Vec<_> = footage
        .filter_map(|(id, _)| (!packed.packed.contains_key(&id)).then_some(id))
        .collect();
    Ok(serde_json::json!({"path":target, "files":packed.files, "left_out":left_out}))
}

/// The read-out folders this process has taken, by document
/// (`lumit_project::pack::hold_read_out`). Kept until the process ends and never let
/// go sooner: a project that has been closed may still have a file open, and
/// holding a folder costs one small handle. One entry a document opened.
static HELD: Mutex<BTreeMap<Uuid, File>> = Mutex::new(BTreeMap::new());

/// The packed items an open could not place, by document, each with the path
/// it was left reading from. A file says for itself which items it packs and
/// where each one is, so until somebody here points such an item at a file,
/// or packs the project, an ordinary save does not read that path. One entry
/// a document opened, replaced when it is opened again.
static UNPLACED: Mutex<BTreeMap<Uuid, BTreeMap<Uuid, String>>> = Mutex::new(BTreeMap::new());

/// Where each of those items of `doc` reads from as the open leaves it. The
/// resolver runs after [`restore`] and may move one, which is no more this
/// machine's choice than where the file put it.
pub(crate) fn settle(doc: &Document) {
    if let Ok(mut all) = UNPLACED.lock() {
        for (id, path) in all.get_mut(&doc.id).into_iter().flatten() {
            *path = doc.packed_path(*id).unwrap_or_default().to_owned();
        }
    }
}

/// The project has been packed on purpose, so every path in it was read by
/// this machine's own choice.
pub(crate) fn trust(document: Uuid) {
    if let Ok(mut all) = UNPLACED.lock() {
        all.remove(&document);
    }
}

pub(crate) fn begin() {
    CANCEL.store(false, Ordering::Release);
}

pub(crate) fn cancel() {
    CANCEL.store(true, Ordering::Release);
}

pub(crate) fn cancelled() -> bool {
    CANCEL.load(Ordering::Acquire)
}

/// A progress callback for the engine's copies that sends the fraction done
/// to `report` and stops the job once [`cancel`] has been called.
///
/// A copy reports every megabyte. Only a move of half a per cent is passed
/// on, so a ten-gigabyte pack sends two hundred reports and not ten thousand.
pub(crate) fn progress(mut report: impl FnMut(f64)) -> impl FnMut(u64, u64) -> bool {
    let mut sent = -1.0_f64;
    move |done, total| {
        if total > 0 {
            let fraction = done as f64 / total as f64;
            if fraction - sent >= 0.005 || done >= total {
                sent = fraction;
                report(fraction);
            }
        }
        !cancelled()
    }
}

/// Whether this machine switched on packing every save for `document` saved
/// at `path`. The file's own switch counts only when it did
/// (`lumit_project::auto_pack_note`).
pub(crate) fn auto_packs(document: Uuid, path: &Path) -> bool {
    lumit_project::auto_pack_note(document, path).is_some_and(|note| note.is_file())
}

pub(crate) fn note_auto_pack(document: Uuid, path: &Path, on: bool) {
    let Some(note) = lumit_project::auto_pack_note(document, path) else {
        return;
    };
    if !on {
        let _ = std::fs::remove_file(note);
    } else if let Some(dir) = note.parent() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(note, []);
    }
}

/// The files a save offers for packing: every footage item's when `all`,
/// otherwise only those of the items the project already packs. Proxies, the
/// colour config and the files effects read are offered by the same rule. An
/// item whose file is not on disk offers nothing.
pub(crate) fn sources(doc: &Document, project_dir: &Path, all: bool) -> Vec<PackSource> {
    // An item the open could not place, still where the open left it, is not
    // read from disk unless everything is. What an archive holds of it is
    // carried over as it is.
    let unplaced = UNPLACED.lock().ok();
    let unplaced = unplaced.and_then(|all| all.get(&doc.id).cloned());
    let unplaced = unplaced.unwrap_or_default();
    let distrusted = |id: Uuid| {
        let left = unplaced.get(&id).map(String::as_str);
        !all && left.is_some() && left == doc.packed_path(id)
    };
    let file = |id: Uuid, media: &MediaRef| {
        if !all && !doc.packed.contains_key(&id) || distrusted(id) {
            return None;
        }
        let path = if media.absolute_path.is_empty() {
            if media.by_name_only() || media.waiting() {
                return None;
            }
            project_dir.join(&media.relative_path)
        } else {
            PathBuf::from(&media.absolute_path)
        };
        (lumit_core::connections::permits(&path) && path.is_file()).then_some(path)
    };
    let footage = doc.items.iter().filter_map(|item| {
        let ProjectItem::Footage(f) = item else {
            return None;
        };
        let first = file(f.id, &f.media)?;
        // A 3D model travels with its .bin, pictures and .mtl.
        let mut files: Vec<PathBuf> = if lumit_scene::is_model(&first) {
            lumit_render::model::set_file_access();
            let mut rest = lumit_scene::dependants(&first);
            if f.interpretation.pictures_sought > 0 {
                rest.extend(lumit_scene::pictures_sought(&first));
                rest.sort();
                rest.dedup();
            }
            if let Some(dir) = first.parent().filter(|dir| read_out(doc, dir)) {
                rest.retain(|file| lumit_scene::below(dir, file));
            }
            std::iter::once(first.clone()).chain(rest).collect()
        } else {
            run_files(first.clone(), f.sequence.is_some())
        };
        files.retain(|file| *file == first || lumit_scene::leads_to_its_kind(file));
        Some(PackSource { item: f.id, files })
    });
    let proxies = doc.proxies.iter().filter_map(|(item, proxy)| {
        let id = packed_id(*item);
        Some(PackSource {
            item: id,
            files: vec![file(id, &proxy.media)?],
        })
    });
    // A config is no use without the look-up tables it names. The ones in its
    // own folder or below go with it. One kept anywhere else has no place in
    // the pack and stays behind.
    let config = doc.colour.config.as_ref().and_then(|config| {
        let id = packed_id(doc.id);
        let path = file(id, config)?;
        let dir = path.parent()?.to_path_buf();
        let tables = lumit_render::colour::config_files(&path)
            .into_iter()
            .filter(|table| lumit_scene::below(&dir, table));
        Some(PackSource {
            item: id,
            files: std::iter::once(path).chain(tables).collect(),
        })
    });
    // A file an effect reads, such as a LUT's cube, is a path and nothing else.
    let effects = doc.effect_files().filter_map(|(id, path)| {
        let wanted = (all || doc.packed.contains_key(&id)) && !distrusted(id);
        (wanted && lumit_core::connections::allowed(path) && Path::new(path).is_file()).then(|| {
            PackSource {
                item: id,
                files: vec![PathBuf::from(path)],
            }
        })
    });
    footage
        .chain(proxies)
        .chain(config)
        .chain(effects)
        .collect()
}

/// `first`, followed by the rest of its numbered run when the item is an
/// image sequence. Working out a run is the decoder crate's job, so a build
/// without it packs the one file it can name.
pub(crate) fn run_files(first: PathBuf, sequence: bool) -> Vec<PathBuf> {
    #[cfg(feature = "media")]
    if sequence {
        if let Some(run) = lumit_media::sequence::detect(&first) {
            let rest: Vec<PathBuf> = (0..run.count as usize)
                .map(|n| run.file_at(n))
                .filter(|file| *file != first)
                .collect();
            return std::iter::once(first).chain(rest).collect();
        }
    }
    #[cfg(not(feature = "media"))]
    let _ = sequence;
    vec![first]
}

/// The archives a project's packed footage is read from: the file itself, and
/// for an autosave the project it was written beside, since an autosave
/// carries the document and not the footage.
pub(crate) fn archives(path: &Path) -> Vec<PathBuf> {
    lumit_project::pack::archives(path)
}

/// Where a document's packed footage is read out to on this machine. The
/// temp folder stands in on a platform with no home directory.
pub(crate) fn read_out_dir(doc_id: Uuid) -> PathBuf {
    lumit_project::packed_media_dir(doc_id).unwrap_or_else(|| {
        std::env::temp_dir()
            .join("lumit-packed")
            .join(doc_id.to_string())
    })
}

fn read_out(doc: &Document, dir: &Path) -> bool {
    let templates = lumit_project::templates_dir();
    dir.starts_with(read_out_dir(doc.id)) || templates.is_some_and(|all| dir.starts_with(all))
}

pub(crate) fn read_here<'a>(
    doc: &Document,
    effects: impl Iterator<Item = &'a mut lumit_core::model::EffectInstance>,
) {
    let paths = effects
        .flat_map(|fx| &mut fx.params)
        .filter_map(|param| match &mut param.value {
            lumit_core::model::EffectValue::File(file) => Some(&mut file.paths),
            _ => None,
        })
        .flatten();
    lumit_project::pack::read_copies(doc, &read_out_dir(doc.id), paths);
}

pub(crate) fn from_template(
    doc: &mut Document,
    archive: &Path,
    project_dir: &Path,
    report: impl FnMut(f64),
) {
    let template = doc.id;
    let analyses = lumit_render::sent::files(doc);
    doc.id = Uuid::now_v7();
    for (id, path) in analyses {
        if let Ok(bytes) = std::fs::read(path) {
            let _ = lumit_render::sent::write(doc, id, &bytes);
        }
    }
    doc.auto_pack = false;
    if let Some(config) = doc.packed.remove(&packed_id(template)) {
        doc.packed.insert(packed_id(doc.id), config);
    }
    restore(doc, archive, project_dir, report);
}

/// Point the packed items of a just-opened `doc` at files to read, copying
/// out of the archive whatever is no longer on disk. `report` hears the
/// fraction copied, and only when something is.
///
/// A failure here is not a failed open: the items it could not place are
/// left for the resolver, and show the relink slate if that finds nothing.
pub(crate) fn restore(
    doc: &mut Document,
    archive: &Path,
    project_dir: &Path,
    mut report: impl FnMut(f64),
) {
    crate::script_collect::resolve(doc, project_dir);
    let dest = read_out_dir(doc.id);
    // Taken before anything is read out, so no other Lumit clears the folder
    // away under this one. Every open also clears the folders nobody holds
    // and nobody has opened for a week.
    if let Some(root) = dest.parent() {
        let held = lumit_project::pack::hold_read_out(root, doc.id, !doc.packed.is_empty());
        if let (Some(held), Ok(mut all)) = (held, HELD.lock()) {
            all.insert(doc.id, held);
        }
    }
    trust(doc.id);
    if doc.packed.is_empty() {
        return;
    }
    let mut copied = |done: u64, total: u64| {
        if total > 0 {
            report(done as f64 / total as f64);
        }
        !cancelled()
    };
    let restored = lumit_project::pack::restore_packed(
        doc,
        &archives(archive),
        project_dir,
        &dest,
        &mut copied,
    );
    if let (Ok((_, unplaced)), Ok(mut all)) = (restored, UNPLACED.lock()) {
        let unplaced = unplaced.into_iter().map(|id| (id, String::new()));
        all.insert(doc.id, unplaced.collect());
    }
    settle(doc);
}
