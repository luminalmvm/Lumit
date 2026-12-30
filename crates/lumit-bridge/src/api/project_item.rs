use std::sync::{Arc, RwLock};

use flutter_rust_bridge::frb;
use lumit_core::model::ProjectItem;
use uuid::Uuid;

use crate::api::{
    composition::CompositionReference, folder::FolderReference, footage::FootageReference,
    project::ProjectReference, solid::SolidReference, state::LumitBridgeState, BridgeError,
};

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeUsedRange {
    pub item: Uuid,
    pub start: f64,
    pub end: f64,
}

impl ProjectReference {
    #[frb(ignore)]
    pub(crate) fn item_snapshot(&self) -> Result<Arc<lumit_core::model::Document>, BridgeError> {
        let state = self.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        Ok(state.store.snapshot())
    }

    #[frb(sync)]
    pub fn used_item_ids(&self) -> Result<Vec<Uuid>, BridgeError> {
        Ok(self.item_snapshot()?.used_items().into_iter().collect())
    }

    /// The stretches of each item that compositions show, in seconds of the
    /// item's own time.
    pub fn used_ranges(&self) -> Result<Vec<BridgeUsedRange>, BridgeError> {
        Ok(self
            .item_snapshot()?
            .used_ranges()
            .into_iter()
            .flat_map(|(item, ranges)| {
                ranges
                    .into_iter()
                    .map(move |(start, end)| BridgeUsedRange { item, start, end })
            })
            .collect())
    }
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemReference {
    Footage(FootageReference),
    Solid(SolidReference),
    Composition(CompositionReference),
    Folder(FolderReference),
}

#[frb(name = "ItemInfo")]
#[frb(non_opaque)]
pub struct LumitProjectItemInfo {
    pub name: String,
}

/// The reference naming `item` in `project`.
///
/// One place rather than inline at each site, because both `get_items` (the
/// panel's roots) and `FolderReference::get_children` (everything nested) build
/// these, and a new `ProjectItem` variant must not be able to reach only one of
/// them — the compiler catches the missing arm here, once.
#[frb(ignore)]
pub(crate) fn item_reference(project: Uuid, item: &ProjectItem) -> ItemReference {
    match item {
        ProjectItem::Composition(_) => {
            ItemReference::Composition(CompositionReference::new(project, item.id()))
        }
        ProjectItem::Folder(_) => ItemReference::Folder(FolderReference::new(project, item.id())),
        ProjectItem::Solid(_) => ItemReference::Solid(SolidReference::new(project, item.id())),
        ProjectItem::Footage(_) => {
            ItemReference::Footage(FootageReference::new(project, item.id()))
        }
    }
}

impl ItemReference {
    #[frb(sync)]
    pub fn equals(&self, item: &ItemReference) -> bool {
        self == item
    }

    /// The project this item belongs to.
    #[frb(ignore)]
    pub(crate) fn project_id(&self) -> Uuid {
        match self {
            ItemReference::Footage(r) => r.project_id(),
            ItemReference::Solid(r) => r.project_id(),
            ItemReference::Composition(r) => r.project_id(),
            ItemReference::Folder(r) => r.project_id(),
        }
    }

    /// The item's own id, whatever kind it is.
    #[frb(ignore)]
    pub(crate) fn item_id(&self) -> Uuid {
        match self {
            ItemReference::Footage(r) => r.id(),
            ItemReference::Solid(r) => r.id(),
            ItemReference::Composition(r) => r.id(),
            ItemReference::Folder(r) => r.id(),
        }
    }

    /// Commit `op` against this item's project.
    #[frb(ignore)]
    fn commit(&self, op: lumit_core::ops::Op) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(())
    }

    /// Rename the item — the panel's in-place rename.
    ///
    /// A blank name is refused rather than applied, matching v0: the field keeps
    /// the old name instead of the row losing its label.
    #[frb(sync)]
    pub fn rename(&self, name: String) -> Result<(), BridgeError> {
        if name.trim().is_empty() {
            return Err(BridgeError::EmptyName);
        }
        // Confirm the item exists before committing, so an unknown id is a calm
        // error rather than a failed op.
        self.item()?;
        self.commit(lumit_core::ops::Op::RenameItem {
            id: self.item_id(),
            name,
        })
    }

