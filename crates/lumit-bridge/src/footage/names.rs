use lumit_core::model::FootageItem;

pub(super) fn file_name(footage: &FootageItem) -> String {
    let name = footage.media.relative_path.rsplit(['/', '\\', ':']).next();
    let name = name.filter(|name| !name.is_empty() && *name != "." && *name != "..");
    allowed(name.unwrap_or("footage"))
}

pub(crate) fn allowed(name: &str) -> String {
    let barred = |c: char| cfg!(windows) && (c.is_control() || "<>:\"|?*".contains(c));
    name.replace(barred, "_")
}

pub(super) fn quickest_first(footage: &mut [&FootageItem]) {
    footage.sort_by_cached_key(|footage| !sent_whole(&file_name(footage)));
}

pub(super) fn sent_whole(name: &str) -> bool {
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "tif"
            | "tiff"
            | "exr"
            | "bmp"
            | "webp"
            | "tga"
            | "dpx"
            | "hdr"
            | "psd"
            | "ai"
            | "svg"
            | "wav"
            | "mp3"
            | "m4a"
            | "aac"
            | "flac"
            | "ogg"
            | "aif"
            | "aiff"
            | "opus"
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_from_another_machine_can_be_written_here() {
        let value = serde_json::json!({
            "id": uuid::Uuid::now_v7(),
            "name": "take",
            "media": { "relative_path": "../Rushes/Take 1: \"final?\" <a|b>*.mov" },
        });
        let name = file_name(&serde_json::from_value(value).unwrap());
        assert!(name.ends_with(".mov"));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
}
