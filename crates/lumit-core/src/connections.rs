use arc_swap::ArcSwap;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use crate::model::{CacheLocation, Document, MediaRef, ProjectItem};
use address::{text, Address};

mod address;

fn address<'a>(raw: &str, decoded: &'a str) -> Address<'a> {
    let parsed = address::address(decoded);
    if cfg!(unix)
        && raw.starts_with("//")
        && !raw.contains('\\')
        && !address::device(raw)
        && matches!(parsed, Address::Share { .. })
    {
        return Address::Local;
    }
    parsed
}

#[derive(Debug, Eq, PartialEq)]
pub struct Computer {
    pub name: String,
    pub share: String,
}

#[must_use]
pub fn computer(path: &str) -> Option<Computer> {
    let decoded = text(path)?;
    let Address::Share { name, share, .. } = address(path, &decoded) else {
        return None;
    };
    Some(Computer {
        name: name.to_owned(),
        share: share.to_owned(),
    })
}

#[must_use]
pub fn local(path: &str) -> bool {
    text(path).is_some_and(|decoded| matches!(address(path, &decoded), Address::Local))
}

#[must_use]
pub fn valid_computer(name: &str) -> bool {
    address::valid_name(name)
}

#[must_use]
pub fn key(name: &str) -> String {
    let lower = |c: char| {
        let mut lower = c.to_lowercase();
        match (lower.next(), lower.next()) {
            (Some(l), None) if l.to_uppercase().eq([c]) => l,
            _ => c,
        }
    };
    name.chars().map(lower).collect()
}

static KNOWN: LazyLock<ArcSwap<BTreeSet<String>>> = LazyLock::new(ArcSwap::default);

pub fn set_known(known: BTreeSet<String>) {
    KNOWN.store(Arc::new(known));
}

#[must_use]
pub fn allowed(path: &str) -> bool {
    checked(path).is_some()
}

fn checked(raw: &str) -> Option<Cow<'_, str>> {
    let path = text(raw)?;
    match address(raw, &path) {
        Address::Local => Some(path),
        Address::Share { name, .. } if KNOWN.load().contains(&key(name)) => Some(path),
        _ => None,
    }
}

#[must_use]
pub fn target(path: &Path) -> Option<Cow<'_, Path>> {
    match checked(path.to_str()?)? {
        Cow::Borrowed(s) => Some(Cow::Borrowed(Path::new(s))),
        Cow::Owned(s) => Some(Cow::Owned(PathBuf::from(s))),
    }
}

#[must_use]
pub fn permits(path: &Path) -> bool {
    target(path).is_some()
}

#[must_use]
pub fn joined(dir: &Path, stored: &str) -> Option<PathBuf> {
    let file = checked(stored)?;
    if address::device(dir.to_str()?) && !address::clean(&file) {
        return None;
    }
    let path = dir.join(&*file);
    permits(&path).then_some(path)
}

#[derive(Debug, Eq, PartialEq)]
pub struct Request {
    pub name: String,
    pub location: String,
    pub files: Vec<String>,
}

#[derive(Default)]
struct Asked {
    server: String,
    port: String,
    share: Option<String>,
    files: BTreeMap<String, String>,
}

impl Asked {
    fn location(&self) -> String {
        let mut shown = format!(r"\\{}", self.server);
        if !self.port.is_empty() {
            shown.push('@');
            shown.push_str(&self.port);
        }
        if let Some(share) = self.share.as_deref().filter(|s| address::plain(s)) {
            shown.push('\\');
            shown.push_str(share);
        }
        if !self.server.is_ascii() {
            shown = format!("{shown} ({})", address::ascii(&key(&self.server)));
        }
        shown
    }
}

#[must_use]
pub fn pending(doc: &Document) -> Vec<Request> {
    pending_with(doc, &[])
}

