use super::{
    fingerprint_path, plain_path, split_entry, Held, HeldFile, HeldFolders, PackSource,
    MEDIA_PREFIX,
};
use lumit_core::model::{Document, PackedMedia};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) struct Plan {
    pub folders: Vec<(String, Vec<HeldFile>)>,
    pub packed: BTreeMap<Uuid, PackedMedia>,
}

pub(super) fn for_save(doc: &Document, sources: &[PackSource], held: &HeldFolders) -> Plan {
    let offered: HashMap<Uuid, &PackSource> = sources
        .iter()
        .filter(|s| !s.files.is_empty())
        .map(|s| (s.item, s))
        .collect();
    let live = |id: Uuid| doc.packed_path(id).is_some();

    let mut plan: Vec<(String, Vec<HeldFile>)> = Vec::new();
    let mut packed: BTreeMap<Uuid, PackedMedia> = BTreeMap::new();
    let mut claimed: HashSet<String> = HashSet::new();
    let mut by_path: HashMap<PathBuf, PackedMedia> = HashMap::new();

    for (id, was) in &doc.packed {
        if !live(*id) {
            continue;
        }
        let Some((folder, name)) = split_entry(&was.entry) else {
            continue;
        };
        let source = offered.get(id);
        let carried = held
            .get(folder)
            .filter(|files| files.iter().any(|f| f.name == name));
        let main = source.and_then(|s| s.files.first());
        let Some(files) = carried else {
            continue;
        };
        let unchanged = match (source, main) {
            (Some(source), Some(main)) => {
                fingerprint_path(main).is_ok_and(|fp| fp.likely_same_content(&was.fingerprint))
                    && same_files(&source.files, files)
            }
            _ => true,
        };
        if !unchanged {
            continue;
        }
        if claimed.insert(folder.to_owned()) {
            plan.push((folder.to_owned(), files.clone()));
        }
        packed.insert(*id, was.clone());
        if let Some(main) = main {
            by_path.insert(main.clone(), was.clone());
        }
    }

    for source in sources {
        if packed.contains_key(&source.item) || !live(source.item) {
            continue;
        }
        let Some(main) = source.files.first() else {
            continue;
        };
        if let Some(shared) = by_path.get(main) {
            packed.insert(source.item, shared.clone());
            continue;
        }
        let Ok(fingerprint) = fingerprint_path(main) else {
            continue;
        };
        let mut files = Vec::with_capacity(source.files.len());
        let mut names = HashSet::new();
        for file in &source.files {
            let name = main.parent().and_then(|dir| name_under(dir, file));
            let size = fs::metadata(file).map(|m| m.len()).ok();
            let (Some(name), Some(size)) = (name, size) else {
                continue;
            };
            if plain_path(&name) && names.insert(name.clone()) {
                files.push(HeldFile {
                    name,
                    size,
                    from: Held::Disk(file.clone()),
                });
            }
        }
        let Some(name) = files
            .first()
            .filter(|f| matches!(&f.from, Held::Disk(path) if path == main))
            .map(|f| f.name.clone())
        else {
            continue;
        };
        let folder = free_folder(source.item, &mut claimed);
        let media = PackedMedia {
            entry: format!("{MEDIA_PREFIX}{folder}/{name}"),
            fingerprint,
            original: doc
                .packed
                .get(&source.item)
                .and_then(|was| was.original.clone()),
            extra: serde_json::Map::new(),
        };
        plan.push((folder, files));
        packed.insert(source.item, media.clone());
        by_path.insert(main.clone(), media);
    }

    Plan {
        folders: plan,
        packed,
    }
}

fn name_under(dir: &Path, file: &Path) -> Option<String> {
    let below = file
        .strip_prefix(dir)
        .ok()
        .or(file.file_name().map(Path::new))?;
    let parts: Vec<_> = below.iter().map(|part| part.to_string_lossy()).collect();
    Some(parts.join("/"))
}

fn same_files(files: &[PathBuf], held: &[HeldFile]) -> bool {
    let dir = files.first().and_then(|first| first.parent());
    files.len() == held.len()
        && files.iter().all(|file| {
            let name = dir.and_then(|dir| name_under(dir, file));
            let size = fs::metadata(file).map(|m| m.len()).ok();
            held.iter()
                .any(|h| Some(h.name.as_str()) == name.as_deref() && Some(h.size) == size)
        })
}

fn free_folder(item: Uuid, claimed: &mut HashSet<String>) -> String {
    let base = item.to_string();
    if claimed.insert(base.clone()) {
        return base;
    }
    let mut n = 1u32;
    loop {
        let candidate = format!("{base}-{n}");
        if claimed.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}
