//! Packages: one `.lfx` file holding an extension's folder, zipped by hand,
//! with its manifest at the root or in the one folder there. Reading one
//! applies the caps and refuses any file that would land outside it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::{
    check_files, dir, invalid, parse, put_in_place, read_manifest, ExtensionError, Installed,
    Manifest, MANIFEST_FILE, MAX_BYTES, MAX_DEPTH, MAX_FILES, MAX_MANIFEST, SLOT,
};

fn not_a_package() -> ExtensionError {
    invalid("this file is not an extension package")
}

/// A name inside a package as a plain path below its root, with forward
/// slashes, or None for one that is absolute, climbs out with `..`, is too
/// deep, or that Windows can't write: a device name such as `con.txt`, or
/// one ending in a dot or a space.
pub(crate) fn plain(name: &str) -> Option<String> {
    let name = name.strip_suffix('/').unwrap_or(name);
    let parts: Vec<&str> = name.split('/').collect();
    let device = |p: &str| {
        let stem = p.split('.').next().unwrap_or(p).to_ascii_uppercase();
        let numbered = |prefix: &str| {
            stem.strip_prefix(prefix)
                .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
        };
        ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT")
    };
    let part = |p: &&str| {
        !p.is_empty()
            && *p != "."
            && *p != ".."
            && !p.contains(['\\', ':', '\0'])
            && !p.ends_with(['.', ' '])
            && !device(p)
    };
    (parts.len() <= MAX_DEPTH + 1 && parts.iter().all(part)).then(|| parts.join("/"))
}

fn slashed(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

struct Package {
    zip: ZipArchive<File>,
    files: BTreeMap<String, (usize, u64)>,
    manifest: Manifest,
}

fn open(path: &Path) -> Result<Package, ExtensionError> {
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_BYTES {
        return Err(ExtensionError::TooLarge);
    }
    let mut zip = ZipArchive::new(file).map_err(|_| not_a_package())?;
    let mut files = BTreeMap::new();
    // Names as a case-blind disk sees them, so two can't land on one file.
    let mut folded = BTreeSet::new();
    let mut bytes = 0u64;
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|_| not_a_package())?;
        // PowerShell writes backslashes, and tar starts each name with `./`.
        let name = entry.name().map_err(|_| not_a_package())?;
        let name = name.replace('\\', "/");
        let name = name.strip_prefix("./").unwrap_or(&name);
        // A folder's hidden files, and what a Mac's Compress puts beside it.
        let hidden = name.split('/').any(|part| {
            part == "__MACOSX" || part.starts_with('.') && ![".", ".."].contains(&part)
        });
        if name.is_empty() || hidden {
            continue;
        }
        if entry.is_symlink() {
            return Err(invalid("a package cannot hold links"));
        }
        let Some(name) = plain(name) else {
            return Err(invalid("the package has a file outside its own folder"));
        };
        if entry.is_dir() {
            continue;
        }
        bytes = bytes.saturating_add(entry.size());
        if bytes > MAX_BYTES || files.len() == MAX_FILES {
            return Err(ExtensionError::TooLarge);
        }
        if !folded.insert(name.to_lowercase()) {
            return Err(invalid("the package has two files of one name"));
        }
        files.insert(name, (index, entry.size()));
    }
    // Zipping the folder itself puts everything inside one folder of its name.
    if !files.contains_key(MANIFEST_FILE) {
        let first = files.keys().next().and_then(|name| name.split_once('/'));
        let top = first.map(|(top, _)| format!("{top}/")).unwrap_or_default();
        if files.keys().all(|name| name.starts_with(&top)) {
            files = files
                .into_iter()
                .map(|(name, at)| (name[top.len()..].to_owned(), at))
                .collect();
        }
    }
    let &(index, size) = files
        .get(MANIFEST_FILE)
        .ok_or(ExtensionError::NotAnExtension)?;
    if size > MAX_MANIFEST {
        return Err(invalid("extension.json is too long"));
    }
    let mut text = String::new();
    zip.by_index(index)
        .map_err(|_| not_a_package())?
        .take(MAX_MANIFEST)
        .read_to_string(&mut text)
        .map_err(|_| invalid("extension.json could not be read"))?;
    let manifest = parse(&text)?;
    check_files(&manifest, &|path| {
        files.get(&slashed(path)).map(|&(_, size)| size)
    })?;
    Ok(Package {
        zip,
        files,
        manifest,
    })
}

/// What the package at `path` holds, judged, for the person to read before
/// they agree to it. Nothing is unpacked.
///
/// # Errors
/// A file that is not a package, or one that breaks a rule.
pub fn read_package(path: &Path) -> Result<Manifest, ExtensionError> {
    open(path).map(|package| package.manifest)
}