#[must_use]
pub fn pending_with(doc: &Document, also: &[String]) -> Vec<Request> {
    let mut found = BTreeMap::<String, Asked>::new();
    let mut add = |path: &str| {
        let Some(decoded) = text(path) else { return };
        let Address::Share {
            name: server,
            port,
            share,
            rest,
        } = address(path, &decoded)
        else {
            return;
        };
        let name = key(server);
        if KNOWN.load().contains(&name) {
            return;
        }
        let asked = found.entry(name).or_insert_with(|| Asked {
            server: server.to_owned(),
            share: Some(share.to_owned()),
            ..Asked::default()
        });
        asked
            .share
            .take_if(|first| first.to_lowercase() != share.to_lowercase());
        if asked.port.is_empty() {
            port.clone_into(&mut asked.port);
        }
        let file = rest.replace('/', r"\").to_lowercase();
        asked.files.entry(file).or_insert_with(|| path.to_owned());
    };
    let footage = doc.items.iter().filter_map(|item| match item {
        ProjectItem::Footage(f) => Some(&f.media),
        _ => None,
    });
    for media in footage
        .chain(doc.proxies.values().map(|p| &p.media))
        .chain(&doc.colour.config)
    {
        if !media.by_name_only() {
            add(media.stored());
        }
    }
    for (_, file) in doc.effect_files() {
        add(file);
    }
    for file in also {
        add(file);
    }
    if let Some(CacheLocation::Custom { folder }) = &doc.cache_location {
        add(folder);
    }
    for comp in doc.comps() {
        if let Some(file) = comp.template_data_file() {
            add(file);
            if let (Some(template), Some(data)) = (comp.template(), comp.template_data()) {
                for row in 0..data.table.rows.len() {
                    if let Some(values) = crate::template::feed::row_values(&template, &data, row) {
                        for (_, cell) in values.files {
                            let path = crate::template::version::cell_file(file, &cell);
                            if !local(&cell) {
                                add(&cell);
                            } else if let Some(path) = path.to_str() {
                                add(path);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut requests: Vec<_> = found
        .into_iter()
        .map(|(name, asked)| Request {
            name,
            location: asked.location(),
            files: asked.files.into_values().collect(),
        })
        .collect();
    requests.sort_by_key(|r| std::cmp::Reverse(r.files.len()));
    requests
}

impl Document {
    pub fn media_references_mut(&mut self) -> impl Iterator<Item = (uuid::Uuid, &mut MediaRef)> {
        use crate::model::packed_id;
        let config_id = packed_id(self.id);
        self.items
            .iter_mut()
            .filter_map(|item| match item {
                ProjectItem::Footage(f) => Some((f.id, &mut f.media)),
                _ => None,
            })
            .chain(
                self.proxies
                    .iter_mut()
                    .map(|(id, p)| (packed_id(*id), &mut p.media)),
            )
            .chain(
                self.colour
                    .config
                    .iter_mut()
                    .map(move |config| (config_id, config)),
            )
    }
}

impl MediaRef {
    #[must_use]
    pub fn stored(&self) -> &str {
        if self.absolute_path.is_empty() {
            &self.relative_path
        } else {
            &self.absolute_path
        }
    }

    #[must_use]
    pub fn has_relative_alternative(&self) -> bool {
        !self.absolute_path.is_empty()
            && !self.by_name_only()
            && local(&self.relative_path)
            && self.relative_path.contains(['/', '\\'])
    }

    #[must_use]
    pub fn resolved(&self) -> Option<&str> {
        (!self.absolute_path.is_empty() && !self.waiting()).then_some(self.absolute_path.as_str())
    }

    #[must_use]
    pub fn waiting(&self) -> bool {
        !allowed(self.stored())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn computer_names_are_read_without_asking_the_file_system() {
        for path in [
            r"\\nas\media\a",
            #[cfg(not(unix))]
            "//nas/media/a",
            r"\\?\UNC\nas\media\a",
            r"\\.\unc\nas\media",
            r"/\?/UnC\nas/media\a",
            r"\\nas@SSL\media",
            r"\\nas@8080\media",
            r"\\nas@SSL@443\media",
            "file://nas/media/a",
            "FILE:////nas/media",
            r"\/nas\media",
            r"\\\nas\\media",
        ] {
            assert_eq!(
                computer(path),
                Some(Computer {
                    name: "nas".into(),
                    share: "media".into()
                }),
                "{path}"
            );
        }
        for path in [
            r"C:\media",
            r"\\?\C:\media",
            r"\\.\Z:\a",
            "file:///C:/a",
            "/Volumes/media/a",
            "/mnt/share/a",
            "a.mov",
        ] {
            assert_eq!(computer(path), None, "{path}");
        }
        assert_eq!(
            computer(r"\\nas@SSL\DavWWWRoot\clip").map(|c| c.name),
            Some("nas".into())
        );
        assert_eq!(
            computer("file://guest@nas/media").map(|c| c.name),
            Some("nas".into())
        );
        assert!(!allowed(r"\\nas.local\media"));
        assert!(!allowed(r"\\192.0.2.1\media"));
    }

    #[test]
    fn requests_count_distinct_files_across_shares_and_keep_aliases_separate() {
        let mut doc = Document::new();
        for path in [
            r"\\nas.local\media\one",
            r"\\NAS\media\one",
            r"\\nas/media/ONE",
            r"\\?\UNC\Nas\media\one",
            r"\\nas\other\two",
            r"Z:\three",
        ] {
            let f = serde_json::from_value(serde_json::json!({
                "id": uuid::Uuid::now_v7(), "name": "shot", "media":{"relative_path": path}
            }))
            .unwrap();
            doc.items.push(ProjectItem::Footage(f));
        }
        let requests = pending(&doc);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].name, "nas");
        assert_eq!(requests[0].files.len(), 2);
        assert_eq!(requests[0].location, r"\\NAS");
        assert_eq!(requests[1].name, "nas.local");
        assert!(crate::model::FileParam::single(r"\\nas\colour\look.cube")
            .path_at(0.0)
            .is_none());
        let tables = [r"\\nas\luts\a.cube", r"\\look\luts\b.cube", r"Z:\c.cube"];
        let requests = pending_with(&doc, &tables.map(String::from));
        let counted = |r: &Request| (r.name.clone(), r.files.len());
        assert_eq!(
            requests.iter().map(counted).collect::<Vec<_>>(),
            [
                ("nas".into(), 3),
                ("look".into(), 1),
                ("nas.local".into(), 1)
            ]
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod safety {
    use super::*;

    fn asked(paths: &[&str]) -> Vec<String> {
        let mut doc = Document::new();
        for path in paths {
            let f = serde_json::from_value(serde_json::json!({
                "id": uuid::Uuid::now_v7(), "name": "shot", "media": {"relative_path": path}
            }))
            .unwrap();
            doc.items.push(ProjectItem::Footage(f));
        }
        pending(&doc).into_iter().map(|r| r.location).collect()
    }

    #[test]
    fn the_question_shows_only_what_can_be_told_apart() {
        for (path, shown) in [
            (r"\\nas.invalid\media\a", r"\\nas.invalid\media"),
            (r"\\nas.invalid\Day-01_b$\a", r"\\nas.invalid\Day-01_b$"),
            (r"\\nas.invalid@8443\media\a", r"\\nas.invalid@8443\media"),
            (
                r"\\nas.invalid@SSL@8443\media\a",
                r"\\nas.invalid@8443\media",
            ),
            (r"\\nas.invalid@SSL\media\a", r"\\nas.invalid\media"),
            (r"\\nas.invalid\media, already checked\a", r"\\nas.invalid"),
            (
                r"\\nas.invalid\a-share-name-that-runs-on\a",
                r"\\nas.invalid",
            ),
            ("\\\\nas.invalid\\media\u{a0}b\\a", r"\\nas.invalid"),
            ("\\\\nas.invalid\\m\u{435}dia\\a", r"\\nas.invalid"),
            (
                "\\\\n\u{430}s.invalid\\media\\a",
                "\\\\n\u{430}s.invalid\\media (xn--ns-7kc.invalid)",
            ),
            (
                r"\\bücher.invalid\a b\c",
                r"\\bücher.invalid (xn--bcher-kva.invalid)",
            ),
            (
                r"\\他们为什么不说中文\a",
                r"\\他们为什么不说中文\a (xn--ihqwcrb4cv8a8dqg056pqjye)",
            ),
        ] {
            assert_eq!(asked(&[path]), [shown], "{path}");
        }
        let mut doc = Document::new();
        doc.cache_location = Some(CacheLocation::Custom {
            folder: r"\\nas.invalid\cache".into(),
        });
        assert_eq!(pending(&doc)[0].location, r"\\nas.invalid\cache");
        let mixed = [r"\\nas.invalid\media\a", r"\\nas.invalid@8443\media\b"];
        assert_eq!(asked(&mixed), [r"\\nas.invalid@8443\media"]);
    }

    #[test]
    fn invisible_characters_are_never_offered_or_opened() {
        for c in [
            '\u{34f}',
            '\u{115f}',
            '\u{1160}',
            '\u{17b4}',
            '\u{180e}',
            '\u{2800}',
            '\u{3164}',
            '\u{fe0f}',
            '\u{ffa0}',
            '\u{fff9}',
            '\u{1d173}',
            '\u{e0061}',
            '\u{e0100}',
        ] {
            for path in [format!(r"\\na{c}s\media\a"), format!(r"\\nas\med{c}ia\a")] {
                assert!(computer(&path).is_none() && !allowed(&path), "{path:?}");
            }
        }
    }

    #[test]
    fn a_known_computer_does_not_answer_for_one_that_only_folds_to_it() {
        set_known(
            ["kiln.invalid", "åre.invalid", "склад.invalid"]
                .map(key)
                .into(),
        );
        for path in [
            r"\\KILN.invalid\a",
            r"\\ÅRE.invalid\a",
            r"\\Склад.invalid\a",
        ] {
            assert!(allowed(path), "{path}");
        }
        for path in ["\\\\\u{212a}iln.invalid\\a", "\\\\\u{212b}re.invalid\\a"] {
            assert!(!allowed(path), "{path}");
        }
        assert_eq!(key("\u{212a}İẞ"), "\u{212a}İẞ");
        set_known(BTreeSet::new());
    }

    #[test]
    fn native_unc_names_need_the_same_permission_as_other_shares() {
        for path in [
            r"\??\UNC\nas\share\a",
            r"/??\unc/NAS\share/a",
            r"\??//UnC\\nas/share",
        ] {
            assert!(!allowed(path), "{path}");
            assert!(computer(path).is_some_and(|c| c.name.eq_ignore_ascii_case("nas")));
        }
    }

    #[test]
    fn device_roots_with_dot_components_cannot_be_treated_as_mounted_drives() {
        for path in [
            r"\\.\C:\..\UNC\nas\share\a",
            r"\\?\Z:\.\a",
            r"//./Volume{09a54e07-37f8-4c63-a704-45fb1333b3b5}/../UNC/nas/share/a",
            r"\??\C:\.. \UnC\nas\share",
            r"\\.\c:\folder\...\a",
        ] {
            assert!(!allowed(path) && computer(path).is_none(), "{path}");
        }
        for path in [
            r"\\?\C:\work\shot",
            r"\??\d:\work",
            r"//./volume{09a54e07-37f8-4c63-a704-45fb1333b3b5}/work/a",
        ] {
            assert!(allowed(path), "{path}");
        }
    }

    #[test]
    fn ambiguous_addresses_are_never_offered_or_opened() {
        for path in [
            r"\\?\GLOBALROOT\Device\Mup\nas\share",
            r"//./Global/nas",
            r"\\.\pipe\name",
            r"\??\device\mup\server",
            r"\\?\Volume{not-a-guid}\work",
            r"\\",
            r"////",
            r"\\.\gLoBaL\a",
            r"\\?\vOlUmE{bad}\..\UNC\nas\media",
            r"\\..\share",
            r"\\?\UNC\nas\share\..\another",
            r"//./c:/dir/. /file",
            r"\\?\nAs\share",
            r"\\nas@SSL@x\share",
            r"\\.\UNC",
            r"//nas./share",
            r"//nas /share",
            r"//nas/share. /a",
            r"\\?\UNC\..\nas\share",
            r"\\@SSL\share",
            r"\\?\C:folder\a",
            "file://nas%2fother/share",
            "file:%zz",
            "file://%FF/share",
        ] {
            assert!(computer(path).is_none() && !allowed(path), "{path}");
        }
    }

    #[test]
    fn links_are_checked_after_decoding() {
        assert_eq!(
            target(Path::new("file:///C:/work/shot%201")).as_deref(),
            Some(Path::new("C:/work/shot 1"))
        );
        assert_eq!(
            target(Path::new("file:shots/%C3%A9.png")).as_deref(),
            Some(Path::new("shots/é.png"))
        );
        for path in [
            "file:%5c%5Cnas%5Cmedia%5Cshot",
            "file:%2F%2fnas/media/a",
            "file:///%2fnas/media/a",
            "FiLe://na%73/media/clip%20one",
        ] {
            assert!(!allowed(path), "{path}");
            assert!(
                computer(path).is_some_and(|c| c.name == "nas" && c.share == "media"),
                "{path}"
            );
        }
        assert!(allowed("file:///C:/work/shot%201"));
    }

    #[test]
    fn control_characters_cannot_change_the_computer_shown() {
        for path in [
            "//bad\nname/share/a",
            "//nas/abc\u{202e}def/a",
            "//\u{2067}nas/share/a",
            "//na\u{200b}s/media/a",
        ] {
            assert!(computer(path).is_none() && !allowed(path), "{path:?}");
        }
    }

    #[test]
    #[cfg(any(unix, windows))]
    fn lossy_conversion_does_not_decide_permission() {
        #[cfg(unix)]
        let name = <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(vec![
            b'C', b':', b'/', 0xff,
        ]);
        #[cfg(windows)]
        let name = <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[
            67, 58, 92, 0xd800,
        ]);
        assert!(!permits(std::path::Path::new(&name)));
    }
}
