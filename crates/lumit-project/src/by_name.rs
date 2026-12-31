use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

const DEPTH: usize = 4;
const ENTRIES: usize = 50_000;

pub(crate) fn files_by_name(root: &Path) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    let mut twice = HashSet::new();
    let mut seen = 0;
    let mut queue = VecDeque::from([(root.to_path_buf(), 0)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > ENTRIES {
                return out;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < DEPTH {
                queue.push_back((entry.path(), depth + 1));
            } else if kind.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let name = lumit_ingress::names::composed(&name).into_owned();
                if twice.contains(&name) {
                    continue;
                }
                if out.insert(name.clone(), entry.path()).is_some() {
                    out.remove(&name);
                    twice.insert(name);
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_name_found_twice_links_to_neither() {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["a", "b"] {
            fs::create_dir(dir.path().join(sub)).unwrap();
            fs::write(dir.path().join(sub).join("logo.png"), sub).unwrap();
        }
        fs::write(dir.path().join("a").join("shot.mov"), "shot").unwrap();
        let found = files_by_name(dir.path());
        assert!(!found.contains_key("logo.png"));
        assert_eq!(found["shot.mov"], dir.path().join("a").join("shot.mov"));

        let mut doc = lumit_core::model::Document::new();
        let old = dir.path().join("old.mov");
        for (name, was) in [
            ("shot.mov", "shot"),
            ("shot.mov", "other"),
            ("shot.mov", ""),
        ] {
            fs::write(&old, was).unwrap();
            let print = crate::fingerprint_path(&old).ok();
            let item = serde_json::json!({ "Footage": {
                "id": uuid::Uuid::now_v7(), "name": name,
                "media": {
                    "relative_path": format!("gone/{name}"),
                    "fingerprint": print.filter(|_| !was.is_empty()),
                },
            } });
            doc.items.push(serde_json::from_value(item).unwrap());
        }
        fs::remove_file(&old).unwrap();
        let resolved = crate::resolve_all_media(&mut doc, dir.path(), &[]);
        assert_eq!(resolved.1.len(), 1, "another file by the same name");
    }

    #[test]
    fn footage_named_on_another_system_is_found_beside_the_project() {
        for (written, disks) in [("\u{e9}", "e\u{301}"), ("e\u{301}", "\u{e9}")] {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join(disks);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join(format!("{disks}.mov")), "shot").unwrap();
            let mut doc = lumit_core::model::Document::new();
            for relative_path in [
                format!("{written}/{written}.mov"),
                format!("gone/{written}.mov"),
            ] {
                let item = serde_json::json!({ "Footage": {
                    "id": uuid::Uuid::now_v7(), "name": "shot",
                    "media": { "relative_path": relative_path },
                } });
                doc.items.push(serde_json::from_value(item).unwrap());
            }
            let resolved = crate::resolve_all_media(&mut doc, dir.path(), &[]);
            assert!(resolved.1.is_empty(), "{:?}", resolved.1);
        }
    }
}
