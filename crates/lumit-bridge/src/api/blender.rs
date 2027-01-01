//! The user's own Blender, which opens the 3D model files Lumit has no reader
//! for.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use flutter_rust_bridge::frb;
use lumit_core::model::{Document, ProjectItem};
use lumit_core::ops::Op;
use lumit_project::conversions;
use lumit_scene::blender::{self, State};
use lumit_scene::SceneError;

use crate::api::composition::CompositionReference;
use crate::api::{footage::FootageReference, project::ProjectReference, BridgeError};

static IMPORT_STOPPED: AtomicBool = AtomicBool::new(false);

pub(crate) const ADDON: &str = "blend-import";
static CHANGING: AtomicBool = AtomicBool::new(false);

pub(crate) fn use_addon() {
    blender::use_addon(|| {
        if CHANGING.load(Ordering::Relaxed) {
            return None;
        }
        let pack = lumit_ml::store::pack(ADDON)?;
        Some((pack.program()?, pack.manifest.version))
    });
}

pub(crate) fn changing(
    id: &str,
    change: impl FnOnce() -> Result<(), BridgeError>,
) -> Result<(), BridgeError> {
    if id != ADDON {
        return change();
    }
    CHANGING.store(true, Ordering::Relaxed);
    blender::leave_addon();
    let done = change();
    CHANGING.store(false, Ordering::Relaxed);
    blender::look_again();
    done
}

/// The Blender 3D models open with.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeBlender {
    pub path: String,
    /// As it names itself, "5.2.3".
    pub version: String,
    pub addon: bool,
}

/// Where a 3D model's trip through Blender stands, while it isn't done.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeBlenderState {
    Converting,
    NoBlender,
    /// What Blender printed about it.
    Failed {
        reason: String,
    },
    /// This Blender has no importer for the file's type.
    NoImporter,
    /// Stopped by hand.
    Stopped,
}

/// Try the program at `path` before any Blender on the machine, or none when
/// empty. The interface keeps it and gives it again at each start.
#[frb(sync)]
pub fn choose_blender(path: String) {
    use_addon();
    blender::choose((!path.is_empty()).then(|| path.into()));
}

/// The Blender 3D models open with, or none. Can take a few seconds the first
/// time, as each one found is asked its version.
pub fn find_blender() -> Option<BridgeBlender> {
    blender::find().map(|found| BridgeBlender {
        path: found.exe.to_string_lossy().into_owned(),
        version: found.version,
        addon: found.addon,
    })
}

/// Stop every Blender running and wait for them to go, as the app quits. Sync,
/// so quitting never waits on a reply: with none running it returns at once.
#[frb(sync)]
pub fn stop_blenders() {
    IMPORT_STOPPED.store(true, Ordering::Relaxed);
    blender::stop_where(&|_| true);
    blender::wait_for_stopped();
}

pub(crate) fn to_jsx(path: &Path, stop: &AtomicBool) -> Result<String, SceneError> {
    lumit_render::model::set_file_access();
    blender::to_jsx(path, stop)
}

pub(crate) fn picked(path: &Path) {
    if blender::converts(path) {
        conversions::allow(path);
        if conversions::allowed(path) && blender::state(path) == Some(State::Stopped) {
            blender::convert_again(path);
        }
    }
}

fn convert(path: &Path) {
    conversions::allow(path);
    blender::convert_again(path);
}

pub(crate) fn waiting(doc: &Document) -> Vec<String> {
    let mut files = Vec::new();
    for item in &doc.items {
        let ProjectItem::Footage(footage) = item else {
            continue;
        };
        let file = footage.media.on_disk();
        let path = Path::new(file);
        if !blender::converts(path)
            || files.iter().any(|known| known == file)
            || !lumit_media::is_file(path)
            || conversions::allowed(path)
        {
            continue;
        }
        let _ = lumit_render::model::scene(doc, footage.id);
        if blender::state(path) == Some(State::Stopped) {
            files.push(file.to_owned());
        }
    }
    files
}

