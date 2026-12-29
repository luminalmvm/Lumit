use super::{
    captions_out, export_format, first_file, queue_list, with_format_extension, QueueRowState,
};
use crate::api::export::{BridgeCaptionsOut, BridgeExportAlso};
use lumit_render::export::captions::{sidecar_taken, CaptionsOut};
use lumit_render::export::format::ExportFormat;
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
    in_the_way(out_path, codec, captions, also, except).is_some()
}

pub(crate) fn in_the_way(
    out_path: &str,
    codec: &str,
    captions: BridgeCaptionsOut,
    also: &[BridgeExportAlso],
    except: Option<u32>,
) -> Option<PathBuf> {
    let path = with_format_extension(out_path, codec);
    let format = export_format(codec);
    let files: Vec<_> = (!matches!(format, Ok(ExportFormat::Stems(_))))
        .then(|| (path.clone(), codec.to_owned()))
        .into_iter()
        .chain(super::also::paths(&path, also))
        .collect();
    let there = files
        .iter()
        .map(|(p, c)| first_file(p, c))
        .find(|p| p.exists());
    let captions = match format {
        Ok(ExportFormat::Captions(file)) => CaptionsOut::File(file),
        _ => captions_out(captions),
    };
    let beside = || match captions {
        CaptionsOut::File(format) if sidecar_taken(Path::new(&path), captions) => {
            Some(Path::new(&path).with_extension(format.extension()))
        }
        _ => None,
    };
    let queued = || {
        let rows = queue_list();
        let waiting = rows.iter().filter(|row| {
            Some(row.id) != except
                && matches!(
                    row.state,
                    QueueRowState::Waiting | QueueRowState::Running { .. }
                )
        });
        let theirs: Vec<_> = waiting
            .flat_map(|row| std::iter::once(&row.out_path).chain(&row.also))
            .collect();
        let taken = files
            .iter()
            .find(|(p, _)| theirs.iter().any(|t| same_file(t, p)));
        taken.map(|(p, _)| PathBuf::from(p))
    };
    there.or_else(beside).or_else(queued)
}

#[cfg(feature = "media")]
pub(super) fn beside(path: &Path, before: &str) -> Option<PathBuf> {
    let name = format!("{}{before}", path.file_stem()?.to_str()?);
    let ending = path.extension()?.to_str()?;
    let mut found: Vec<_> = std::fs::read_dir(path.parent()?)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == ending))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&name))
        })
        .collect();
    found.sort();
    found.into_iter().next()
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