/// Install the package at `path` into Lumit's own folder, over one of the
/// same id there. Unpacked to one side and moved into place whole.
///
/// # Errors
/// What [`read_package`] refuses, another install running, or files that
/// would not write.
pub fn install_package(path: &Path) -> Result<Installed, ExtensionError> {
    install_into(path, &dir().ok_or(ExtensionError::NoFolder)?)
}

fn install_into(path: &Path, into: &Path) -> Result<Installed, ExtensionError> {
    let Package {
        mut zip,
        files,
        manifest,
    } = open(path)?;
    let _slot = SLOT.try_lock().map_err(|_| ExtensionError::Busy)?;
    let there = into.join(&manifest.id);
    if let (Ok(file), Ok(old)) = (path.canonicalize(), there.canonicalize()) {
        if file.starts_with(old) {
            return Err(invalid("the package is inside the folder it would replace"));
        }
    }
    let another = match read_manifest(&there) {
        Ok(other) => other.id != manifest.id,
        Err(why) => matches!(why, ExtensionError::Invalid(_)),
    };
    if another {
        return Err(invalid("a folder of that name is there already"));
    }
    let place = put_in_place(into, &manifest.id, |built| {
        for (name, &(index, size)) in &files {
            let target = built.join(name);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let entry = zip.by_index(index).map_err(|_| not_a_package())?;
            let mut out = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            // No more than it said it holds, whatever it really holds.
            if io::copy(&mut entry.take(size), &mut out)? != size {
                return Err(invalid("the package is damaged"));
            }
        }
        Ok(())
    })?;
    Ok(Installed {
        manifest,
        path: place,
        broken: false,
    })
}

/// The files under `folder` a package takes, by their names in it. Links
/// and anything whose name starts with a dot (`.git`, `.DS_Store`) stay out.
pub(crate) fn gather(
    folder: &Path,
    under: &str,
    depth: usize,
    into: &mut Vec<String>,
    bytes: &mut u64,
) -> Result<(), ExtensionError> {
    if depth > MAX_DEPTH {
        return Err(ExtensionError::TooLarge);
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return Err(invalid("a file's name in the folder is not readable text"));
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if under.is_empty() {
            name
        } else {
            format!("{under}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            gather(&entry.path(), &path, depth + 1, into, bytes)?;
        } else if kind.is_file() {
            *bytes = bytes.saturating_add(entry.metadata()?.len());
            into.push(path);
            if into.len() > MAX_FILES || *bytes > MAX_BYTES {
                return Err(ExtensionError::TooLarge);
            }
        }
    }
    Ok(())
}

pub(crate) fn write_zip(folder: &Path, files: &[String], out: &Path) -> Result<(), ExtensionError> {
    let failed = |e: zip::result::ZipError| ExtensionError::Io(io::Error::other(e));
    let mut zip = ZipWriter::new(io::BufWriter::new(File::create(out)?));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for name in files {
        zip.start_file(name.as_str(), options).map_err(failed)?;
        io::copy(&mut File::open(folder.join(name))?, &mut zip)?;
    }
    zip.finish().map_err(failed)?.flush()?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn package(path: &Path, names: &[String]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        let options = SimpleFileOptions::default();
        for name in names {
            zip.start_file(name.as_str(), options).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_hostile_package_is_refused() {
        let root = std::env::temp_dir().join(format!("lumit-lfx-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let store = root.join("store");
        fs::create_dir_all(&store).unwrap();
        let manifest =
            r#"{"format":1,"id":"tape","name":"Tape","version":"1.0.0","entry":"index.html"}"#;

        let hostile = |file: &str, name: &str| {
            let path = root.join(file);
            let mut zip = ZipWriter::new(File::create(&path).unwrap());
            zip.start_file(MANIFEST_FILE, SimpleFileOptions::default())
                .unwrap();
            zip.write_all(manifest.as_bytes()).unwrap();
            for name in ["index.html", name] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.finish().unwrap();
            path
        };
        let climbs = hostile("climbs.lfx", "../outside.txt");
        let clashes = hostile("clashes.lfx", "Index.html");
        let device = hostile("device.lfx", "ui/con.txt");

        let crowded = root.join("crowded.lfx");
        let names: Vec<String> = (0..=MAX_FILES).map(|i| format!("f{i}")).collect();
        package(&crowded, &names);

        assert!(matches!(
            read_package(&climbs),
            Err(ExtensionError::Invalid(_))
        ));
        for refused in [&climbs, &clashes, &device] {
            assert!(matches!(
                install_into(refused, &store),
                Err(ExtensionError::Invalid(_))
            ));
        }
        assert!(matches!(
            install_into(&crowded, &store),
            Err(ExtensionError::TooLarge)
        ));
        assert!(!root.join("outside.txt").exists());
        assert!(!store.join("outside.txt").exists());
        assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&root);
    }
}
