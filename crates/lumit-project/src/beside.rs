use super::*;

const NAME_BYTES: usize = 255;
const LONGEST_SLOT: &str = ".autosave-999.lum";
const LONGEST_TEMP: &str = "..tmp-4294967295-4294967295";

pub(crate) fn cut(name: &str, room: usize) -> &str {
    let mut end = name.len().min(NAME_BYTES.saturating_sub(room));
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.get(..end).unwrap_or(name)
}

fn temp_start(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.unwrap_or_else(|| "project.lum".into());
    format!(".{}.tmp-", cut(&name, LONGEST_TEMP.len()))
}

pub(crate) fn temp(path: &Path, own: impl std::fmt::Display) -> PathBuf {
    path.with_file_name(format!("{}{own}", temp_start(path)))
}

pub fn clear_torn(path: &Path) {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    for file in [path.to_path_buf(), autosave_slot(path, 0)] {
        let (Ok(now), Some(dir)) = (lumit_ingress::files::modified(path), file.parent()) else {
            continue;
        };
        let start = temp_start(&file);
        let start = composed(&start);
        for (name, folder) in lumit_ingress::files::list(dir).unwrap_or_default() {
            let torn = dir.join(&name);
            let old = || {
                let changed = lumit_ingress::files::modified(&torn).ok()?;
                now.duration_since(changed).ok().filter(|age| *age > DAY)
            };
            if !folder && composed(&name).starts_with(&*start) && old().is_some() {
                let _ = lumit_ingress::files::remove_file(&torn);
            }
        }
    }
}

fn autosave_start(project: &Path) -> String {
    let stem = project.file_stem();
    let stem = stem.map_or_else(|| "project".into(), |s| s.to_string_lossy());
    cut(&stem, LONGEST_SLOT.len()).to_owned()
}

pub(crate) fn autosave_slot(project: &Path, slot: usize) -> PathBuf {
    let name = format!("{}.autosave-{slot}.lum", autosave_start(project));
    let dir = project.parent().unwrap_or(Path::new("."));
    dir.join("autosaves").join(name)
}

#[must_use]
pub fn autosaves(project: &Path) -> Vec<(u32, PathBuf)> {
    let start = autosave_start(project) + ".autosave-";
    let start = composed(&start);
    let slot = |name: &str| {
        let name = composed(name);
        let slot = name.strip_prefix(&*start)?.strip_suffix(".lum")?;
        slot.parse().ok().filter(|n: &u32| n.to_string() == slot)
    };
    let dir = autosave_slot(project, 0);
    let dir = dir.parent().unwrap_or(Path::new(""));
    let mut found: Vec<_> = lumit_ingress::files::list(dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, folder)| !folder)
        .filter_map(|(name, _)| Some((slot(&name)?, dir.join(&name))))
        .collect();
    found.sort();
    found
}

pub(crate) fn uncut(dir: &Path, stem: &str) -> Option<PathBuf> {
    const LONGEST_CHARACTER: usize = 4;
    if stem.len() + LONGEST_SLOT.len() + LONGEST_CHARACTER <= NAME_BYTES {
        return None;
    }
    let files = lumit_ingress::files::list(dir).ok()?;
    let mut paths = files.into_iter().map(|(name, _)| dir.join(name));
    paths.find(|path| {
        path.extension().is_some_and(|e| e == "lum")
            && composed(&autosave_start(path)) == composed(stem)
    })
}

pub(crate) fn unused(path: &Path, mark: Option<&str>) -> PathBuf {
    let part = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().into_owned());
    let stem = part(path.file_stem()).unwrap_or_default();
    let extension = part(path.extension()).unwrap_or_else(|| "lum".into());
    let first = if mark.is_some() { 1 } else { 2 };
    let mut n = first;
    loop {
        let again = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let end = format!("{}{again}.{extension}", mark.unwrap_or_default());
        let place = path.with_file_name(format!("{}{end}", cut(&stem, end.len())));
        if !lumit_ingress::files::exists(&place) {
            return place;
        }
        n += 1;
    }
}

pub(crate) fn keep(path: &Path, place: &Path) -> Result<(), ProjectError> {
    #[cfg(not(target_arch = "wasm32"))]
    if fs::hard_link(path, place).is_err() {
        let copied = (|| {
            let mut output = File::create_new(place)?;
            std::io::copy(&mut File::open(path)?, &mut output)?;
            on_disk::sync(&output)
        })();
        if let Err(error) = copied {
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                let _ = fs::remove_file(place);
            }
            return Err(error.into());
        }
    }
    #[cfg(target_arch = "wasm32")]
    lumit_ingress::files::write(place, &lumit_ingress::files::read(path)?)?;
    Ok(())
}