    /// Delete the item as one undo step. A folder takes everything inside it,
    /// and the layers, effects and boxes using any of it go too
    /// ([`lumit_core::ops::delete_item_ops`]).
    #[frb(sync)]
    pub fn delete(&self) -> Result<(), BridgeError> {
        let project = self.project()?;
        let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
        let doc = project.store.snapshot();
        let ops = lumit_core::ops::delete_item_ops(&doc, self.item_id())
            .ok_or(BridgeError::InvalidItem)?;
        let op = lumit_core::ops::Op::Batch { ops };
        let op = crate::freed::in_place(&project.store, &doc, op);
        project.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(())
    }

    /// **Duplicate**: a copy of this item under a free name ("Shot copy"),
    /// filed just after it, with its colour tag and proxy. A folder's copy
    /// holds copies of everything inside it, keeping their names, and a comp
    /// copied that way shares the comps it nests. One undo step.
    #[frb(sync)]
    pub fn duplicate(&self) -> Result<ItemReference, BridgeError> {
        let id = self.item_id();
        let proj = self.project()?;
        let (ops, copy) = {
            let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = p.store.snapshot();
            let mut copier = Copier {
                doc: &doc,
                names: doc.project_items().map(|i| i.name().to_owned()).collect(),
                seen: Vec::new(),
                made: Vec::new(),
                after: Vec::new(),
            };
            let copy = copier.copy(id, true).ok_or(BridgeError::InvalidItem)?;
            let mut ops: Vec<lumit_core::ops::Op> = copier
                .made
                .into_iter()
                .enumerate()
                .map(|(n, item)| lumit_core::ops::Op::AddItem {
                    index: doc.items.len() + n,
                    item: Box::new(item),
                })
                .collect();
            ops.append(&mut copier.after);
            let home = doc.items.iter().find_map(|i| match i {
                ProjectItem::Folder(f) if f.children.contains(&id) => Some(f),
                _ => None,
            });
            if let Some(folder) = home {
                let mut children = folder.children.clone();
                let at = children
                    .iter()
                    .position(|c| *c == id)
                    .map_or(children.len(), |i| i + 1);
                children.insert(at, copy);
                ops.push(lumit_core::ops::Op::SetFolderChildren {
                    folder: folder.id,
                    children,
                });
            }
            (ops, copy)
        };
        self.commit(lumit_core::ops::Op::Batch { ops })?;
        let project = self.project_id();
        Ok(match self {
            ItemReference::Footage(_) => {
                ItemReference::Footage(FootageReference::new(project, copy))
            }
            ItemReference::Solid(_) => ItemReference::Solid(SolidReference::new(project, copy)),
            ItemReference::Composition(_) => {
                ItemReference::Composition(CompositionReference::new(project, copy))
            }
            ItemReference::Folder(_) => ItemReference::Folder(FolderReference::new(project, copy)),
        })
    }

    /// How many uses in compositions a delete of this item would take with
    /// it, so the panel can ask first.
    #[frb(sync)]
    pub fn uses(&self) -> Result<u32, BridgeError> {
        let ops = self.delete_ops()?;
        let uses = ops
            .iter()
            .filter(|op| !matches!(op, lumit_core::ops::Op::RemoveItem { .. }))
            .count();
        Ok(u32::try_from(uses).unwrap_or(u32::MAX))
    }

    /// The layers that show this item, in the order the project holds them:
    /// a layer whose source it is, or a Sequence layer with a clip of it.
    #[frb(sync)]
    pub fn used_by(&self) -> Result<Vec<crate::api::layer::LayerReference>, BridgeError> {
        use lumit_core::ops::Op;
        let project = self.project_id();
        Ok(self
            .delete_ops()?
            .into_iter()
            .filter_map(|op| match op {
                Op::RemoveLayer { comp, layer }
                | Op::SetSequenceClips { comp, layer, .. }
                | Op::SetLayerGraphInputs { comp, layer, .. }
                | Op::SpliceSequence { comp, layer, .. } => {
                    Some(crate::api::layer::LayerReference::new(project, comp, layer))
                }
                _ => None,
            })
            .collect())
    }

