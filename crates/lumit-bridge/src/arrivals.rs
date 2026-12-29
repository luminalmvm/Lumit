use std::path::PathBuf;

use lumit_core::model::{Composition, Document, Layer, ProjectItem};
use lumit_core::ops::{AutoFolderKind, Op};

use crate::api::state::LumitBridgeState;

pub(crate) fn file(doc: &Document, ops: &mut Vec<Op>) -> Vec<PathBuf> {
    let mut filed = [
        (AutoFolderKind::Compositions, Vec::new()),
        (AutoFolderKind::Solids, Vec::new()),
    ];
    let mut footage = Vec::new();
    for op in &*ops {
        let Op::AddItem { item, .. } = op else {
            continue;
        };
        if item.is_private_artwork() {
            continue;
        }
        match &**item {
            ProjectItem::Composition(comp) => filed[0].1.push(comp.id),
            ProjectItem::Solid(solid) => filed[1].1.push(solid.id),
            ProjectItem::Footage(f) => footage.push(PathBuf::from(&f.media.absolute_path)),
            ProjectItem::Folder(_) => {}
        }
    }
    for (kind, ids) in filed {
        if ids.is_empty() {
            continue;
        }
        let (folder, make) = crate::edits::ensure_auto_folder_ops(doc, kind);
        ops.extend(make);
        let mut children = doc
            .folder(folder)
            .map(|f| f.children.clone())
            .unwrap_or_default();
        children.extend(ids);
        ops.push(Op::SetFolderChildren { folder, children });
    }
    footage
}

pub(crate) fn name(state: &LumitBridgeState) -> String {
    let stem = state.path.as_deref().and_then(|path| path.file_stem());
    stem.map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn layers(
    doc: &Document,
    from: &Document,
    mut carrier: Composition,
    layers: Vec<Layer>,
    source: &str,
) -> Option<(Vec<Layer>, Vec<Op>)> {
    carrier.layers = layers;
    let (layers, mut ops) = lumit_project::bring::bring_layers(doc, from, carrier, source).ok()?;
    if !ops.is_empty() {
        for path in file(doc, &mut ops) {
            crate::probe::request(path);
        }
    }
    Some((layers, ops))
}
