use super::{Fingerprint, Held, HeldFile, Path};

pub(super) fn matches(first: &Path, fp: &Fingerprint, files: &[HeldFile]) -> bool {
    let Some(path) = crate::alpha_record::record(first) else {
        return true;
    };
    let Some(file) = files
        .iter()
        .find(|f| Some(f.name.as_str()) == path.file_name().and_then(|n| n.to_str()))
    else {
        return true;
    };
    crate::alpha_record::read_record(&path).is_some_and(|text| {
        text.len() as u64 == file.size && crate::alpha_record::mode(&text, fp).is_some()
    })
}

pub(super) fn from_cache(root: &Path, name: &str, files: &mut Vec<HeldFile>) {
    if let Some(path) = crate::alpha_record::companion(&root.join(name)) {
        if let (Some(leaf), Ok(meta)) = (
            path.file_name().and_then(|n| n.to_str()),
            path.symlink_metadata(),
        ) {
            files.push(HeldFile {
                name: leaf.to_owned(),
                size: meta.len(),
                from: Held::Disk(path),
            });
        }
    }
}