pub fn keep_other(path: &Path, known: &Fingerprint) -> Result<Option<PathBuf>, ProjectError> {
    match fingerprint_path(path) {
        Ok(there) if !there.likely_same_content(known) => {
            let place = unused(path, None);
            keep(path, &place)?;
            Ok(Some(place))
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(None),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn named(name: &str) -> Document {
        let mut doc = Document::new();
        doc.extra.insert("name".into(), name.into());
        doc
    }

    fn name_of(path: &Path) -> String {
        let (doc, _) = open(path).unwrap();
        doc.extra["name"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_name_as_long_as_the_disk_allows_is_saved_and_autosaved() {
        let dir = tempfile::tempdir().unwrap();
        for letter in ["n", "é", "編", "🎬"] {
            let stem = letter.repeat((NAME_BYTES - ".lum".len()) / letter.len());
            let path = dir.path().join(format!("{stem}.lum"));
            if fs::write(&path, b"").is_err() {
                continue;
            }
            save(&named(letter), &path).unwrap();
            pack::save_packed(&named(letter), &path, None, &[], &mut |_, _| true).unwrap();
            assert_eq!(name_of(&path), letter);
            autosave(&named("copy"), &path, 5).unwrap();
            autosave(&named("copy"), &path, 5).unwrap();
            let copies = autosaves(&path);
            assert_eq!(copies.len(), 2);
            assert_eq!(name_of(&copies[0].1), "copy");
            let owner = pack::autosave_owner(&copies[0].1).unwrap();
            assert_eq!(name_of(&owner), letter);
            keep(&path, &unused(&path, Some(" (Lumit 0.12.1)"))).unwrap();
            keep(&path, &unused(&path, None)).unwrap();
        }
    }

    #[test]
    fn a_save_that_would_not_open_again_leaves_the_good_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        let nested = |levels: usize| {
            let mut doc = named("\\\"[{");
            let mut value = serde_json::Value::Null;
            for _ in 0..levels {
                value = vec![value].into();
            }
            doc.extra.insert("deep".into(), value);
            doc
        };
        save(&nested(DEEPEST_JSON - 1), &path).unwrap();
        assert_eq!(name_of(&path), "\\\"[{");
        let before = fs::read(&path).unwrap();
        let deep = nested(DEEPEST_JSON);
        assert!(matches!(save(&deep, &path), Err(ProjectError::TooDeep)));
        pack::save_packed(&deep, &path, None, &[], &mut |_, _| true).unwrap_err();
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn autosaves_are_found_when_the_newest_were_still_being_moved_along() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        let slot = |k| autosave_slot(&path, k);
        for name in ["1", "2", "3"] {
            autosave(&named(name), &path, 5).unwrap();
        }
        fs::rename(slot(1), slot(0)).unwrap();
        let other = dir.path().join("autosaves/edit.autosave-01.lum");
        fs::write(other, b"").unwrap();
        let slots = |found: Vec<(u32, PathBuf)>| found.into_iter().map(|(slot, _)| slot);
        assert!(slots(autosaves(&path)).eq([0, 2, 3]));
        assert_eq!(name_of(&autosaves(&path)[0].1), "3");
    }

    #[test]
    fn a_file_someone_else_saved_is_kept_beside_the_save_that_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        save(&named("opened"), &path).unwrap();
        let known = fingerprint_path(&path).unwrap();
        assert_eq!(keep_other(&path, &known).unwrap(), None);
        save(&named("theirs"), &path).unwrap();
        let kept = keep_other(&path, &known).unwrap().unwrap();
        save(&named("ours"), &path).unwrap();
        assert_eq!(kept, dir.path().join("edit 2.lum"));
        assert_eq!(name_of(&kept), "theirs");
        assert_eq!(name_of(&path), "ours");
        fs::remove_file(&path).unwrap();
        assert_eq!(keep_other(&path, &known).unwrap(), None);
    }

    #[test]
    fn a_name_the_disk_spells_another_way_is_still_the_projects() {
        let dir = tempfile::tempdir().unwrap();
        for (ours, disks) in [("\u{e9}", "e\u{301}"), ("e\u{301}", "\u{e9}")] {
            let _ = fs::remove_dir_all(dir.path().join("autosaves"));
            autosave(&named("copy"), &dir.path().join(format!("{disks}.lum")), 5).unwrap();
            let project = dir.path().join(format!("{ours}.lum"));
            let copies = autosaves(&project);
            assert_eq!(copies.len(), 1);
            assert_eq!(name_of(&copies[0].1), "copy");

            let id = Uuid::now_v7();
            let theirs = project.with_file_name(format!("{disks}.lum"));
            let journal = |path: &Path| journal_in(dir.path(), id, Some(path));
            assert_eq!(journal(&project), journal(&theirs));
        }
    }

    #[test]
    fn edits_an_earlier_lumit_left_under_the_disks_spelling_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let (id, project) = (Uuid::now_v7(), dir.path().join("e\u{301}.lum"));
        let fresh = journal_in(dir.path(), id, Some(&project));
        let named = format!("ops-{}.jsonl", key_of(&on_disk_name(&project)));
        let earlier = fresh.with_file_name(named);
        assert_ne!(earlier, fresh);
        fs::create_dir_all(fresh.parent().unwrap()).unwrap();
        fs::write(&earlier, b"{}").unwrap();
        assert_eq!(journal_in(dir.path(), id, Some(&project)), earlier);
        fs::write(&fresh, b"{}").unwrap();
        assert_eq!(journal_in(dir.path(), id, Some(&project)), fresh);
    }

    #[test]
    fn a_part_written_file_goes_once_it_is_a_day_older_than_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        autosave(&named("copy"), &path, 5).unwrap();
        save(&named("saved"), &path).unwrap();
        let day = std::time::Duration::from_secs(25 * 60 * 60);
        let write = |path: PathBuf, age| {
            let file = File::create(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
            path
        };
        let old = write(temp(&path, "9-0"), day);
        let old_copy = write(temp(&autosave_slot(&path, 0), 9), day);
        let new = write(temp(&path, 10), std::time::Duration::ZERO);
        let other = write(dir.path().join(".other.lum.tmp-9"), day);
        clear_torn(&path);
        assert!(!old.exists() && !old_copy.exists());
        assert!(new.exists() && other.exists() && path.exists());
    }
}
