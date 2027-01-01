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
    resolve_with(
        media,
        project_dir,
        search_roots,
        moved,
        lumit_ingress::files::is_file,
    )
}

fn resolve_with(
    media: &MediaRef,
    project_dir: &Path,
    search_roots: &[PathBuf],
    moved: &mut MovedFiles,
    mut is_file: impl FnMut(&Path) -> bool,
) -> Resolved {
    if media.waiting() && !media.has_relative_alternative() {
        return Resolved::Missing;
    }
    let Some(rel) = lumit_core::connections::joined(project_dir, &media.relative_path) else {
        return Resolved::Missing;
    };
    let mut there = |path: PathBuf| {
        let there = is_file(&path);
        let path = if there {
            path
        } else {
            lumit_ingress::names::listed(&path)
        };
        (there || is_file(&path)).then_some(path)
    };
    let relative = (!media.by_name_only()).then_some(rel);
    if let Some(path) = relative.and_then(&mut there) {
        return Resolved::Found {
            path,
            how: ResolveStep::RelativePath,
        };
    }
    let Some(abs) = lumit_core::connections::target(Path::new(&media.absolute_path)) else {
        return Resolved::Missing;
    };
    let whole = (!media.absolute_path.is_empty()).then(|| abs.into_owned());
    if let Some(path) = whole.and_then(there) {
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
            if !lumit_core::connections::permits(root) {
                continue;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_checks_until_the_computer_is_allowed() {
        let mut attempts = Vec::new();
        let media = MediaRef {
            relative_path: r"\\?\UNC\Offline.invalid\media\shot.mov".into(),
            absolute_path: String::new(),
            fingerprint: None,
            extra: Default::default(),
        };
        let mut moved = MovedFiles::of([&media]);
        let mut check = |path: &Path| {
            attempts.push(path.to_owned());
            true
        };
        let result = resolve_with(&media, Path::new("project"), &[], &mut moved, &mut check);
        assert!(attempts.is_empty(), "{attempts:?}");
        assert!(matches!(result, Resolved::Missing));
        lumit_core::connections::set_known(["offline.invalid".to_owned()].into());
        let result = resolve_with(&media, Path::new("project"), &[], &mut moved, |path| {
            attempts.push(path.to_owned());
            true
        });
        lumit_core::connections::set_known(Default::default());
        assert!(matches!(result, Resolved::Found { .. }));
        assert_eq!(attempts.len(), 1);
    }

    #[test]
    fn connections_check_the_joined_name_before_looking_for_a_file() {
        let media = MediaRef {
            relative_path: r"..\UNC\offline.invalid\share\clip.mov".into(),
            absolute_path: String::new(),
            fingerprint: None,
            extra: Default::default(),
        };
        let mut attempts = Vec::new();
        let mut moved = MovedFiles::of([&media]);
        let result = resolve_with(&media, Path::new(r"\\.\C:\"), &[], &mut moved, |file| {
            attempts.push(file.to_owned());
            true
        });
        assert!(attempts.is_empty(), "{attempts:?}");
        assert!(matches!(result, Resolved::Missing));
    }

    #[test]
    fn connections_open_the_decoded_file_they_checked() {
        let media = MediaRef {
            relative_path: "file:shots/first%20light.mov".into(),
            absolute_path: String::new(),
            fingerprint: None,
            extra: Default::default(),
        };
        let mut attempts = Vec::new();
        let mut moved = MovedFiles::of([&media]);
        let dir = Path::new("project");
        let result = resolve_with(&media, dir, &[], &mut moved, |file| {
            attempts.push(file.to_owned());
            true
        });
        assert_eq!(attempts, [dir.join("shots/first light.mov")]);
        assert!(matches!(result, Resolved::Found { .. }));
    }
}
