use super::{captions_out, export_format, first_file, to_export_spec, with_format_extension};
use crate::api::export::{BridgeCaptionsOut, BridgeExportAlso, BridgeExportSpec};
use lumit_core::connections::permits;
use lumit_core::model::Composition;
use lumit_media::exists;
use lumit_render::export::captions::{sidecar_taken, CaptionsOut};
use lumit_render::export::format::ExportFormat;
use lumit_render::export::sound_only::{stem_files, stem_names};
use std::path::{Path, PathBuf};

/// `out_path` with its format's ending, or the first free numbered name
/// beside it when that is taken already, by a file or by the queue.
pub(crate) fn untaken_path(
    out_path: &str,
    codec: &str,
    captions: BridgeCaptionsOut,
    also: &[BridgeExportAlso],
) -> String {
    if path_taken(out_path, codec, captions, also) {
        free_path(out_path, codec, captions, also)
    } else {
        with_format_extension(out_path, codec)
    }
}

/// Whether an export to `out_path` would write over something: a file already
/// there, or an export still waiting or running in the queue under that name.
/// The caption files it writes beside it count too, and so do its `also` files.
pub(crate) fn path_taken(
    out_path: &str,
    codec: &str,
    captions: BridgeCaptionsOut,
    also: &[BridgeExportAlso],
) -> bool {
    taken_by_another(out_path, codec, captions, also, None)
}

pub(crate) fn taken_by_another(
    out_path: &str,
    codec: &str,
    captions: BridgeCaptionsOut,
    also: &[BridgeExportAlso],
    except: Option<u32>,
) -> bool {
    let writes = Writes {
        codec,
        captions,
        also,
        stems: &[],
    };
    in_the_way(out_path, &writes, except).is_some()
}

#[derive(Clone, Copy)]
pub(crate) struct Writes<'a> {
    pub codec: &'a str,
    pub captions: BridgeCaptionsOut,
    pub also: &'a [BridgeExportAlso],
    pub stems: &'a [String],
}

impl Writes<'_> {
    fn whole(&self, path: &str) -> Vec<(String, String)> {
        let stems = matches!(export_format(self.codec), Ok(ExportFormat::Stems(_)));
        (!stems)
            .then(|| (path.to_owned(), self.codec.to_owned()))
            .into_iter()
            .chain(super::also::paths(path, self.also))
            .collect()
    }

    fn captions(&self) -> CaptionsOut {
        match export_format(self.codec) {
            Ok(ExportFormat::Captions(file)) => CaptionsOut::File(file),
            _ => captions_out(self.captions),
        }
    }

    fn stem_files(&self, path: &str) -> Vec<PathBuf> {
        export_format(self.codec)
            .map(|format| stem_files(self.stems, Path::new(path), format))
            .unwrap_or_default()
    }

    pub(crate) fn files(&self, out_path: &str) -> Vec<String> {
        let path = with_format_extension(out_path, self.codec);
        let whole = self.whole(&path).into_iter().flat_map(|(path, codec)| {
            let frame = matches!(export_format(&codec), Ok(ExportFormat::Images(_)))
                .then(|| first_file(&path, &codec));
            std::iter::once(PathBuf::from(path)).chain(frame)
        });
        let captions = match self.captions() {
            CaptionsOut::File(file) => Some(Path::new(&path).with_extension(file.extension())),
            _ => None,
        };
        whole
            .chain(captions)
            .chain(self.stem_files(&path))
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    }

    pub(crate) fn there(&self, out_path: &str) -> Option<PathBuf> {
        let path = with_format_extension(out_path, self.codec);
        let captions = self.captions();
        let beside = || match captions {
            CaptionsOut::File(file) if sidecar_taken(Path::new(&path), captions) => {
                Some(Path::new(&path).with_extension(file.extension()))
            }
            _ => None,
        };
        let whole = self.whole(&path);
        let mut whole = whole.iter().map(|(path, codec)| first_file(path, codec));
        whole
            .find(|path| exists(path))
            .or_else(beside)
            .or_else(|| self.stem_files(&path).into_iter().find(|p| exists(p)))
    }

    pub(crate) fn claimed(&self, out_path: &str, by: &[String]) -> Option<String> {
        let mut files = self.files(out_path).into_iter();
        files.find(|file| by.iter().any(|other| same_file(file, other)))
    }
}

pub(crate) fn stems_of(comp: &Composition, spec: &BridgeExportSpec) -> Vec<String> {
    to_export_spec(spec, comp.width, comp.height)
        .map(|spec| stem_names(comp, &spec))
        .unwrap_or_default()
}

pub(crate) fn untaken_by(comp: &Composition, spec: &BridgeExportSpec, path: &str) -> String {
    let writes = Writes {
        codec: &spec.codec,
        captions: spec.captions,
        also: &spec.also,
        stems: &stems_of(comp, spec),
    };
    let taken = |path: &str| in_the_way(path, &writes, None).is_some();
    let path = with_format_extension(path, &spec.codec);
    if taken(&path) {
        free_beside(path, taken)
    } else {
        path
    }
}

pub(crate) fn in_the_way(
    out_path: &str,
    writes: &Writes<'_>,
    except: Option<u32>,
) -> Option<PathBuf> {
    writes.there(out_path).or_else(|| {
        let queued = super::driving::finished::to_be_written(except);
        writes.claimed(out_path, &queued).map(PathBuf::from)
    })
}

pub(super) fn beside(path: &Path, before: &str) -> Vec<PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = format!("{stem}{before}");
    let folder = path
        .parent()
        .filter(|_| permits(path))
        .map(std::fs::read_dir);
    let mut found: Vec<_> = folder
        .and_then(Result::ok)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|p| p.extension() == path.extension())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&name))
        })
        .collect();
    found.sort();
    found
}

pub(super) fn same_file(a: &str, b: &str) -> bool {
    let plain = |path: &str| {
        let path = path.to_lowercase();
        if cfg!(windows) {
            path.replace('/', "\\")
        } else {
            path
        }
    };
    plain(a) == plain(b)
}

/// The first of `name_2.ext`, `name_3.ext`, … that writes over nothing, for
/// Keep both. `out_path` itself when every number up to the cap is taken.
pub(crate) fn free_path(
    out_path: &str,
    codec: &str,
    captions: BridgeCaptionsOut,
    also: &[BridgeExportAlso],
) -> String {
    free_beside(with_format_extension(out_path, codec), |p| {
        path_taken(p, codec, captions, also)
    })
}

pub(super) fn free_beside(path: String, taken: impl Fn(&str) -> bool) -> String {
    numbered(&path, taken).unwrap_or(path)
}

pub(crate) fn numbered(path: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    let file = Path::new(path);
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let numbered = stem.rsplit_once('_').and_then(|(name, n)| {
        let n = n.parse::<u32>().ok().filter(|n| *n > 1)?;
        let plain = file.with_file_name(format!("{name}{ext}"));
        taken(&plain.to_string_lossy()).then_some((name, n))
    });
    let (stem, after) = numbered.unwrap_or((stem, 1));
    (after + 1..after + 10_000)
        .map(|n| file.with_file_name(format!("{stem}_{n}{ext}")))
        .map(|p| p.to_string_lossy().into_owned())
        .find(|p| !taken(p))
}
