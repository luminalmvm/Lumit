use crate::{Dropped, MAX_DROPPED};
use lumit_core::model::{MediaRef, ProjectItem};
use lumit_core::{model::Document, ops::Op};
use lumit_project::moved::{resolve_among, MovedFiles};
use lumit_project::{comp_size_is_sane, resolve_all_media, Resolved};
use std::path::Path;
use uuid::Uuid;

/// More edits than this in one batch and it is not one a person made: the
/// largest real one is a paste of a few thousand layers.
const MAX_BATCHED: usize = 100_000;

fn weight(op: &Op, room: usize) -> usize {
    match op {
        Op::Batch { ops } => ops.iter().fold(1, |so_far, op| {
            if so_far > room {
                so_far
            } else {
                so_far + weight(op, room - so_far)
            }
        }),
        _ => 1,
    }
}

/// Whether this machine will hold an edit from a peer. What opening a file
/// checks is checked here: a composition's size, which every raster made for
/// it is multiplied by. And how many edits it is, since each is work done
/// while everyone else's edits wait.
pub(crate) fn sane(op: &Op) -> bool {
    weight(op, MAX_BATCHED) <= MAX_BATCHED && sized(op)
}

fn sized(op: &Op) -> bool {
    match op {
        Op::Batch { ops } => ops.iter().all(sized),
        Op::AddItem { item, .. } => match &**item {
            ProjectItem::Composition(comp) => comp_size_is_sane(comp.width, comp.height),
            _ => true,
        },
        Op::SetCompSettings { width, height, .. } | Op::CropCompToRegion { width, height, .. } => {
            comp_size_is_sane(*width, *height)
        }
        _ => true,
    }
}

pub(crate) fn sane_document(doc: &Document) -> bool {
    doc.items.iter().all(|item| match item {
        ProjectItem::Composition(comp) => comp_size_is_sane(comp.width, comp.height),
        _ => true,
    })
}

/// What each of the first [`MAX_DROPPED`] of `refused`, the edits a return
/// dropped, was to, by the names in `before`, this machine's document from
/// just before the merge.
pub(crate) fn dropped(refused: &[Op], before: &Document) -> Vec<Dropped> {
    let named = |op: &Op| {
        let (item, layer) = serde_json::to_value(op)
            .ok()
            .and_then(|op| target(&op, before))
            .unzip();
        Dropped {
            step: op.name().to_owned(),
            item,
            layer: layer.flatten(),
        }
    };
    refused.iter().take(MAX_DROPPED).map(named).collect()
}

/// The name of what an edit, as JSON, was to, and of its layer if it was to
/// one. An edit inside a composition says which in a field called `comp`,
/// and one to a layer names that in `layer`. An edit to a project item names
/// it in `id`. So this needs no list of them. A batch is the first of its
/// edits that names anything `before` still has.
fn target(op: &serde_json::Value, before: &Document) -> Option<(String, Option<String>)> {
    let id = |field: &str| Uuid::try_parse(op.get(field)?.as_str()?).ok();
    if let Some(comp) = id("comp").and_then(|comp| before.comp(comp)) {
        let layer = id("layer").and_then(|id| comp.layers.iter().find(|layer| layer.id == id));
        return Some((comp.name.clone(), layer.map(|layer| layer.name.clone())));
    }
    if let Some(item) = id("id").and_then(|item| before.item(item)) {
        return Some((item.name().to_owned(), None));
    }
    let inside = op.get("ops")?.as_array()?;
    inside.iter().find_map(|op| target(op, before))
}

/// Point the footage a peer's edit names, or the proxy of some, at this
/// machine's copy of it. `have` is the document here and `root` the folder
/// this machine keeps the project's footage under.
pub(crate) fn place(op: &mut Op, have: &Document, root: Option<&Path>) {
    let mut named = Vec::new();
    media_in(op, &mut named);
    let mut moved = MovedFiles::of(named);
    place_among(op, have, root, &mut moved);
}

