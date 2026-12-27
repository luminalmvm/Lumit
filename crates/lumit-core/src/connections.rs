use arc_swap::ArcSwap;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use crate::model::{Document, MediaRef, ProjectItem};

#[derive(Debug, Eq, PartialEq)]
pub struct Computer<'a> {
    pub name: &'a str,
    pub share: &'a str,
}

fn drive(s: &str) -> bool {
    matches!(s.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':'])
}

#[must_use]
pub fn computer(path: &str) -> Option<Computer<'_>> {
    address(path).map(|(host, _)| host)
}

fn address(path: &str) -> Option<(Computer<'_>, &str)> {
    let slash = ['/', '\\'];
    let link = path
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"));
    let path = if link { &path[5..] } else { path };
    let tail = path.strip_prefix(slash)?.strip_prefix(slash)?;
    if link && tail.starts_with(slash) && !tail[1..].starts_with(slash) {
        return None;
    }
    fn take(s: &str) -> Option<(&str, &str)> {
        let slash = ['/', '\\'];
        let s = s.trim_start_matches(slash);
        if s.is_empty() {
            return None;
        }
        Some(s.split_once(slash).unwrap_or((s, "")))
    }
    let (mut name, mut rest) = take(tail)?;
    if matches!(name, "?" | ".") {
        (name, rest) = take(rest)?;
        if name.starts_with("Volume{") {
            return None;
        }
        if name.eq_ignore_ascii_case("UNC") {
            (name, rest) = take(rest)?;
        }
    }
    if drive(name) {
        return None;
    }
    let share = take(rest).map_or("", |(part, _)| part);
    if link {
        name = name.rsplit('@').next()?;
    } else if let Some((host, suffix)) = name.split_once('@') {
        if suffix
            .split('@')
            .all(|s| s.eq_ignore_ascii_case("ssl") || s.parse::<u16>().is_ok())
        {
            name = host;
        }
    }
    Some((Computer { name, share }, rest))
}

static KNOWN: LazyLock<ArcSwap<BTreeSet<String>>> = LazyLock::new(ArcSwap::default);

pub fn set_known(known: BTreeSet<String>) {
    KNOWN.store(Arc::new(known));
}

#[must_use]
pub fn allowed(path: &str) -> bool {
    computer(path).is_none_or(|host| KNOWN.load().contains(&host.name.to_lowercase()))
}

#[must_use]
pub fn permits(path: &std::path::Path) -> bool {
    allowed(&path.to_string_lossy())
}

#[derive(Debug, Eq, PartialEq)]
pub struct Request {
    pub name: String,
    pub location: String,
    pub files: Vec<String>,
}

#[must_use]
pub fn pending(doc: &Document) -> Vec<Request> {
    let mut found = BTreeMap::<String, (String, BTreeMap<String, String>)>::new();
    let mut add = |path: &str| {
        let Some((host, rest)) = address(path) else {
            return;
        };
        let name = host.name.to_lowercase();
        if KNOWN.load().contains(&name) {
            return;
        }
        let (_, files) = found.entry(name).or_insert_with(|| {
            let mut location = format!(r"\\{}", host.name);
            if !host.share.is_empty() {
                location.push('\\');
                location.push_str(host.share);
            }
            (location, BTreeMap::new())
        });
        let key = rest.replace('/', r"\").to_lowercase();
        files.entry(key).or_insert_with(|| path.to_owned());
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
    for comp in doc.comps() {
        if let Some(file) = comp.template_data_file() {
            add(file);
            if let (Some(template), Some(data)) = (comp.template(), comp.template_data()) {
                for row in 0..data.table.rows.len() {
                    if let Some(values) = crate::template::feed::row_values(&template, &data, row) {
                        for (_, cell) in values.files {
                            let path = crate::template::version::cell_file(file, &cell);
                            if computer(&cell).is_some() {
                                add(&cell);
                            } else {
                                add(&path.to_string_lossy());
                            }
                        }
                    }
                }
            }
        }
    }
    let mut requests: Vec<_> = found
        .into_iter()
        .map(|(name, (location, files))| Request {
            name,
            location,
            files: files.into_values().collect(),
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
    pub fn hold_for_connection(&mut self) -> bool {
        if !self.waiting() {
            return false;
        }
        if !self.absolute_path.is_empty() {
            if self.relative_path.is_empty() {
                self.relative_path = std::mem::take(&mut self.absolute_path);
            } else {
                self.absolute_path.clear();
            }
        }
        true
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
                    name: "nas",
                    share: "media"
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
            Some("nas")
        );
        assert_eq!(
            computer("file://guest@nas/media").map(|c| c.name),
            Some("nas")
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
            "//nas/media/ONE",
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
        assert_eq!(requests[1].name, "nas.local");
        assert!(crate::model::FileParam::single(r"\\nas\colour\look.cube")
            .path_at(0.0)
            .is_none());
    }
}
