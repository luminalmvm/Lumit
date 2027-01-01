use crate::{wire::file_name, Dropped, MAX_DROPPED};
use lumit_core::model::{MediaRef, ProjectItem};
use lumit_core::{model::Document, ops::Op, store::DocumentStore};
use lumit_project::moved::{resolve_among, MovedFiles};
use lumit_project::{comp_size_is_sane, fingerprint_path, resolve_all_media, Resolved};
use parking_lot::Mutex;
use std::path::Path;
use std::sync::Arc;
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

pub(crate) fn reject(
    store: &lumit_core::store::DocumentStore,
    ids: &[u64],
    events: &crate::Events,
) -> Result<(), lumit_core::ops::OpError> {
    let mut copies: Vec<(Arc<Document>, Vec<Dropped>, usize)> = Vec::new();
    for &id in ids {
        let Some((op, before)) = store.reject_with_copy(id)? else {
            continue;
        };
        let entry = copies
            .iter_mut()
            .find(|(copy, _, _)| Arc::ptr_eq(copy, &before));
        if let Some((_, what, count)) = entry {
            *count += 1;
            if what.len() < MAX_DROPPED {
                what.extend(dropped(&[op], &before));
            }
        } else {
            let what = dropped(&[op], &before);
            copies.push((before, what, 1));
        }
    }
    for (before, what, count) in copies {
        crate::kept::keep_before(&before, count, &what);
        events(crate::Event::Dropped(what));
    }
    Ok(())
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
        Op::SetColourConfig {
            config: Some(config),
        } => named.push(config),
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
                let had = have.packed_ref(footage.id);
                find(
                    &mut footage.media,
                    had,
                    (have.id, Use::Footage),
                    root,
                    moved,
                );
            }
            if let ProjectItem::Composition(comp) = &mut **item {
                let file = comp.template_data_file();
                if let Some(own) = file.and_then(|file| own_data_file(have, comp.id, file)) {
                    Arc::make_mut(comp).set_template_data_file(own);
                }
            }
        }
        Op::SetMediaRef { id, media } => {
            let had = have.packed_ref(*id);
            find(media, had, (have.id, Use::Footage), root, moved);
        }
        Op::SetItemProxy { id, proxy } => {
            let (had, of) = (proxy_of(have, *id), (have.id, Use::Proxy));
            match proxy {
                Some(proxy) => find(&mut proxy.media, had, of, root, moved),
                None => let_go(of, had),
            }
        }
        Op::SetColourConfig { config } => {
            let (had, of) = (have.colour.config.as_ref(), (have.id, Use::Colour));
            match config {
                Some(config) => find(config, had, of, root, moved),
                None => let_go(of, had),
            }
        }
        Op::RemoveItem { id } => {
            let_go((have.id, Use::Footage), have.packed_ref(*id));
            let_go((have.id, Use::Proxy), proxy_of(have, *id));
        }
        Op::SetCompTemplateData {
            comp,
            data: Some(data),
        } => {
            if let Some(own) = own_data_file(have, *comp, &data.file) {
                data.file = own.to_owned();
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Footage,
    Proxy,
    Colour,
}

static LET_GO: Mutex<Vec<((Uuid, Use), MediaRef)>> = Mutex::new(Vec::new());

fn let_go(by: (Uuid, Use), had: Option<&MediaRef>) {
    let Some(had) = had.filter(|had| linked(had)) else {
        return;
    };
    let gone = (by, had.clone());
    let mut files = LET_GO.lock();
    files.retain(|file| *file != gone);
    files.push(gone);
}

pub(crate) fn unshare(store: &DocumentStore) {
    store.unshare();
    let doc = store.snapshot().id;
    LET_GO.lock().retain(|((of, _), _)| *of != doc);
}

fn same_content(own: &MediaRef, media: &MediaRef) -> bool {
    let Some(theirs) = &media.fingerprint else {
        return false;
    };
    let print = own.fingerprint.clone();
    let print = print.or_else(|| fingerprint_path(Path::new(&own.absolute_path)).ok());
    print.is_some_and(|own| own.likely_same_content(theirs))
}

/// Keep the path this machine already has when the peer means the same file.
/// Otherwise look among those peers' edits took out, then under `root`. Not
/// found is not an error: the item shows as missing here until it is relinked.
fn find(
    media: &mut MediaRef,
    had: Option<&MediaRef>,
    by: (Uuid, Use),
    root: Option<&Path>,
    moved: &mut MovedFiles,
) {
    let there = |media: &MediaRef| is_file(Path::new(&media.absolute_path));
    let had_file = had.filter(|had| !had.absolute_path.is_empty() && !there(media));
    if let Some(had) = had_file {
        let now = || MediaRef {
            fingerprint: None,
            ..had.clone()
        };
        if same_content(had, media) || same_content(&now(), media) {
            media.absolute_path.clone_from(&had.absolute_path);
        }
    }
    let own = had.filter(|had| is_own(had, media));
    if media.fingerprint.is_none() {
        if let Some(own) = own {
            media.clone_from(own);
        }
    }
    // A name with no fingerprint beside it is not enough. Whatever this
    // machine holds the original of it will send to whoever asks, and a peer
    // that could name any file kept beside the project would be sent it.
    if media.fingerprint.is_some() && !there(media) {
        if let Some(path) = took_out(by, media).or_else(|| under(root?, media, moved)) {
            media.absolute_path = path;
        }
    }
    let links = |media: &MediaRef| (media.absolute_path.clone(), media.fingerprint.clone());
    if had.is_some_and(|had| links(had) != links(media)) {
        let_go(by, had);
    }
}

fn took_out(by: (Uuid, Use), media: &MediaRef) -> Option<String> {
    let mut files = LET_GO.lock().clone();
    files.retain(|(of, file)| *of == by && same_content(file, media) && linked(file));
    Some(files.pop()?.1.absolute_path)
}

fn under(root: &Path, media: &MediaRef, moved: &mut MovedFiles) -> Option<String> {
    match resolve_among(media, root, &[], moved) {
        Resolved::Found { path, .. } => Some(path.to_string_lossy().into_owned()),
        Resolved::Missing => None,
    }
}

fn is_file(path: &Path) -> bool {
    lumit_core::connections::permits(path) && path.is_file()
}

fn linked(own: &MediaRef) -> bool {
    let path = Path::new(&own.absolute_path);
    let sent = lumit_project::shared_footage_dir();
    is_file(path) && !sent.is_some_and(|sent| path.starts_with(sent))
}

fn is_own(had: &MediaRef, media: &MediaRef) -> bool {
    let chosen = !had.by_name_only() && !had.absolute_path.is_empty();
    chosen && file_name(&had.relative_path) == file_name(&media.relative_path)
}

fn own_data_file<'a>(have: &'a Document, comp: Uuid, file: &str) -> Option<&'a str> {
    let own = have.comp(comp)?.template_data_file()?;
    (file_name(own) == file).then_some(own)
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
            let had = have.and_then(|have| have.packed_ref(footage.id));
            let own = had.is_some_and(|had| is_own(had, &footage.media));
            if footage.media.fingerprint.is_none() && !own {
                footage.media.absolute_path.clear();
            }
        }
    }
}