fn media_in<'a>(op: &'a Op, named: &mut Vec<&'a MediaRef>) {
    match op {
        Op::Batch { ops } => ops.iter().for_each(|op| media_in(op, named)),
        Op::AddItem { item, .. } => {
            if let ProjectItem::Footage(footage) = &**item {
                named.push(&footage.media);
            }
        }
        Op::SetMediaRef { media, .. } => named.push(media),
        Op::SetItemProxy {
            proxy: Some(proxy), ..
        } => named.push(&proxy.media),
        _ => {}
    }
}

fn place_among(op: &mut Op, have: &Document, root: Option<&Path>, moved: &mut MovedFiles) {
    match op {
        Op::Batch { ops } => ops
            .iter_mut()
            .for_each(|op| place_among(op, have, root, moved)),
        Op::AddItem { item, .. } => {
            if let ProjectItem::Footage(footage) = &mut **item {
                find(&mut footage.media, have.packed_ref(footage.id), root, moved);
            }
        }
        Op::SetMediaRef { id, media } => find(media, have.packed_ref(*id), root, moved),
        Op::SetItemProxy {
            id,
            proxy: Some(proxy),
        } => find(&mut proxy.media, proxy_of(have, *id), root, moved),
        _ => {}
    }
}

/// Keep the path this machine already has when the peer means the same file,
/// which is every relink a peer makes to its own copy. Otherwise look for the
/// file under `root`, by name and then by fingerprint. Not found is not an
/// error: the item shows as missing here until it is relinked.
fn find(media: &mut MediaRef, had: Option<&MediaRef>, root: Option<&Path>, moved: &mut MovedFiles) {
    if let Some(had) = had {
        let same = match (&had.fingerprint, &media.fingerprint) {
            (Some(a), Some(b)) => a.likely_same_content(b),
            _ => false,
        };
        if same && !had.absolute_path.is_empty() {
            media.absolute_path.clone_from(&had.absolute_path);
            if Path::new(&had.absolute_path).is_file() {
                return;
            }
        }
    }
    // A name with no fingerprint beside it is not enough. Whatever this
    // machine holds the original of it will send to whoever asks, and a peer
    // that could name any file kept beside the project would be sent it.
    if media.fingerprint.is_none() {
        return;
    }
    if let Some(root) = root {
        if let Resolved::Found { path, .. } = resolve_among(media, root, &[], moved) {
            media.absolute_path = path.to_string_lossy().into_owned();
        }
    }
}

fn proxy_of(have: &Document, id: Uuid) -> Option<&MediaRef> {
    have.proxy(id).map(|proxy| &proxy.media)
}

/// Make the host's document usable on a guest. Nothing in the host's file is
/// in a guest's, so nothing is marked as packed. What is this machine's own
/// carries over from the document it had, `have`: where its footage is, its
/// cache folder and its panel layout.
///
/// A guest's copy has an id of its own. The crash journal is filed by it, so
/// two Lumits on one machine would otherwise write the same one.
pub(crate) fn settle(doc: &mut Document, have: Option<&Document>, root: Option<&Path>) {
    doc.id = have.map_or_else(Uuid::now_v7, |have| have.id);
    doc.packed.clear();
    doc.ui_state = have.and_then(|have| have.ui_state.clone());
    doc.cache_location = have.and_then(|have| have.cache_location.clone());
    if let Some(have) = have {
        carry(doc, have);
    }
    if let Some(root) = root {
        resolve_all_media(doc, root, &[]);
    }
    // The same rule as [`find`]: what the host named without a fingerprint
    // is not this machine's file on the strength of its name.
    for item in &mut doc.items {
        if let ProjectItem::Footage(footage) = item {
            if footage.media.fingerprint.is_none() {
                footage.media.absolute_path.clear();
            }
        }
    }
}

pub(crate) fn carry(doc: &mut Document, have: &Document) {
    let none = &mut MovedFiles::of([]);
    for item in &mut doc.items {
        if let ProjectItem::Footage(footage) = item {
            find(&mut footage.media, have.packed_ref(footage.id), None, none);
        }
    }
    for (id, proxy) in &mut doc.proxies {
        find(&mut proxy.media, proxy_of(have, *id), None, none);
    }
}
