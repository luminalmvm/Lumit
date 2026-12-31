//! Bringing compositions out of another project and into the open one.
//!
//! The other project is an earlier save of the same one, from its history,
//! or any `.lum`. Each composition asked for arrives as a new one, with what
//! it places: the compositions nested in it, its solids and its footage.
//! Footage the project already has is used again. Everything else is given new
//! ids, so a composition brought back sits beside its own later self and
//! nothing that was there is touched. Where the project already has a
//! composition by its name, it arrives named for where it came from as well,
//! so the two can be told apart.
//!
//! Nothing here changes a document. It works out the ops that would, and one
//! batch of them is one undo step. Any thread.

use crate::ProjectError;
use lumit_core::model::{packed_id, Composition, Document, FootageItem, Layer, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::transcript::TranscriptEdit;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct Brought {
    /// The new composition for each one asked for, in the order asked.
    pub comps: Vec<Uuid>,
    pub ops: Vec<Op>,
}

/// The ops that add `comps` of the project `from` to `doc`. `from` is a file
/// that has been opened and had its footage found
/// ([`crate::resolve_all_media`]), so each item says where its file is.
///
/// An id that names no composition in `from` refuses the whole call.
///
/// `source` is what `from` is called: the name of a version in the project's
/// history, or when it was saved, or another project's name. A composition
/// whose name the project already has arrives as "Titles (`source`)", and one
/// whose name is free keeps it. An empty `source` leaves every name alone.
///
/// **Ids are followed through what an item serialises to**, not field by
/// field. A composition names things in a great many places: a layer's
/// source, parent and matte, an effect's layer, clip and mask rows, driver
/// wires, node graph boxes, the composition a Node graph effect applies.
/// Written out, each is the id as a string, and everything that owns an id
/// writes it as `id`. So one walk finds what an item needs, one finds every id
/// it defines, and one puts the new ids in. A reference added to the model
/// later is followed without a change here.
pub fn bring(
    doc: &Document,
    from: &Document,
    comps: &[Uuid],
    source: &str,
) -> Result<Brought, ProjectError> {
    gather(doc, from, comps, source, false)
}

#[derive(Serialize, Deserialize)]
pub struct Excerpt {
    name: String,
    document: Document,
    files: BTreeMap<Uuid, String>,
}

impl Excerpt {
    pub fn of(from: &Document, name: String, layers: &[&Layer]) -> Result<Self, ProjectError> {
        let named = named(from, &serde_json::to_value(layers)?);
        let ids: BTreeSet<Uuid> = reached(from, named)?
            .keys()
            .filter_map(|id| Uuid::parse_str(id).ok())
            .collect();
        fn kept<T: Clone>(all: &BTreeMap<Uuid, T>, ids: &BTreeSet<Uuid>) -> BTreeMap<Uuid, T> {
            let kept = all.iter().filter(|(id, _)| ids.contains(id));
            kept.map(|(id, value)| (*id, value.clone())).collect()
        }
        let items = from.items.iter().filter(|item| ids.contains(&item.id()));
        let groups = from.grade_groups.iter().filter(|g| ids.contains(&g.id));
        let document = Document {
            id: from.id,
            items: items.cloned().collect(),
            grade_groups: groups.cloned().collect(),
            item_labels: kept(&from.item_labels, &ids),
            item_comments: kept(&from.item_comments, &ids),
            footage_trims: kept(&from.footage_trims, &ids),
            footage_markers: kept(&from.footage_markers, &ids),
            transcripts: kept(&from.transcripts, &ids),
            proxies: kept(&from.proxies, &ids),
            ..Document::new()
        };
        let files = (ids.iter().flat_map(|id| [*id, packed_id(*id)]))
            .filter_map(|id| Some((id, document.packed_path(id)?.to_owned())))
            .collect();
        Ok(Self {
            name,
            document,
            files,
        })
    }

    pub fn opened(mut self) -> (Document, String) {
        for (id, file) in self.files {
            if let Some(path) = self.document.packed_path_mut(id) {
                *path = file;
            }
        }
        (self.document, self.name)
    }
}

pub fn bring_layers(
    doc: &Document,
    from: &Document,
    mut carrier: Composition,
    source: &str,
) -> Result<(Vec<Layer>, Vec<Op>), ProjectError> {
    let used = named(from, &serde_json::to_value(&carrier.layers)?);
    let here = |id: &String| {
        let mut ids = (doc.items.iter().map(ProjectItem::id))
            .chain(doc.grade_groups.iter().map(|group| group.id));
        Uuid::parse_str(id).is_ok_and(|id| ids.any(|have| have == id))
    };
    if from.id == doc.id && used.iter().all(here) {
        return Ok((carrier.layers, Vec::new()));
    }
    let id = Uuid::now_v7();
    (carrier.id, carrier.graph) = (id, None);
    carrier.extra.clear();
    let mut from = from.clone();
    from.items.push(ProjectItem::Composition(Arc::new(carrier)));
    crate::keep_original_paths(&mut from);
    let Brought { comps, mut ops } = gather(doc, &from, &[id], source, true)?;
    let carried = |op: &Op| matches!(op, Op::AddItem { item, .. } if comps.contains(&item.id()));
    let at = ops.iter().position(carried);
    match at.map(|at| ops.remove(at)) {
        Some(Op::AddItem { item, .. }) => match *item {
            ProjectItem::Composition(comp) => Ok((comp.layers.clone(), ops)),
            _ => Err(ProjectError::UnknownComposition),
        },
        _ => Err(ProjectError::UnknownComposition),
    }
}

fn gather(
    doc: &Document,
    from: &Document,
    comps: &[Uuid],
    source: &str,
    again: bool,
) -> Result<Brought, ProjectError> {
    let mut wanted = needed(from, comps)?;
    let mut prints = BTreeMap::new();
    if again {
        for id in wanted.keys() {
            print_of(id, &wanted, &mut prints);
        }
    }

    // Old id to new, as each is written. Footage the project has keeps the id
    // it has there, and is not added again.
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut added: Vec<(&ProjectItem, Value)> = Vec::new();
    for item in &from.items {
        let Some(value) = wanted.remove(&item.id().to_string()) else {
            continue;
        };
        let id = item.id();
        let again = again && !comps.contains(&id);
        let same = |had: &ProjectItem| had.id() == id && (from.id == doc.id || had == item);
        if again && doc.items.iter().any(same) {
            ids.insert(id.to_string(), id.to_string());
            continue;
        }
        if let ProjectItem::Footage(footage) = item {
            let had = doc.items.iter().find_map(|have| match have {
                ProjectItem::Footage(have) if same_file(have, footage) => Some(have.id),
                _ => None,
            });
            if let Some(had) = had {
                ids.insert(footage.id.to_string(), had.to_string());
                continue;
            }
        }
        if let Some(new) = prints.get(&id.to_string()).filter(|_| again).map(settled) {
            ids.insert(id.to_string(), new.to_string());
            if doc.item(new).is_some() {
                continue;
            }
        }
        if let ProjectItem::Composition(comp) = item {
            for layer in &comp.layers {
                if let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind {
                    for clip in clips.iter() {
                        for id in clip.link.into_iter().chain(clip.group) {
                            ids.entry(id.to_string())
                                .or_insert_with(|| Uuid::now_v7().to_string());
                        }
                    }
                }
            }
        }
        defined(&value, &mut ids);
        added.push((item, value));
    }
    let mut groups = doc.grade_groups.clone();
    for group in &from.grade_groups {
        let Some(mut value) = wanted.remove(&group.id.to_string()) else {
            continue;
        };
        if !doc.grade_groups.contains(group) {
            defined(&value, &mut ids);
            renamed(&mut value, &ids);
            groups.push(serde_json::from_value(value)?);
        }
    }

    let mut taken: BTreeSet<String> = doc.project_compositions().map(|c| c.name.clone()).collect();
    let mut ops = Vec::new();
    for (at, (item, mut value)) in added.into_iter().enumerate() {
        renamed(&mut value, &ids);
        let mut new: ProjectItem = serde_json::from_value(value)?;
        // Where a file is on this machine is never written down, so it does
        // not come through the walk.
        if let (ProjectItem::Footage(new), ProjectItem::Footage(old)) = (&mut new, item) {
            new.media.absolute_path.clone_from(&old.media.absolute_path);
        }
        if let ProjectItem::Composition(comp) = &mut new {
            let comp = std::sync::Arc::make_mut(comp);
            if !lumit_core::sequence::ownership::is_artwork(comp) {
                comp.name = arriving(&comp.name, source, &taken);
                taken.insert(comp.name.clone());
            }
        }
        let (id, label) = (new.id(), from.item_label(item.id()));
        ops.push(Op::AddItem {
            index: doc.items.len() + at,
            item: Box::new(new),
        });
        if label != 0 {
            ops.push(Op::SetItemLabel { id, label });
        }
        let old = item.id();
        if let Some(comment) = from.item_comments.get(&old).cloned() {
            ops.push(Op::SetItemComment { id, comment });
        }
        if let Some(trim) = from.footage_trims.get(&old).cloned() {
            let trim = Some(Box::new(trim));
            ops.push(Op::SetFootageTrim { id, trim });
        }
        if let Some(markers) = from.footage_markers.get(&old).cloned() {
            ops.push(Op::SetFootageMarkers { id, markers });
        }
        if let Some(words) = from.transcripts.get(&old).cloned() {
            let edit = Box::new(TranscriptEdit::Set(Some(words)));
            ops.push(Op::EditTranscript { item: id, edit });
        }
        if let Some(proxy) = from.proxies.get(&old).cloned() {
            let proxy = Some(Box::new(proxy));
            ops.push(Op::SetItemProxy { id, proxy });
        }
    }
    if groups.len() > doc.grade_groups.len() {
        ops.push(Op::SetGradeGroups { groups });
    }
    let comps = comps
        .iter()
        .map(|id| Uuid::parse_str(ids.get(&id.to_string())?).ok())
        .collect::<Option<Vec<Uuid>>>()
        .ok_or(ProjectError::UnknownComposition)?;
    Ok(Brought { comps, ops })
}

pub fn pack_only_needed(from: &mut Document, comps: &[Uuid]) {
    if let Ok(needed) = needed(from, comps) {
        let spare = from.items.iter().map(ProjectItem::id);
        let spare: Vec<Uuid> = spare
            .filter(|id| !needed.contains_key(&id.to_string()))
            .collect();
        for id in spare {
            from.packed.remove(&id);
            from.packed.remove(&lumit_core::model::packed_id(id));
        }
    }
}

pub(crate) fn needed(
    from: &Document,
    comps: &[Uuid],
) -> Result<BTreeMap<String, Value>, ProjectError> {
    if comps.iter().any(|id| from.comp(*id).is_none()) {
        return Err(ProjectError::UnknownComposition);
    }
    reached(from, comps.iter().map(Uuid::to_string).collect())
}

fn named(from: &Document, value: &Value) -> Vec<String> {
    let theirs: BTreeSet<String> = (from.items.iter().map(ProjectItem::id))
        .chain(from.grade_groups.iter().map(|group| group.id))
        .map(|id| id.to_string())
        .collect();
    let mut found = Vec::new();
    strings(value, &mut |text| {
        if theirs.contains(text) {
            found.push(text.to_owned());
        }
    });
    found
}

fn print_of(
    id: &str,
    wanted: &BTreeMap<String, Value>,
    prints: &mut BTreeMap<String, blake3::Hash>,
) -> blake3::Hash {
    if let Some(print) = prints.get(id) {
        return *print;
    }
    let mut print = blake3::hash(id.as_bytes());
    prints.insert(id.to_owned(), print);
    if let Some(value) = wanted.get(id) {
        let mut hasher = blake3::Hasher::new();
        hasher.update(value.to_string().as_bytes());
        let mut needs = BTreeSet::new();
        strings(value, &mut |text| {
            if wanted.contains_key(text) {
                needs.insert(text.to_owned());
            }
        });
        for need in needs {
            hasher.update(print_of(&need, wanted, prints).as_bytes());
        }
        print = hasher.finalize();
        prints.insert(id.to_owned(), print);
    }
    print
}

fn settled(print: &blake3::Hash) -> Uuid {
    let mut id = [0; 16];
    id.copy_from_slice(&print.as_bytes()[..16]);
    uuid::Builder::from_custom_bytes(id).into_uuid()
}

fn reached(
    from: &Document,
    mut queue: Vec<String>,
) -> Result<BTreeMap<String, Value>, ProjectError> {
    // A folder is where an item is filed, never something a composition needs.
    let theirs: BTreeMap<String, &ProjectItem> = from
        .items
        .iter()
        .filter(|item| !matches!(item, ProjectItem::Folder(_)))
        .map(|item| (item.id().to_string(), item))
        .collect();
    let groups: BTreeMap<String, _> = from
        .grade_groups
        .iter()
        .map(|group| (group.id.to_string(), group))
        .collect();

    // Each is looked at once, so a loop ends.
    let mut wanted: BTreeMap<String, Value> = BTreeMap::new();
    while let Some(id) = queue.pop() {
        if wanted.contains_key(&id) {
            continue;
        }
        let value = match (theirs.get(&id), groups.get(&id)) {
            (Some(item), _) => serde_json::to_value(item)?,
            (None, Some(group)) => serde_json::to_value(group)?,
            (None, None) => continue,
        };
        strings(&value, &mut |text| {
            if theirs.contains_key(text) || groups.contains_key(text) {
                queue.push(text.to_owned());
            }
        });
        wanted.insert(id, value);
    }
    Ok(wanted)
}

/// The name a composition arrives under: its own, unless the project has one
/// by that name, when it says where it came from as well. A second arrival
/// from the same place is numbered.
fn arriving(name: &str, source: &str, taken: &BTreeSet<String>) -> String {
    if source.is_empty() || !taken.contains(name) {
        return name.to_owned();
    }
    let from = format!("{name} ({source})");
    let mut named = from.clone();
    let mut n = 2;
    while taken.contains(&named) {
        named = format!("{from} {n}");
        n += 1;
    }
    named
}

/// Whether two footage items read the same file the same way, so a layer can
/// be pointed at either and show the same picture.
///
/// The file is told the way a relink and a shared project tell it: by its
/// fingerprint, which a moved or renamed copy keeps. Where either item has
/// none, the path is all there is to go by.
fn same_file(a: &FootageItem, b: &FootageItem) -> bool {
    let file = match (&a.media.fingerprint, &b.media.fingerprint) {
        (Some(x), Some(y)) if a.sequence.is_none() => x.likely_same_content(y),
        _ => {
            !a.media.on_disk().is_empty()
                && Path::new(a.media.on_disk()) == Path::new(b.media.on_disk())
        }
    };
    file && a.sequence == b.sequence
        && lumit_core::file_layer::FileLayer::same(a.source_layer, b.source_layer)
        && a.colour_space == b.colour_space
        && a.interpretation == b.interpretation
}

fn strings(value: &Value, f: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => f(text),
        Value::Array(list) => list.iter().for_each(|v| strings(v, f)),
        Value::Object(fields) => fields.values().for_each(|v| strings(v, f)),
        _ => {}
    }
}

