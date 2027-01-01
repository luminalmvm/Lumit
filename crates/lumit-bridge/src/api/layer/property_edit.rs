use super::*;
use crate::api::cut::place::graphics::native::BridgeArtworkEdit;
use crate::api::project::ProjectReference;
use crate::frb_generated::RustOpaque;
use lumit_core::model::Document;
use lumit_core::ops::Op;
use lumit_core::store::commit::PendingEdit;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ArtworkKey {
    pub host: Uuid,
    pub layer: Uuid,
    pub clip: Uuid,
    pub source: Uuid,
    pub content: Uuid,
}

struct Change {
    edit: PendingEdit,
    changed: bool,
    audio: bool,
    copies: std::collections::HashMap<ArtworkKey, BridgeArtworkEdit>,
}

impl Change {
    fn new(edit: PendingEdit) -> Self {
        Self {
            edit,
            changed: false,
            audio: false,
            copies: Default::default(),
        }
    }
}

pub struct PendingProperties {
    project: Uuid,
    change: Mutex<Option<Change>>,
}

#[frb(non_opaque)]
#[derive(Clone)]
pub struct PropertyEdit {
    pub pending: RustOpaque<crate::api::layer::property_edit::PendingProperties>,
}

impl std::fmt::Debug for PropertyEdit {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("PropertyEdit")
            .field("project", &self.pending.project)
            .finish_non_exhaustive()
    }
}

impl PartialEq for PropertyEdit {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(&*self.pending, &*other.pending)
    }
}
impl Eq for PropertyEdit {}

impl ProjectReference {
    #[frb(sync)]
    pub fn begin_property_edit(&self, revision: Option<u64>) -> Result<PropertyEdit, BridgeError> {
        let state = self.state()?;
        let edit = state
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .begin_edit();
        if revision.is_some_and(|r| r != edit.revision()) {
            return Err(BridgeError::StaleEdit);
        }
        Ok(PropertyEdit {
            pending: RustOpaque::new(PendingProperties {
                project: self.id,
                change: Mutex::new(Some(Change::new(edit))),
            }),
        })
    }
}

impl PropertyEdit {
    #[frb(ignore)]
    pub(crate) fn artwork_copy(
        &self,
        key: ArtworkKey,
        copied: Option<BridgeArtworkEdit>,
    ) -> Result<Option<BridgeArtworkEdit>, BridgeError> {
        let mut current = self
            .pending
            .change
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?;
        let change = current.as_mut().ok_or(BridgeError::StaleEdit)?;
        if let Some(copy) = copied {
            change.copies.insert(key, copy);
            return Ok(None);
        }
        Ok(change.copies.get(&key).cloned())
    }

    #[frb(ignore)]
    pub(crate) fn snapshot(&self, project: Uuid) -> Result<Arc<Document>, BridgeError> {
        if project != self.pending.project {
            return Err(BridgeError::InvalidProject);
        }
        Ok(self
            .pending
            .change
            .lock()
            .map_err(|_| BridgeError::ReadFailed)?
            .as_ref()
            .ok_or(BridgeError::StaleEdit)?
            .edit
            .snapshot())
    }

    #[frb(ignore)]
    pub(crate) fn stage(
        &self,
        project: Uuid,
        from: Option<&Arc<Document>>,
        op: Op,
        changed: bool,
    ) -> Result<(), BridgeError> {
        let mut current = self
            .pending
            .change
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?;
        let mut change = current.take().ok_or(BridgeError::StaleEdit)?;
        if project != self.pending.project
            || from.is_some_and(|doc| !Arc::ptr_eq(doc, &change.edit.snapshot()))
        {
            return Err(BridgeError::StaleEdit);
        }
        change.edit = change.edit.stage(op).map_err(BridgeError::OpError)?;
        change.changed |= changed;
        *current = Some(change);
        Ok(())
    }

    #[cfg(feature = "media")]
    #[frb(ignore)]
    pub(crate) fn audio_changed(&self) {
        if let Ok(mut pending) = self.pending.change.lock() {
            if let Some(change) = pending.as_mut() {
                change.audio = true;
            }
        }
    }

    #[frb(sync)]
    pub fn preview(
        &self,
        comp: &crate::api::composition::CompositionReference,
        frame: u64,
        scale: f32,
    ) -> Result<(), BridgeError> {
        use crate::api::cut::{EditPreview, FrameEdit};
        use crate::api::worker_thread::WorkerRequest;
        if comp.project_id() != self.pending.project {
            return Err(BridgeError::InvalidProject);
        }
        let change = {
            let mut slot = self
                .pending
                .change
                .lock()
                .map_err(|_| BridgeError::WriteFailed)?;
            let previous = slot.as_mut().ok_or(BridgeError::StaleEdit)?;
            let empty = Change::new(previous.edit.restart());
            std::mem::replace(previous, empty)
        };
        if !change.changed || !crate::realtime::live_update() {
            return Ok(());
        }
        let revision = change.edit.revision();
        let document = change.edit.snapshot();
        drop(change);
        comp.dispatch(WorkerRequest::RenderEditPreview(EditPreview {
            comp: comp.clone(),
            frame,
            scale,
            revision,
            action: FrameEdit::Properties(document),
        }))
    }

    #[frb(sync)]
    pub fn cancel(&self) {
        if let Ok(mut pending) = self.pending.change.lock() {
            *pending = None;
        }
    }

    #[frb(sync)]
    pub fn finish(&self) -> Result<bool, BridgeError> {
        let change = self
            .pending
            .change
            .lock()
            .map_err(|_| BridgeError::WriteFailed)?
            .take()
            .ok_or(BridgeError::StaleEdit)?;
        if !change.changed {
            return Ok(false);
        }
        let state = ProjectReference::new(self.pending.project).state()?;
        let store = state
            .read()
            .map_err(|_| BridgeError::WriteFailed)?
            .store
            .clone();
        let (edited, _) = store
            .commit_edit(change.edit)
            .ok_or(BridgeError::StaleEdit)?;
        #[cfg(feature = "media")]
        if change.audio {
            crate::audio::refresh_effect_mix(edited);
        }
        #[cfg(not(feature = "media"))]
        let _ = (change.audio, edited);
        Ok(true)
    }
}