impl ProjectReference {
    pub fn waiting_conversions(&self) -> Result<Vec<String>, BridgeError> {
        let state = self.state()?;
        let doc = {
            let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
            state.store.snapshot()
        };
        Ok(waiting(&doc))
    }

    pub fn convert_files(&self, files: Vec<String>) {
        files.iter().for_each(|file| convert(Path::new(file)));
        super::connections::notify(self);
    }

    pub fn import_blender(
        &self,
        path: String,
    ) -> Result<Option<CompositionReference>, BridgeError> {
        IMPORT_STOPPED.store(false, Ordering::Relaxed);
        let source = PathBuf::from(path);
        let text = if source
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jsx"))
        {
            let bytes = lumit_ingress::read_capped(&source, 64 << 20)
                .map_err(|_| BridgeError::ReadFailed)?;
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            match to_jsx(&source, &IMPORT_STOPPED) {
                Ok(text) => text,
                Err(SceneError::NoBlender { .. }) => return Ok(None),
                Err(_) => return Err(BridgeError::ReadFailed),
            }
        };
        let stem = source
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let imported =
            lumit_import::blender::import(&text, &stem).map_err(|_| BridgeError::ReadFailed)?;
        let state = self.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let base = state.store.snapshot().items.len();
        let ops = imported
            .items
            .into_iter()
            .enumerate()
            .map(|(n, item)| Op::AddItem {
                index: base + n,
                item: Box::new(item),
            })
            .collect();
        state
            .store
            .commit(Op::Batch { ops })
            .map_err(BridgeError::OpError)?;
        Ok(Some(CompositionReference::new(self.id, imported.comp)))
    }

    /// Stop Blender on any file no item of this project names any more.
    #[frb(sync)]
    pub fn stop_unused_blenders(&self) {
        self.stop_blenders_where(false);
    }

    /// Stop Blender on the files this project names, or on all the others.
    #[frb(ignore)]
    pub(crate) fn stop_blenders_where(&self, named: bool) {
        let Ok(state) = self.state() else {
            return;
        };
        let Ok(state) = state.read() else {
            return;
        };
        let doc = state.store.snapshot();
        blender::stop_where(&|path| {
            let names = |item: &ProjectItem| match item {
                ProjectItem::Footage(f) => std::path::Path::new(f.media.on_disk()) == path,
                _ => false,
            };
            doc.items.iter().any(names) == named
        });
    }
}

impl FootageReference {
    /// The file on disk.
    fn file(&self) -> Result<PathBuf, BridgeError> {
        let proj = self.project()?;
        let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        match proj.store.snapshot().item(self.id()) {
            Some(ProjectItem::Footage(f)) => Ok(PathBuf::from(f.media.on_disk())),
            _ => Err(BridgeError::ReadFailed),
        }
    }

    /// Where this 3D model's trip through Blender stands, `None` when it
    /// needs none or is done. Cheap: it reads nothing.
    #[frb(sync)]
    pub fn blender_state(&self) -> Result<Option<BridgeBlenderState>, BridgeError> {
        Ok(blender::state(&self.file()?).map(|state| match state {
            State::Converting => BridgeBlenderState::Converting,
            State::NoBlender => BridgeBlenderState::NoBlender,
            State::Failed(reason) => BridgeBlenderState::Failed { reason },
            State::NoImporter => BridgeBlenderState::NoImporter,
            State::Stopped => BridgeBlenderState::Stopped,
        }))
    }

    /// Stop this file's conversion.
    #[frb(sync)]
    pub fn stop_blender(&self) -> Result<(), BridgeError> {
        blender::stop(&self.file()?);
        Ok(())
    }

    /// Convert this file again after it was stopped.
    #[frb(sync)]
    pub fn convert_again(&self) -> Result<(), BridgeError> {
        convert(&self.file()?);
        Ok(())
    }

    /// Open this file in Blender's own window. False when no Blender was
    /// found or it wouldn't start.
    pub fn edit_in_blender(&self) -> Result<bool, BridgeError> {
        Ok(blender::edit(&self.file()?))
    }
}
