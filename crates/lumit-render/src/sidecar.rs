//! The framing every cache sidecar in this crate shares.
//!
//! In plain terms: an analysis that took seconds is written to a small file so
//! the next session reads it instead of doing the work again. Each such file —
//! the tracker's, roto's — starts with the same nine bytes: a seven-byte magic
//! saying "this is one of ours", then a two-byte format version. A reader
//! checks both before it hands a single byte to a deserialiser, so a file that
//! is not ours, or one a newer Lumit wrote in a shape this build does not know,
//! is refused rather than misread (the refuse-newer rule `manifest.json`
//! follows, docs/10 §1). The version sits **outside** the body deliberately: a
//! reader has to be able to say "this was written by a newer Lumit" without
//! first parsing a shape it does not know.
//!
//! Each caller keeps its own magic, its own version constant and its own record
//! type; only the nine bytes around them live here.

use std::io::Write;
use std::path::Path;

const HEAD: usize = 9;

pub(crate) fn frame(magic: &[u8; 7], version: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + HEAD);
    out.extend_from_slice(magic);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(body);
    out
}

pub(crate) fn unframe<'a>(bytes: &'a [u8], magic: &[u8; 7], max_version: u16) -> Option<&'a [u8]> {
    let (head, body) = bytes.split_at_checked(HEAD)?;
    if head.get(..7)? != magic {
        return None;
    }
    let version = u16::from_le_bytes([*head.get(7)?, *head.get(8)?]);
    (version <= max_version).then_some(body)
}

/// Write a sidecar, best-effort. A cache that cannot be written costs the next
/// session a re-analysis; it is never worth failing an answer already in hand.
pub(crate) fn write(dir: &Path, name: &str, bytes: &[u8]) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let part = dir.join(format!("{name}.{}.part", std::process::id()));
    let written = std::fs::File::create(&part)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&part, dir.join(name)));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

pub(crate) fn newest<K>(dir: &Path, names: impl Iterator<Item = (K, String)>) -> Option<K> {
    names
        .filter_map(|(key, name)| {
            let written = std::fs::metadata(dir.join(name)).ok()?.modified().ok()?;
            Some((key, written))
        })
        .reduce(|best, next| if next.1 > best.1 { next } else { best })
        .map(|(key, _)| key)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Read;

    #[test]
    fn a_file_is_only_replaced_by_a_whole_one() {
        let dir = tempfile::tempdir().unwrap();
        super::write(dir.path(), "shot", b"the first analysis");
        let mut held = std::fs::File::open(dir.path().join("shot")).unwrap();
        super::write(dir.path(), "shot", b"another");

        let mut before = String::new();
        held.read_to_string(&mut before).unwrap();
        assert_eq!(before, "the first analysis");
        assert_eq!(std::fs::read(dir.path().join("shot")).unwrap(), b"another");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