    #[frb(ignore)]
    fn delete_ops(&self) -> Result<Vec<lumit_core::ops::Op>, BridgeError> {
        let proj = self.project()?;
        let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        lumit_core::ops::delete_item_ops(&p.store.snapshot(), self.item_id())
            .ok_or(BridgeError::InvalidItem)
    }

    /// Move the item back to the panel root: remove it from every folder that
    /// lists it, as one undo step. Already at the root is a calm no-op.
    #[frb(sync)]
    pub fn move_to_root(&self) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let id = self.item_id();

        let ops = {
            let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = p.store.snapshot();
            if doc.item(id).is_none() {
                return Err(BridgeError::InvalidItem);
            }
            doc.items
                .iter()
                .filter_map(|pi| match pi {
                    ProjectItem::Folder(f) if f.children.contains(&id) => {
                        Some(lumit_core::ops::Op::SetFolderChildren {
                            folder: f.id,
                            children: f.children.iter().copied().filter(|c| *c != id).collect(),
                        })
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        match ops.len() {
            // Nothing lists it — it is already at the root.
            0 => Ok(()),
            1 => self.commit(ops.into_iter().next().ok_or(BridgeError::InvalidItem)?),
            // One undo step for the whole move, however many folders listed it.
            _ => self.commit(lumit_core::ops::Op::Batch { ops }),
        }
    }

    /// File the item into `folder`: out of whatever folder listed it, onto the
    /// end of that one, as one undo step.
    ///
    /// The composition is the engine's ([`lumit_core::ops::move_to_folder_ops`]),
    /// and so are the refusals: an item or folder that no longer exists is
    /// [`BridgeError::InvalidItem`], and a folder asked to move inside itself or
    /// its own descendant is [`BridgeError::FolderCycle`] — that move would take
    /// the branch off the panel root with nothing left to drag it back by.
    /// Filing something where it already sits is a calm no-op rather than an
    /// undo step that changed nothing.
    #[frb(sync)]
    pub fn move_to_folder(&self, folder: Uuid) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let id = self.item_id();

        let ops = {
            let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = p.store.snapshot();
            if doc.item(id).is_none() || doc.folder(folder).is_none() {
                return Err(BridgeError::InvalidItem);
            }
            lumit_core::ops::move_to_folder_ops(&doc, id, folder).ok_or(BridgeError::FolderCycle)?
        };

        match ops.len() {
            // It is already there.
            0 => Ok(()),
            1 => self.commit(ops.into_iter().next().ok_or(BridgeError::InvalidItem)?),
            // One undo step for the whole move, however many folders it touched.
            _ => self.commit(lumit_core::ops::Op::Batch { ops }),
        }
    }

    fn project(&self) -> Result<Arc<RwLock<LumitBridgeState>>, BridgeError> {
        crate::api::state::lookup::project(self.project_id())
    }

    fn item(&self) -> Result<ProjectItem, BridgeError> {
        let proj = self.project()?;
        let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let snapshot = p.store.snapshot();
        let item = snapshot
            .item(self.item_id())
            .ok_or(BridgeError::InvalidItem)?;
        Ok(item.clone())
    }

    #[frb(sync)]
    pub fn name(&self) -> Result<String, BridgeError> {
        let item = self.item()?;

        Ok(item.name().to_string())
    }

    /// Whether any composition places this item as a layer — the panel's
    /// `in use` badge (docs/07 §3.1, docs/15 §12A.3a).
    ///
    /// Direct placement only, deliberately, and that rule is the engine's
    /// ([`lumit_core::model::Document::item_is_used`]): the badge says "a layer
    /// somewhere names this", not "some render might reach it", so it does not
    /// come and go as an unrelated comp is nested elsewhere.
    #[frb(sync)]
    pub fn is_used(&self) -> Result<bool, BridgeError> {
        let proj = self.project()?;
        let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = p.store.snapshot();
        let id = self.item_id();
        if doc.item(id).is_none() {
            return Err(BridgeError::InvalidItem);
        }
        Ok(doc.item_is_used(id))
    }

    /// This item's colour tag: an index into the same label palette a layer's
    /// chip uses, `0` for untagged. Every item of a project saved
    /// before tags existed answers 0.
    #[frb(sync)]
    pub fn label(&self) -> Result<u8, BridgeError> {
        let proj = self.project()?;
        let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = p.store.snapshot();
        let id = self.item_id();
        if doc.item(id).is_none() {
            return Err(BridgeError::InvalidItem);
        }
        Ok(doc.item_label(id))
    }

    /// Tag this item, or untag it with `0`. One undo step.
    ///
    /// Untagging leaves the document exactly as it was found — the engine
    /// stores tags as a map beside the items and removes the entry rather than
    /// writing a zero — so a project nobody has tagged gains no line in the
    /// file.
    #[frb(sync)]
    pub fn set_label(&self, label: u8) -> Result<(), BridgeError> {
        self.item()?;
        self.commit(lumit_core::ops::Op::SetItemLabel {
            id: self.item_id(),
            label,
        })
    }
}

pub(super) fn leave_the_library(comp: &mut lumit_core::model::Composition) {
    if let Some(mut template) = comp.template().map(|t| (*t).clone()) {
        (template.library, template.version, template.saved) = (None, 0, None);
        comp.set_template(Some(&template));
    }
}

/// Builds the copies [`ItemReference::duplicate`] adds, children before the
/// folder that holds them.
struct Copier<'a> {
    doc: &'a lumit_core::model::Document,
    names: Vec<String>,
    /// Every item copied so far, so a folder that holds itself stops.
    seen: Vec<Uuid>,
    made: Vec<ProjectItem>,
    /// What the project keeps beside each item, set once the copies exist.
    after: Vec<lumit_core::ops::Op>,
}

impl Copier<'_> {
    fn copy(&mut self, id: Uuid, rename: bool) -> Option<Uuid> {
        if self.seen.contains(&id) {
            return None;
        }
        self.seen.push(id);
        let mut item = self
            .doc
            .item(id)
            .filter(|i| !i.is_private_artwork())?
            .clone();
        let copy = Uuid::now_v7();
        match &mut item {
            ProjectItem::Footage(f) => f.id = copy,
            ProjectItem::Solid(s) => s.id = copy,
            ProjectItem::Composition(c) => {
                let c = Arc::make_mut(c);
                c.id = copy;
                leave_the_library(c);
                lumit_render::passes::fresh_ids_keeping_parts(self.doc, std::slice::from_mut(c))?;
            }
            ProjectItem::Folder(f) => {
                f.id = copy;
                f.children = std::mem::take(&mut f.children)
                    .into_iter()
                    .filter_map(|child| self.copy(child, false))
                    .collect();
            }
        }
        // Comps are found by name, so a comp copy always gets a name of its own.
        if rename || matches!(item, ProjectItem::Composition(_)) {
            let base = format!("{} copy", item.name());
            let name = (1..)
                .map(|n| {
                    if n == 1 {
                        base.clone()
                    } else {
                        format!("{base} {n}")
                    }
                })
                .find(|name| !self.names.contains(name))
                .unwrap_or(base);
            self.names.push(name.clone());
            item.set_name(name);
        }
        self.after
            .extend(crate::edits::item_notes(self.doc, id, copy));
        self.made.push(item);
        Some(copy)
    }
}

impl ProjectReference {
    #[frb(sync)]
    pub fn move_items(&self, items: Vec<Uuid>, folder: Option<Uuid>) -> Result<(), BridgeError> {
        let state = self.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let doc = state.store.snapshot();
        let mut ops = lumit_core::ops::folders::move_items_ops(&doc, &items, folder)
            .ok_or(BridgeError::InvalidItem)?;
        let op = match ops.len() {
            0 => return Ok(()),
            1 => ops.remove(0),
            _ => lumit_core::ops::Op::Batch { ops },
        };
        state.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(())
    }
}

impl FootageReference {
    /// When the file was last changed, in seconds since 1970, for the Project
    /// panel's Date column. `None` for a file that is not there.
    pub fn modified(&self) -> Result<Option<i64>, BridgeError> {
        let path = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let snapshot = proj.store.snapshot();
            let Some(ProjectItem::Footage(f)) = snapshot.item(self.id()) else {
                return Err(BridgeError::InvalidItem);
            };
            FootageReference::resolve_path(&proj, f)
        };
        Ok(path
            .and_then(|path| std::fs::metadata(path).ok()?.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_secs()).ok()))
    }
}
