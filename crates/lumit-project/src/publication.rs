use super::*;
use std::sync::Arc;

#[derive(Default)]
pub struct Restore(Arc<str>);

pub fn snapshot(document: &Document, dir: &Path) -> Result<(Document, Restore), ProjectError> {
    let mut doc = rebase_for_save(document, dir);
    let unused = lumit_core::sequence::ownership::unused_artwork(&doc);
    if unused.is_empty() {
        return Ok((doc, Restore::default()));
    }
    let mut ops = Vec::new();
    let mut extra = Vec::new();
    let items = std::mem::take(&mut doc.items);
    doc.items.reserve(items.len() - unused.len());
    for (index, mut item) in items.into_iter().enumerate() {
        let id = item.id();
        if unused.contains(&id) {
            ops.push(Op::AddItem {
                index,
                item: Box::new(item),
            });
            if let Some(label) = doc.item_labels.remove(&id) {
                extra.push(Op::SetItemLabel { id, label });
            }
            if let Some(comment) = doc.item_comments.remove(&id) {
                extra.push(Op::SetItemComment { id, comment });
            }
        } else {
            if let ProjectItem::Folder(folder) = &mut item {
                if folder.children.iter().any(|child| unused.contains(child)) {
                    extra.push(Op::SetFolderChildren {
                        folder: id,
                        children: folder.children.clone(),
                    });
                    folder.children.retain(|child| !unused.contains(child));
                }
            }
            doc.items.push(item);
        }
    }
    ops.extend(extra);
    let mut prefix = serde_json::to_string(&Op::Batch { ops })?;
    prefix.push('\n');
    Ok((doc, Restore(prefix.into())))
}

impl JournalFile {
    pub fn checkpoint(&self) -> u64 {
        crate::journal_queue::settle(&self.path);
        self.size().max(self.restore.len() as u64)
    }

    pub fn saved(&mut self, bytes: u64, restore: &Restore) -> Result<(), ProjectError> {
        self.keep_after(bytes, &restore.0)?;
        self.restore = restore.0.clone();
        Ok(())
    }

    pub(super) fn keep_after(&self, bytes: u64, prefix: &str) -> Result<(), ProjectError> {
        crate::journal_queue::flush();
        let mut all = match lumit_ingress::files::open(&self.path) {
            Ok(all) => all,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if bytes >= lumit_ingress::files::len(&self.path)? {
            drop(all);
            return self.clear();
        }

        let beside = self.path.with_extension("tmp");
        all.seek(SeekFrom::Start(bytes))?;
        let mut writer = lumit_ingress::files::create(&beside)?;
        writer.write_all(prefix.as_bytes())?;
        std::io::copy(&mut all, &mut writer)?;
        drop(writer);
        drop(all);
        lumit_ingress::files::rename(&beside, &self.path)?;
        Ok(())
    }

    pub fn carry_snapshot(&mut self, restore: Restore) {
        self.restore = restore.0;
    }
}
