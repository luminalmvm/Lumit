use super::*;

#[must_use]
pub fn move_items_ops(doc: &Document, items: &[Uuid], folder: Option<Uuid>) -> Option<Vec<Op>> {
    if let Some(folder) = folder {
        doc.folder(folder)?;
    }
    let loops = |id: Uuid| folder.is_some_and(|f| f == id || folder_descends_from(doc, f, id));
    let mut moving = std::collections::HashSet::new();
    let moved: Vec<Uuid> = items
        .iter()
        .copied()
        .filter(|id| doc.item(*id).is_some() && !loops(*id) && moving.insert(*id))
        .collect();
    let ops = doc.items.iter().filter_map(|i| {
        let ProjectItem::Folder(f) = i else {
            return None;
        };
        let kept = f.children.iter().copied().filter(|c| !moving.contains(c));
        let mut children: Vec<Uuid> = kept.collect();
        if folder == Some(f.id) {
            children.extend(&moved);
        }
        (children != f.children).then_some(Op::SetFolderChildren {
            folder: f.id,
            children,
        })
    });
    Some(ops.collect())
}

/// Whether `folder` sits anywhere inside `ancestor` — the cycle guard
/// [`move_to_folder_ops`] refuses on.
///
/// Walks children rather than parents, and remembers where it has been: a
/// document that already holds a cycle (one written by an older build, or by
/// hand) must make this answer, not spin.
pub(super) fn folder_descends_from(doc: &Document, folder: Uuid, ancestor: Uuid) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut queue = vec![ancestor];
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(f) = doc.folder(id) {
            if f.children.contains(&folder) {
                return true;
            }
            queue.extend(f.children.iter().copied());
        }
    }
    false
}

/// The next unused "Folder N" — the default name [`new_folder_ops`] gives.
///
/// Counts up past the names already taken rather than off the number of
/// folders: a project holding "Folder 1" and "Renders" must not offer
/// "Folder 2" only to collide the moment "Folder 1" is renamed away.
#[must_use]
pub(super) fn next_folder_name(doc: &Document) -> String {
    let taken: std::collections::HashSet<&str> = doc
        .items
        .iter()
        .filter(|i| matches!(i, ProjectItem::Folder(_)))
        .map(ProjectItem::name)
        .collect();
    (1..)
        .map(|n| format!("Folder {n}"))
        .find(|candidate| !taken.contains(candidate.as_str()))
        // `1..` is unbounded and `taken` is finite, so this always answers; the
        // fallback is here because nothing in an engine crate may panic
        // (docs/14 §4).
        .unwrap_or_else(|| "Folder".to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::store::DocumentStore;

    #[test]
    fn moving_several_items_at_once_matches_moving_each_and_is_one_undo_step() {
        let store = DocumentStore::new(Document::new());
        let made = |name: &str, parent: Option<Uuid>| {
            let (id, ops) = new_folder_ops(&store.snapshot(), name, parent);
            store.commit(Op::Batch { ops }).unwrap();
            id
        };
        let outer = made("Shoots", None);
        let target = made("Day one", Some(outer));
        let held = made("Notes", Some(target));
        let [first, second] = ["Camera A", "Camera B"].map(|name| made(name, Some(outer)));
        let loose = made("Sound", None);
        let before = store.snapshot();

        let picked = [second, outer, Uuid::now_v7(), target, loose, first];
        let each = DocumentStore::new(Document::clone(&before));
        for id in picked {
            if let Some(ops) = move_to_folder_ops(&each.snapshot(), id, target) {
                each.commit(Op::Batch { ops }).unwrap();
            }
        }
        let ops = move_items_ops(&before, &picked, Some(target)).unwrap();
        store.commit(Op::Batch { ops }).unwrap();
        let after = store.snapshot();
        assert_eq!(after.items, each.snapshot().items);
        let children = &after.folder(target).unwrap().children;
        assert_eq!(*children, [held, second, loose, first]);
        assert_eq!(after.folder(outer).unwrap().children, [target]);
        store.undo().unwrap();
        assert_eq!(store.snapshot().items, before.items);

        let ops = move_items_ops(&before, &[held, first, loose], None).unwrap();
        store.commit(Op::Batch { ops }).unwrap();
        let after = store.snapshot();
        assert_eq!(after.folder(outer).unwrap().children, [target, second]);
        assert!(after.folder(target).unwrap().children.is_empty());
        assert_eq!(move_items_ops(&after, &[held, loose], None), Some(vec![]));
        assert_eq!(move_items_ops(&after, &[held], Some(Uuid::now_v7())), None);
    }
}
