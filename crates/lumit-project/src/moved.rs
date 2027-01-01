use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use lumit_core::model::{Fingerprint, MediaRef};

use crate::{fingerprint_path, ResolveStep, Resolved};

pub fn resolve_among(
    media: &MediaRef,
    project_dir: &Path,
    search_roots: &[PathBuf],
    moved: &mut MovedFiles,
) -> Resolved {
    let there = |path: PathBuf| {
        let there = lumit_ingress::files::is_file(&path);
        let path = if there {
            path
        } else {
            lumit_ingress::names::listed(&path)
        };
        (there || lumit_ingress::files::is_file(&path)).then_some(path)
    };
    let relative = (!media.by_name_only()).then(|| project_dir.join(&media.relative_path));
    if let Some(path) = relative.and_then(there) {
        return Resolved::Found {
            path,
            how: ResolveStep::RelativePath,
        };
    }
    if let Some(path) = there(PathBuf::from(&media.absolute_path)) {
        return Resolved::Found {
            path,
            how: ResolveStep::AbsolutePath,
        };
    }
    if let Some(fp) = &media.fingerprint {
        for root in search_roots
            .iter()
            .map(PathBuf::as_path)
            .chain([project_dir])
        {
            if let Some(hit) = moved.find(root, fp) {
                return Resolved::Found {
                    path: hit,
                    how: ResolveStep::FingerprintSearch,
                };
            }
        }
    }
    Resolved::Missing
}

pub struct MovedFiles {
    sizes: HashSet<u64>,
    under: HashMap<PathBuf, HashMap<u64, Vec<PathBuf>>>,
}

impl MovedFiles {
    #[must_use]
    pub fn of<'a>(media: impl IntoIterator<Item = &'a MediaRef>) -> Self {
        let sizes = media.into_iter().filter_map(|m| m.fingerprint.as_ref());
        Self {
            sizes: sizes.map(|f| f.size).collect(),
            under: HashMap::new(),
        }
    }

    fn find(&mut self, root: &Path, fp: &Fingerprint) -> Option<PathBuf> {
        if !self.under.contains_key(root) {
            let found = files_of_sizes(root, &self.sizes);
            self.under.insert(root.to_path_buf(), found);
        }
        let same_size = self.under.get(root)?.get(&fp.size)?;
        let same = |path: &&PathBuf| {
            fingerprint_path(path).is_ok_and(|content| content.likely_same_content(fp))
        };
        same_size.iter().find(same).cloned()
    }
}

fn files_of_sizes(root: &Path, sizes: &HashSet<u64>) -> HashMap<u64, Vec<PathBuf>> {
    let mut found: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                if let Ok(size) = entry.metadata().map(|m| m.len()) {
                    if sizes.contains(&size) {
                        found.entry(size).or_default().push(entry.path());
                    }
                }
            }
        }
    }
    found
}