pub(crate) fn carry(doc: &mut Document, have: &Document) {
    let none = &mut MovedFiles::of([]);
    for item in &mut doc.items {
        if let ProjectItem::Footage(footage) = item {
            let had = have.packed_ref(footage.id);
            find(&mut footage.media, had, (have.id, Use::Footage), None, none);
        }
    }
    for (id, proxy) in &mut doc.proxies {
        let had = proxy_of(have, *id);
        find(&mut proxy.media, had, (have.id, Use::Proxy), None, none);
    }
    if let Some(config) = &mut doc.colour.config {
        let had = have.colour.config.as_ref();
        find(config, had, (have.id, Use::Colour), None, none);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::model::Composition;

    fn linked(id: u128, file: Option<&str>) -> ProjectItem {
        let mut made = serde_json::json!({
            "id": Uuid::from_u128(id),
            "name": "Card",
            "width": 1920,
            "height": 1080,
            "frame_rate": lumit_core::time::FrameRate::new(60, 1).unwrap(),
            "duration": lumit_core::time::Duration(lumit_core::time::Rational::new(30, 1).unwrap()),
            "background": lumit_core::model::LinearColour([0.0, 0.0, 0.0, 1.0]),
            "layers": [],
        });
        if let Some(file) = file {
            let table = serde_json::json!({ "columns": [], "rows": [] });
            made["template_data"] =
                serde_json::json!({ "file": file, "table": table, "feeds": [] });
        }
        let made: Composition = serde_json::from_value(made).unwrap();
        ProjectItem::Composition(made.into())
    }

    fn link(comp: u128, file: Option<&str>) -> Op {
        let ProjectItem::Composition(made) = linked(comp, file) else {
            panic!("a composition");
        };
        Op::SetCompTemplateData {
            comp: Uuid::from_u128(comp),
            data: made.template_data().map(Box::new),
        }
    }

    const A: &str = r"D:\a\data.csv";
    const B: &str = r"D:\b\data.csv";

    #[test]
    fn each_template_keeps_its_own_path_for_a_file_of_the_same_name() {
        let mut have = Document::new();
        have.items = vec![linked(1, Some(A)), linked(2, Some(B)), linked(3, None)];
        for (comp, arrives, kept) in [
            (1, "data.csv", A),
            (2, "data.csv", B),
            (3, "data.csv", "data.csv"),
            (1, "other.csv", "other.csv"),
            (1, B, B),
        ] {
            let mut op = link(comp, Some(arrives));
            place(&mut op, &have, None);
            assert_eq!(op, link(comp, Some(kept)));
            let added = |file| Op::AddItem {
                index: 0,
                item: Box::new(linked(comp, Some(file))),
            };
            let mut op = added(arrives);
            place(&mut op, &have, None);
            assert_eq!(op, added(kept));
        }
    }

    #[test]
    fn a_clip_brought_in_here_keeps_its_file_when_the_project_comes_back() {
        let clip = |sent: bool| {
            let media = serde_json::json!({ "relative_path": "clip.mov" });
            let clip =
                serde_json::json!({ "id": Uuid::from_u128(1), "name": "clip", "media": media });
            let mut clip: lumit_core::model::FootageItem = serde_json::from_value(clip).unwrap();
            if sent {
                let mark = MediaRef::SENT_BY_NAME.to_owned();
                clip.media.extra.insert(mark, true.into());
            }
            clip
        };
        let project = |clip| {
            let mut doc = Document::new();
            doc.items = vec![ProjectItem::Footage(clip)];
            doc
        };
        let path = std::env::temp_dir().join("clip.mov");
        for sent in [false, true] {
            let mut own = clip(sent);
            own.media.relative_path = "films/clip.mov".into();
            own.media.absolute_path = path.to_string_lossy().into_owned();
            let have = project(own);
            let mut doc = project(clip(true));
            settle(&mut doc, Some(&have), None);
            assert_eq!(doc.items == have.items, !sent);
            let ProjectItem::Footage(now) = &doc.items[0] else {
                panic!("footage");
            };
            assert_eq!(now.media.absolute_path.is_empty(), sent);
        }
    }

    #[test]
    fn a_link_changed_while_away_is_nobody_elses_change() {
        let one = |file: Option<&str>| {
            let mut doc = Document::new();
            doc.items = vec![linked(1, file)];
            doc
        };
        let (base, theirs) = (one(Some(A)), one(Some("data.csv")));
        let edit = |to: Option<&str>, was: Option<&str>| (link(1, to), link(1, was));
        let first =
            lumit_core::shared::plan_merge(&one(None), theirs.clone(), &[edit(Some(A), None)]);
        assert!(first.conflicts.is_empty());
        assert_eq!(first.merged.items, base.items);
        for (mine, ends) in [
            (vec![], Some(A)),
            (vec![edit(None, Some(A))], None),
            (vec![edit(None, Some(A)), edit(Some(B), None)], Some(B)),
            (
                vec![edit(Some(r"D:\a\other.csv"), Some(A))],
                Some(r"D:\a\other.csv"),
            ),
        ] {
            let merge = lumit_core::shared::plan_merge(&base, theirs.clone(), &mine);
            assert!(merge.conflicts.is_empty(), "{ends:?}");
            let made = merge.merged.comp(Uuid::from_u128(1)).unwrap();
            assert_eq!(made.template_data_file(), ends);
        }
    }
}
