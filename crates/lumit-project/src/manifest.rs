use super::{
    read_manifest, semver_triple, Document, Manifest, ProjectError, ProjectItem, FORMAT,
    MIN_READER, SCHEMA_VERSION,
};
use lumit_core::model::{Composition, LayerKind};
use lumit_core::sequence::effect_stack::is_transform_crop;
use lumit_core::sequence::geometry::PicturePlacement;
use lumit_core::sequence::{Clip, ClipSource};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

impl Manifest {
    pub(super) fn current() -> Self {
        Self {
            format: FORMAT.into(),
            schema_version: SCHEMA_VERSION.into(),
            written_by: format!("lumit {}", env!("CARGO_PKG_VERSION")),
            min_reader: MIN_READER.into(),
            extra: serde_json::Map::new(),
        }
    }

    pub(super) fn for_document(doc: &Document, json: &str) -> Self {
        let mut manifest = Self::current();
        if comps(doc).any(|comp| newer_groups(comp) || clips(comp).any(newer_clip))
            || [
                "\"Layered\":{",
                "\"mode\":\"CaptionIn\"",
                "\"mode\":\"CaptionOut\"",
            ]
            .iter()
            .any(|part| json.contains(part))
        {
            manifest.min_reader = SCHEMA_VERSION.into();
        }
        manifest
    }

    pub(super) fn keep_earlier(&self, json: Option<&str>, path: &Path) -> Result<(), ProjectError> {
        let file = match lumit_ingress::files::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let Ok(mut zip) = ZipArchive::new(file) else {
            return Ok(());
        };
        let Ok(held) = read_manifest(&mut zip, FORMAT) else {
            return Ok(());
        };
        let version = semver_triple(&held.schema_version);
        if version >= semver_triple(SCHEMA_VERSION) {
            return Ok(());
        }
        if let Some(json) = json.filter(|_| version >= semver_triple(&self.min_reader)) {
            let entry = zip.by_name("project.json")?;
            if unchanged(entry, json.as_bytes())? {
                return Ok(());
            }
        }
        drop(zip);
        let beside = beside(path, &held.written_by);
        #[cfg(not(target_arch = "wasm32"))]
        if std::fs::hard_link(path, &beside).is_err() {
            let mut output = std::fs::File::create_new(&beside)?;
            let mut input = std::fs::File::open(path)?;
            std::io::copy(&mut input, &mut output)?;
            output.sync_all()?;
        }
        #[cfg(target_arch = "wasm32")]
        lumit_ingress::files::write(&beside, &lumit_ingress::files::read(path)?)?;
        Ok(())
    }
}

fn unchanged(mut entry: impl std::io::Read, mut left: &[u8]) -> Result<bool, ProjectError> {
    let mut buf = [0; 8192];
    loop {
        let size = entry.read(&mut buf)?;
        if size == 0 {
            return Ok(left.is_empty());
        }
        let Some(rest) = left.strip_prefix(&buf[..size]) else {
            return Ok(false);
        };
        left = rest;
    }
}

fn beside(path: &Path, written_by: &str) -> PathBuf {
    let part = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().into_owned());
    let stem = part(path.file_stem()).unwrap_or_default();
    let extension = part(path.extension()).unwrap_or_else(|| "lum".into());
    let version: String = written_by
        .trim_start_matches("lumit")
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        .collect();
    let mut n = 1;
    loop {
        let again = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let name = format!("{stem} (Lumit {version}){again}.{extension}");
        let place = path.with_file_name(name);
        if !lumit_ingress::files::exists(&place) {
            return place;
        }
        n += 1;
    }
}

fn comps(doc: &Document) -> impl Iterator<Item = &Composition> {
    doc.items.iter().filter_map(|item| match item {
        ProjectItem::Composition(comp) => Some(comp.as_ref()),
        _ => None,
    })
}

fn clips(comp: &Composition) -> impl Iterator<Item = &Clip> {
    comp.layers
        .iter()
        .filter_map(|layer| match &layer.kind {
            LayerKind::Sequence { clips } => Some(clips.iter()),
            _ => None,
        })
        .flatten()
}

fn newer_groups(comp: &Composition) -> bool {
    comp.groups.iter().any(|group| {
        group.retime.is_some()
            || group.pass_through && !group.effects.is_empty()
            || group.members.is_empty()
            || group
                .position
                .is_some_and(|position| position.parent.is_some())
    })
}

fn newer_clip(clip: &Clip) -> bool {
    let moved = |p: &PicturePlacement| {
        p.source != p.canvas || *p != PicturePlacement::new(p.source, p.canvas, p.sizing)
    };
    clip.source == ClipSource::Adjustment
        || clip.placement.as_deref().is_some_and(moved)
        || clip.effects.iter().any(is_transform_crop)
        || !clip.masks.is_empty()
        || !clip.paint.is_empty()
        || clip.puppet.is_some()
        || clip.graph.is_some()
        || clip.edges.iter().any(Option::is_some)
}
