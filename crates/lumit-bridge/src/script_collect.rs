use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use lumit_core::model::{packed_id, Document, ProjectItem};
use lumit_project::pack::PackSource;
use lumit_script::ScriptError;
use serde_json::{json, Value};

pub(crate) fn resolve(doc: &mut Document, dir: &Path) {
    let media = Path::new("media");
    if !doc
        .effect_files()
        .any(|(_, file)| Path::new(file).starts_with(media))
    {
        return;
    }
    for file in doc.effect_file_paths_mut() {
        let path = Path::new(file);
        if path.starts_with(media) && path.components().all(|c| matches!(c, Component::Normal(_))) {
            *file = dir.join(path).to_string_lossy().into_owned();
        }
    }
}

fn failed(e: impl std::fmt::Display) -> ScriptError {
    ScriptError::Failed(format!("The project could not be collected: {e}."))
}

fn copy(source: &Path, path: &Path, stop: &AtomicBool) -> Result<(), ScriptError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut input = File::open(source).map_err(failed)?;
    let mut output = File::create_new(path).map_err(failed)?;
    let mut buffer = vec![0; 1 << 20];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(ScriptError::Stopped);
        }
        let n = input.read(&mut buffer).map_err(failed)?;
        if n == 0 {
            return Ok(());
        }
        output.write_all(&buffer[..n]).map_err(failed)?;
    }
}

fn relative(path: &Path) -> Result<String, ScriptError> {
    path.to_str()
        .map(|s| s.replace('\\', "/"))
        .ok_or_else(|| failed("A file name is not UTF-8"))
}

pub(crate) fn write(
    doc: &Document,
    dir: &Path,
    sources: &[PackSource],
    stop: &AtomicBool,
) -> Result<Value, ScriptError> {
    let mut needed: BTreeSet<_> = doc
        .items
        .iter()
        .filter_map(|item| match item {
            ProjectItem::Footage(f) => Some(f.id),
            _ => None,
        })
        .chain(doc.proxies.keys().copied().map(packed_id))
        .chain(
            doc.effect_files()
                .filter_map(|(id, p)| (!p.is_empty()).then_some(id)),
        )
        .collect();
    if doc.colour.config.is_some() {
        needed.insert(packed_id(doc.id));
    }
    for source in sources {
        needed.remove(&source.item);
    }
    if !needed.is_empty() {
        return Err(failed(format!("{} media files are missing", needed.len())));
    }
    if dir.symlink_metadata().is_ok() {
        return Err(failed("Give a new folder"));
    }
    let stage = dir.with_file_name(format!(".lumit-{}", uuid::Uuid::now_v7()));
    fs::create_dir(&stage).map_err(failed)?;
    let result = write_files(doc, &stage, sources, stop).and_then(|mut result| {
        fs::rename(&stage, dir).map_err(failed)?;
        result["path"] = json!(dir.join("project.lum"));
        Ok(result)
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

fn write_files(
    doc: &Document,
    dir: &Path,
    sources: &[PackSource],
    stop: &AtomicBool,
) -> Result<Value, ScriptError> {
    let mut project = doc.clone();
    project.packed.clear();
    project.auto_pack = false;
    let mut copied = BTreeMap::<PathBuf, String>::new();
    let mut groups = BTreeMap::<&[PathBuf], String>::new();
    let mut count = 0;
    for (n, source) in sources.iter().enumerate() {
        let first = source
            .files
            .first()
            .ok_or_else(|| failed("Empty media source"))?;
        let parent = first
            .parent()
            .ok_or_else(|| failed("Missing media folder"))?;
        let root = PathBuf::from("media").join(format!("{n:04}"));
        let main = if let Some(main) = groups.get(source.files.as_slice()) {
            main.clone()
        } else {
            let mut main = None;
            for file in &source.files {
                let below = file
                    .strip_prefix(parent)
                    .ok()
                    .filter(|p| p.components().all(|c| matches!(c, Component::Normal(_))))
                    .or_else(|| file.file_name().map(Path::new))
                    .filter(|p| {
                        !copied
                            .values()
                            .any(|taken| Path::new(taken) == root.join(p))
                    })
                    .ok_or_else(|| {
                        failed(format!("{} is outside its media folder", file.display()))
                    })?;
                let local = root.join(below);
                let stored = relative(&local)?;
                let name =
                    if let Some(existing) = copied.get(file).filter(|_| source.files.len() == 1) {
                        existing.clone()
                    } else {
                        if !dir.join(&local).is_file() {
                            copy(file, &dir.join(&local), stop)?;
                            count += 1;
                        }
                        copied.insert(file.clone(), stored.clone());
                        stored
                    };
                main.get_or_insert(name);
            }
            let main = main.ok_or_else(|| failed("Missing media path"))?;
            groups.insert(&source.files, main.clone());
            main
        };
        if let Some(media) = project.packed_ref_mut(source.item) {
            media.relative_path = main;
            media.absolute_path.clear();
        } else if let Some(path) = project.packed_path_mut(source.item) {
            *path = main;
        } else {
            return Err(failed("A file has no project item"));
        }
        note!("Collecting {}/{}", n + 1, sources.len());
    }
    let mut fonts = BTreeSet::new();
    let mut missing = Vec::new();
    for item in &doc.items {
        if let ProjectItem::Composition(c) = item {
            for (family, face) in lumit_core::template::fonts::used(doc, c.id) {
                if let Some(path) = lumit_text::fonts::file_of(&family, &face) {
                    fonts.insert(path);
                } else {
                    missing.push((family, face));
                }
            }
        }
    }
    for (n, path) in fonts.iter().enumerate() {
        let name = path
            .file_name()
            .ok_or_else(|| failed("Missing font name"))?;
        copy(
            path,
            &dir.join("fonts")
                .join(format!("{n:04}-{}", name.to_string_lossy())),
            stop,
        )?;
    }
    let path = dir.join("project.lum");
    lumit_project::save(&project, &path).map_err(failed)?;
    Ok(json!({"path":path,"files":count,"fonts":fonts.len(),"missing_fonts":missing}))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_collected_with_pictures_from_the_folder_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let files = ["scene/car.gltf", "textures/paint.png"].map(|name| dir.path().join(name));
        for file in &files {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "x").unwrap();
        }
        let item =
            crate::api::project::ProjectReference::footage_from_disk(&files[0].to_string_lossy())
                .unwrap();
        let source = PackSource {
            item: item.id,
            files: files.to_vec(),
        };
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Footage(item));
        let out = dir.path().join("out");
        write(&doc, &out, &[source], &AtomicBool::new(false)).unwrap();
        for name in ["car.gltf", "paint.png"] {
            assert!(out.join("media/0000").join(name).is_file(), "{name}");
        }
    }
}
