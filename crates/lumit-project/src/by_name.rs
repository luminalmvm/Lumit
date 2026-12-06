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
    }
}
