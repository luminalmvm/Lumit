use crate::api::BridgeError;
use lumit_core::{model::Document, ops::Op};
use uuid::Uuid;

pub(crate) fn ops(
    doc: &Document,
    source: Uuid,
    separate: bool,
) -> Result<(Uuid, Vec<Op>), BridgeError> {
    let (id, ops, _) = with_ids(doc, source, separate)?;
    Ok((id, ops))
}

pub(crate) fn with_ids(
    doc: &Document,
    source: Uuid,
    separate: bool,
) -> Result<(Uuid, Vec<Op>, lumit_core::edits::identity::Remap), BridgeError> {
    use lumit_core::model::ProjectItem;
    use std::collections::HashMap;

    let root = Uuid::now_v7();
    let mut copies: HashMap<Uuid, Uuid> = HashMap::from([(source, root)]);
    let mut order = vec![source];
    let mut next = 0;
    while separate && next < order.len() {
        let comp = doc.comp(order[next]).ok_or(BridgeError::InvalidComp)?;
        for nested in crate::edits::nested_comps(doc, comp) {
            if let std::collections::hash_map::Entry::Vacant(slot) = copies.entry(nested) {
                slot.insert(Uuid::now_v7());
                order.push(nested);
            }
        }
        next += 1;
    }

    let mut names: Vec<String> = doc.items.iter().map(|i| i.name().to_owned()).collect();
    let mut folders: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    let mut made = Vec::new();
    for id in &order {
        let mut comp = doc.comp(*id).ok_or(BridgeError::InvalidComp)?.clone();
        let copy = *copies.get(id).ok_or(BridgeError::InvalidComp)?;
        comp.id = copy;
        comp.extra.remove("cut_graphic");
        if let Some(mut template) = comp.template().map(|t| (*t).clone()) {
            (template.library, template.version, template.saved) = (None, 0, None);
            comp.set_template(Some(&template));
        }
        let base = format!("{} copy", comp.name);
        comp.name = (1..)
            .map(|n| {
                if n == 1 {
                    base.clone()
                } else {
                    format!("{base} {n}")
                }
            })
            .find(|name| !names.contains(name))
            .unwrap_or_default();
        names.push(comp.name.clone());
        crate::edits::visit_comp_refs(&mut comp, &mut |nested| {
            if let Some(copy) = copies.get(nested) {
                *nested = *copy;
            }
        });
        made.push(comp);
        let home = doc.items.iter().find_map(|i| match i {
            ProjectItem::Folder(f) if f.children.contains(id) => Some(f),
            _ => None,
        });
        if let Some(folder) = home {
            let children = folders
                .entry(folder.id)
                .or_insert_with(|| folder.children.clone());
            let at = children
                .iter()
                .position(|c| c == id)
                .map_or(children.len(), |i| i + 1);
            children.insert(at, copy);
        }
    }
    let mut ids = lumit_render::passes::fresh_ids_keeping_parts(doc, &mut made)
        .ok_or(BridgeError::InvalidComp)?;
    let mut ops: Vec<Op> = made
        .into_iter()
        .enumerate()
        .map(|(n, comp)| Op::AddItem {
            index: doc.items.len() + n,
            item: Box::new(ProjectItem::Composition(comp)),
        })
        .collect();
    for (id, copy) in &copies {
        if let Some(label) = doc.item_labels.get(id) {
            ops.push(Op::SetItemLabel {
                id: *copy,
                label: *label,
            });
        }
    }
    for (folder, children) in folders {
        ops.push(Op::SetFolderChildren { folder, children });
    }
    ids.extend(copies);
    Ok((root, ops, ids))
}