/// Give every id `value` defines a new one in `ids`. A thing that has an id
/// writes it as its `id` field, and a field of that name that is not an id,
/// such as an effect parameter's, is left alone.
fn defined(value: &Value, ids: &mut BTreeMap<String, String>) {
    match value {
        Value::Array(list) => list.iter().for_each(|v| defined(v, ids)),
        Value::Object(fields) => {
            for (name, v) in fields {
                match v {
                    Value::String(id) if name == "id" && Uuid::parse_str(id).is_ok() => {
                        ids.entry(id.clone())
                            .or_insert_with(|| Uuid::now_v7().to_string());
                    }
                    _ => defined(v, ids),
                }
            }
        }
        _ => {}
    }
}

/// Write the new id wherever `value` has an old one: as a value, and as a
/// field's name where something is kept by id.
fn renamed(value: &mut Value, ids: &BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            if let Some(new) = ids.get(text.as_str()) {
                text.clone_from(new);
            } else if let Some((name, socket)) = text.split_once('/') {
                let (kind, id) = name.rsplit_once(':').unwrap_or(("", name));
                if let Some(new) = ids.get(id) {
                    let colon = if kind.is_empty() { "" } else { ":" };
                    *text = format!("{kind}{colon}{new}/{socket}");
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| renamed(v, ids)),
        Value::Object(fields) => {
            *fields = std::mem::take(fields)
                .into_iter()
                .map(|(name, mut v)| {
                    renamed(&mut v, ids);
                    (ids.get(&name).cloned().unwrap_or(name), v)
                })
                .collect();
        }
        _ => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::fixtures::{stress_document, StressParams};
    use crate::{open, resolve_all_media, save};
    use lumit_core::markers::Marker;
    use lumit_core::model::{
        EffectInstance, EffectKey, EffectNamespace, EffectParam, EffectValue, Fingerprint,
        LayerKind, LinearColour, MatteChannel, MatteRef, SolidDef,
    };
    use lumit_core::{store::DocumentStore, time::Rational};
    use std::collections::BTreeSet;
    use std::fs;

    #[test]
    fn a_tie_between_wires_follows_the_box_it_ends_in() {
        let ids = BTreeMap::from([("old".to_owned(), "new".to_owned())]);
        let mut ties = serde_json::json!(["effect:old/out", "old/in", "effect:other/out"]);
        renamed(&mut ties, &ids);
        assert_eq!(
            ties,
            serde_json::json!(["effect:new/out", "new/in", "effect:other/out"])
        );
    }

    fn print(hash: &str) -> Option<Fingerprint> {
        Some(Fingerprint {
            size: 9,
            mtime_secs: 0,
            head_tail_hash: hash.into(),
        })
    }

    fn ids_of(doc: &Document, comps: bool) -> Vec<Uuid> {
        let wanted = |item: &&ProjectItem| match item {
            ProjectItem::Composition(_) => comps,
            ProjectItem::Footage(_) => !comps,
            _ => false,
        };
        doc.items
            .iter()
            .filter(wanted)
            .map(ProjectItem::id)
            .collect()
    }

    fn written(items: &[ProjectItem]) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        strings(&serde_json::to_value(items).unwrap(), &mut |text| {
            if Uuid::parse_str(text).is_ok() {
                found.insert(text.to_owned());
            }
        });
        found
    }

    fn owned(items: &[ProjectItem]) -> BTreeSet<String> {
        let mut ids = BTreeMap::new();
        defined(&serde_json::to_value(items).unwrap(), &mut ids);
        ids.into_keys().collect()
    }

    fn other() -> Document {
        let mut doc = stress_document(&StressParams::TINY);
        let (comps, footage) = (ids_of(&doc, true), ids_of(&doc, false));
        let (plate, sky) = (footage[2], footage[3]);
        for item in &mut doc.items {
            if let ProjectItem::Footage(f) = item {
                if f.id == plate {
                    f.media.fingerprint = print("plate");
                } else if f.id == sky {
                    f.media.fingerprint = print("sky");
                }
            }
        }
        let solid = SolidDef {
            id: Uuid::now_v7(),
            name: "Grey solid".into(),
            colour: LinearColour::BLACK,
            width: 64,
            height: 64,
            extra: serde_json::Map::new(),
        };

        let nested = doc.comp_mut(comps[1]).unwrap();
        nested.layers.truncate(2);
        nested.layers[0].kind = LayerKind::Footage { item: sky };
        nested.layers[1].kind = LayerKind::Footage { item: plate };

        let titles = doc.comp_mut(comps[0]).unwrap();
        titles.name = "Titles".into();
        titles.markers = vec![Marker::user(Uuid::now_v7(), Rational::ONE)];
        let layers: Vec<Uuid> = titles.layers.iter().map(|l| l.id).collect();
        let l = &mut titles.layers;
        l[0].kind = LayerKind::Precomp { comp: comps[1] };
        l[1].kind = LayerKind::Solid { def: solid.id };
        l[2].kind = LayerKind::Footage { item: plate };
        l[3].kind = LayerKind::Footage { item: sky };
        l[3].parent = Some(layers[0]);
        l[3].matte = Some(MatteRef {
            layer: layers[1],
            channel: MatteChannel::Alpha,
            inverted: false,
            source: Default::default(),
        });
        l[4].kind = LayerKind::Footage { item: plate };
        l[4].effects = vec![EffectInstance {
            id: Uuid::now_v7(),
            effect: EffectKey {
                namespace: EffectNamespace::Placeholder,
                match_name: "made_up".into(),
                version: 1,
                extra: serde_json::Map::new(),
            },
            enabled: true,
            params: vec![EffectParam::new(
                "depth",
                EffectValue::Layer(Some(layers[2])),
            )],
            sample_temporally: true,
            custom_name: None,
            linked_pairs: Vec::new(),
            plugin_state: None,
            roto: None,
            extra: serde_json::Map::new(),
        }];

        doc.items.push(ProjectItem::Solid(solid));
        doc.item_labels.insert(comps[0], 3);
        doc
    }

    fn mine(other: &Document) -> Document {
        let (comps, footage) = (ids_of(other, true), ids_of(other, false));
        let Some(ProjectItem::Footage(plate)) = other.item(footage[2]) else {
            panic!("the plate is footage");
        };
        let mut plate = plate.clone();
        plate.id = Uuid::now_v7();
        plate.media.relative_path = "moved/plate.mov".into();
        let mut doc = Document::new();
        doc.items = vec![
            ProjectItem::Footage(plate),
            other.item(comps[0]).unwrap().clone(),
        ];
        doc
    }

    #[test]
    fn a_composition_comes_in_whole_and_names_only_its_own_copies() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("earlier.lum");
        save(&other(), &file).unwrap();
        let sky = dir.path().join("footage").join("asset3.mov");
        fs::create_dir_all(dir.path().join("footage")).unwrap();
        fs::write(&sky, b"sky").unwrap();
        let (mut from, _) = open(&file).unwrap();
        resolve_all_media(&mut from, dir.path(), &[]);

        let before = mine(&from);
        let titles = ids_of(&from, true)[0];
        let plate = before.items[0].id();
        let store = DocumentStore::new(before.clone());
        let brought = bring(&before, &from, &[titles], "Before the regrade").unwrap();
        let after = store.commit(Op::Batch { ops: brought.ops }).unwrap();

        let (had, new) = after.items.split_at(before.items.len());
        assert_eq!(had, before.items);
        let mut expected = before.clone();
        expected.items.clone_from(&after.items);
        expected.item_labels.clone_from(&after.item_labels);
        assert_eq!(*after, expected);
        assert_eq!(new.len(), 4);

        let (own, named) = (owned(new), written(new));
        let stray: Vec<&String> = named
            .difference(&own)
            .filter(|id| **id != plate.to_string())
            .collect();
        assert!(stray.is_empty(), "names something outside: {stray:?}");
        assert!(named.is_disjoint(&written(&from.items)));

        let comp = after.comp(brought.comps[0]).unwrap();
        assert_eq!(comp.name, "Titles (Before the regrade)");
        assert_eq!(after.item_label(comp.id), 3);
        assert_eq!(comp.markers.len(), 1);
        let l = &comp.layers;
        let LayerKind::Footage { item: sky_item } = l[3].kind else {
            panic!("the sky's layer is footage");
        };
        let Some(ProjectItem::Footage(sky_footage)) = after.item(sky_item) else {
            panic!("the sky came in");
        };
        assert_eq!(Path::new(&sky_footage.media.absolute_path), sky);
        let LayerKind::Precomp { comp: nested } = l[0].kind else {
            panic!("the first layer is a precomp");
        };
        let nested = after.comp(nested).unwrap();
        let nested_name = &from.comp(ids_of(&from, true)[1]).unwrap().name;
        assert_eq!(&nested.name, nested_name);
        let inner: Vec<&LayerKind> = nested.layers.iter().map(|l| &l.kind).collect();
        assert_eq!(
            inner,
            [
                &LayerKind::Footage { item: sky_item },
                &LayerKind::Footage { item: plate }
            ]
        );
        let LayerKind::Solid { def } = l[1].kind else {
            panic!("the second layer is a solid");
        };
        assert!(after.solid(def).is_some());
        assert_eq!(l[2].kind, LayerKind::Footage { item: plate });
        assert_eq!(l[3].parent, Some(l[0].id));
        assert_eq!(l[3].matte.map(|m| m.layer), Some(l[1].id));
        assert_eq!(l[4].effects[0].layer_ref("depth"), Some(l[2].id));

        assert_eq!(*store.undo().unwrap().unwrap(), before);
        assert_eq!(store.redo().unwrap().unwrap(), after);

        let again = bring(&after, &from, &[titles], "Before the regrade").unwrap();
        assert_ne!(again.comps, brought.comps);
        let twice = store.commit(Op::Batch { ops: again.ops }).unwrap();
        let names: BTreeSet<&str> = twice.items[after.items.len()..]
            .iter()
            .filter_map(|item| match item {
                ProjectItem::Composition(comp) => Some(comp.name.as_str()),
                _ => None,
            })
            .collect();
        let nested_again = format!("{nested_name} (Before the regrade)");
        assert_eq!(
            names,
            BTreeSet::from(["Titles (Before the regrade) 2", nested_again.as_str()])
        );

        let alone = bring(&Document::new(), &from, &[titles], "Before the regrade").unwrap();
        let alone = DocumentStore::new(Document::new())
            .commit(Op::Batch { ops: alone.ops })
            .unwrap();
        assert!(alone
            .items
            .iter()
            .any(|item| matches!(item, ProjectItem::Composition(comp) if comp.name == "Titles")));
        let (first, second) = twice.items.split_at(after.items.len());
        assert_eq!(first, after.items);
        assert_eq!(second.len(), 3);
        let (own, named) = (owned(second), written(second));
        assert!(own.is_disjoint(&written(first)));
        let shared: BTreeSet<String> = named.difference(&own).cloned().collect();
        assert_eq!(
            shared,
            BTreeSet::from([plate.to_string(), sky_item.to_string()])
        );
    }

    #[test]
    fn a_shared_grade_and_another_reading_of_the_footage_come_along() {
        use lumit_core::fx::effects::grade_group;
        let mut from = other();
        let titles = ids_of(&from, true)[0];
        let mut doc = mine(&from);
        let ProjectItem::Footage(plate) = &mut doc.items[0] else {
            panic!("the plate is footage");
        };
        plate.interpretation.alpha = lumit_core::interpretation::AlphaMode::Ignore;
        let plate = plate.id;
        let blur = lumit_core::fx::builtins::instantiate("blur").unwrap();
        let node = lumit_core::grade::groups::GradeGroup {
            id: Uuid::now_v7(),
            name: "Shared".into(),
            pre: vec![blur],
            post: Vec::new(),
            shared: true,
        };
        let mut unused = node.clone();
        unused.id = Uuid::now_v7();
        let comp = from.comp_mut(titles).unwrap();
        comp.layers[4].effects = vec![grade_group::shared_reference(node.id).unwrap()];
        from.grade_groups = vec![unused, node.clone()];
        let theirs = ids_of(&from, false)[2];
        let trim: lumit_core::model::FootageTrim =
            serde_json::from_value(serde_json::json!({ "out_point": [2, 1] })).unwrap();
        let marker = Marker::user(Uuid::now_v7(), Rational::ONE);
        from.item_comments.insert(theirs, "Take two".into());
        from.footage_trims.insert(theirs, trim);
        from.footage_markers.insert(theirs, vec![marker.clone()]);
        let words = serde_json::json!({ "language": "en", "words": [] });
        from.transcripts
            .insert(theirs, serde_json::from_value(words).unwrap());

        let brought = bring(&doc, &from, &[titles], "").unwrap();
        let after = DocumentStore::new(doc)
            .commit(Op::Batch { ops: brought.ops })
            .unwrap();
        let layer = &after.comp(brought.comps[0]).unwrap().layers[4];
        let LayerKind::Footage { item: new } = layer.kind else {
            panic!("the plate is footage");
        };
        assert_ne!(new, plate);
        assert_eq!(after.item_comments[&new], "Take two");
        assert_eq!(after.footage_trims[&new], from.footage_trims[&theirs]);
        assert_eq!(after.footage_markers[&new], [marker]);
        assert!(after.transcripts.contains_key(&new));
        let [group] = after.grade_groups.as_slice() else {
            panic!("one group is worn");
        };
        assert_eq!(grade_group::group_of(&layer.effects[0]), Some(group.id));
        assert_ne!(group.id, node.id);
        assert_eq!(group.pre[0].effect, node.pre[0].effect);
    }

    #[test]
    fn two_runs_that_open_on_the_same_frame_stay_two_files() {
        let mut from = other();
        let titles = ids_of(&from, true)[0];
        let plate = ids_of(&from, false)[2];
        let mut doc = mine(&from);
        let run = |item: &mut ProjectItem, path: &str| {
            let ProjectItem::Footage(f) = item else {
                panic!("the plate is footage");
            };
            f.sequence = Some(Default::default());
            f.media.relative_path = path.into();
            f.media.absolute_path = path.into();
        };
        let theirs = from.items.iter_mut().find(|i| i.id() == plate).unwrap();
        run(theirs, "take_b/shot_0001.png");
        run(&mut doc.items[0], "take_a/shot_0001.png");
        let count = |doc: &Document| {
            doc.items
                .iter()
                .filter(|i| matches!(i, ProjectItem::Footage(f) if f.sequence.is_some()))
                .count()
        };
        let store = DocumentStore::new(doc.clone());
        let brought = bring(&doc, &from, &[titles], "").unwrap();
        for op in brought.ops {
            store.commit(op).unwrap();
        }
        assert_eq!(count(&store.snapshot()), 2);
    }
}
