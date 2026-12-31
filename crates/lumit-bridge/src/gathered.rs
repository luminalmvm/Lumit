use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lumit_core::model::{Document, FootageItem, ProjectItem};
use lumit_core::ops::{self, Op};
#[cfg(feature = "media")]
use lumit_media::sequence::MediaSource;
use uuid::Uuid;

use crate::api::BridgeError;

const MOST_AT_ONCE: usize = 2_500;

pub(crate) struct Gathered {
    pub(crate) left_out: u32,
    doc: Document,
    ops: Vec<(Op, Op)>,
    edits: Vec<(Op, Op)>,
    bins: HashMap<String, usize>,
    filed: Vec<(Uuid, Vec<Uuid>)>,
    #[cfg(feature = "media")]
    to_read: Vec<MediaSource>,
}

impl Gathered {
    pub(crate) fn new(doc: Document) -> Self {
        Self {
            left_out: 0,
            doc,
            ops: Vec::new(),
            edits: Vec::new(),
            bins: HashMap::new(),
            filed: Vec::new(),
            #[cfg(feature = "media")]
            to_read: Vec::new(),
        }
    }

    pub(crate) fn in_folder(&mut self, parent: Option<Uuid>) -> Result<(), BridgeError> {
        if let Some(id) = parent {
            let folder = self.doc.folder(id).ok_or(BridgeError::InvalidItem)?;
            self.filed.push((id, folder.children.clone()));
            self.bins.insert(String::new(), 0);
        }
        Ok(())
    }

    pub(crate) fn footage(
        &mut self,
        item: FootageItem,
        bin: Option<&str>,
    ) -> Result<(), BridgeError> {
        let file = PathBuf::from(&item.media.absolute_path);
        let run = item.sequence.is_some();
        if run && run_in(&self.doc, &file).is_some() {
            return Ok(());
        }
        let id = item.id;
        self.add(Op::AddItem {
            index: self.doc.items.len(),
            item: Box::new(ProjectItem::Footage(item)),
        })?;
        if let Some(bin) = bin.or_else(|| self.bins.contains_key("").then_some("")) {
            self.bin(bin)?.push(id);
        }
        #[cfg(feature = "media")]
        self.to_read.push(source(file, run));
        Ok(())
    }

    #[cfg(feature = "media")]
    pub(crate) fn layered(
        &mut self,
        file: &Path,
        layered: &crate::layered::Layered,
        bin: Option<&str>,
    ) -> Result<(), BridgeError> {
        let (ops, left_out) = layered.place(&self.doc, file)?;
        let mut folders = Vec::new();
        for op in &ops {
            match op {
                Op::AddItem { item, .. } => {
                    if let ProjectItem::Folder(folder) = item.as_ref() {
                        folders.push(folder.id);
                    }
                }
                Op::SetFolderChildren { children, .. } => {
                    folders.retain(|id| !children.contains(id));
                }
                _ => {}
            }
        }
        let edit = Op::Batch { ops };
        let was = ops::apply(&mut self.doc, &edit).map_err(BridgeError::OpError)?;
        self.close();
        self.edits.push((edit, was));
        self.left_out += left_out;
        if let Some(bin) = bin.or_else(|| self.bins.contains_key("").then_some("")) {
            let auto = &self.doc.auto_folders;
            let auto = [auto.compositions, auto.solids];
            folders.retain(|id| !auto.contains(&Some(*id)));
            self.bin(bin)?.extend(folders);
        }
        self.to_read.extend(layered.sources(file));
        Ok(())
    }

    fn bin(&mut self, bin: &str) -> Result<&mut Vec<Uuid>, BridgeError> {
        let mut parent = self.bins.get("").copied();
        let mut key = String::new();
        for name in bin.split('/').filter(|s| !s.is_empty()) {
            key.push_str(name);
            key.push('/');
            let at = match self.bins.get(&key).copied() {
                Some(at) => at,
                None => {
                    let (id, made) = ops::new_folder_ops(&self.doc, name, None);
                    for op in made {
                        self.add(op)?;
                    }
                    if let Some((_, children)) = parent.and_then(|at| self.filed.get_mut(at)) {
                        children.push(id);
                    }
                    self.filed.push((id, Vec::new()));
                    self.bins.insert(key.clone(), self.filed.len() - 1);
                    self.filed.len() - 1
                }
            };
            parent = Some(at);
        }
        let at = parent.ok_or(BridgeError::InvalidItem)?;
        let (_, children) = self.filed.get_mut(at).ok_or(BridgeError::InvalidItem)?;
        Ok(children)
    }

    fn add(&mut self, op: Op) -> Result<(), BridgeError> {
        let was = ops::apply(&mut self.doc, &op).map_err(BridgeError::OpError)?;
        self.ops.push((op, was));
        if self.ops.len() >= MOST_AT_ONCE {
            self.close();
        }
        Ok(())
    }

    fn close(&mut self) {
        let held = std::mem::take(&mut self.ops);
        let (ops, mut was): (Vec<Op>, Vec<Op>) = held.into_iter().unzip();
        was.reverse();
        if ops.len() > 1 {
            self.edits.push((Op::Batch { ops }, Op::Batch { ops: was }));
        } else {
            self.edits.extend(ops.into_iter().zip(was));
        }
    }

    pub(crate) fn finish(&mut self) -> Result<Vec<(Op, Op)>, BridgeError> {
        for (folder, children) in std::mem::take(&mut self.filed) {
            if !children.is_empty() {
                self.add(Op::SetFolderChildren { folder, children })?;
            }
        }
        self.close();
        Ok(std::mem::take(&mut self.edits))
    }

    pub(crate) fn read_ahead(self) {
        #[cfg(feature = "media")]
        for source in self.to_read {
            crate::probe::request(source);
        }
    }
}

pub(crate) fn run_in(doc: &Document, first: &Path) -> Option<Uuid> {
    doc.items.iter().find_map(|item| match item {
        ProjectItem::Footage(f)
            if f.sequence.is_some() && Path::new(&f.media.absolute_path) == first =>
        {
            Some(f.id)
        }
        _ => None,
    })
}

#[cfg(feature = "media")]
pub(crate) fn source(file: PathBuf, run: bool) -> MediaSource {
    MediaSource {
        path: file,
        sequence_fps: run.then(|| {
            let r = lumit_core::model::SequenceRef::default().frame_rate;
            (r.num(), r.den())
        }),
        ..Default::default()
    }
}
