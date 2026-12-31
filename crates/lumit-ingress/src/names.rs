use std::borrow::Cow;
use std::path::{Path, PathBuf};
use unicode_normalization::{is_nfc, UnicodeNormalization};

#[must_use]
pub fn composed(name: &str) -> Cow<'_, str> {
    if is_nfc(name) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(name.nfc().collect())
    }
}

#[must_use]
pub fn find<'a>(names: impl IntoIterator<Item = &'a str> + Clone, name: &str) -> Option<&'a str> {
    let exact = names.clone().into_iter().find(|n| *n == name);
    if exact.is_some() || name.is_ascii() {
        return exact;
    }
    let wanted = composed(name);
    names.into_iter().find(|n| composed(n) == wanted)
}

#[must_use]
pub fn listed(path: &Path) -> PathBuf {
    if path.to_string_lossy().is_ascii() {
        return path.to_path_buf();
    }
    let mut at = PathBuf::new();
    for part in path.components() {
        let name = part.as_os_str().to_string_lossy();
        let held = if name.is_ascii() || at.as_os_str().is_empty() {
            Vec::new()
        } else {
            crate::files::list(&at).unwrap_or_default()
        };
        match find(held.iter().map(|(held, _)| held.as_str()), &name) {
            Some(held) => at.push(held),
            None => at.push(part),
        }
    }
    at
}
