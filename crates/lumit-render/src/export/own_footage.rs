use std::collections::HashSet;
use std::path::{Path, PathBuf};

use lumit_core::model::{comp_footage_items, Document, ProjectItem};
use lumit_media::sequence::MediaSource;
use uuid::Uuid;

use super::{format::ExportFormat, frame, outputs, sound_only, ExportSpec};
use crate::mix::jobs::AudioJob;

fn sources(doc: &Document, comp: Uuid, jobs: &[AudioJob]) -> HashSet<PathBuf> {
    let mut found: HashSet<PathBuf> = jobs
        .iter()
        .filter(|job| lumit_core::connections::permits(&job.sound.path))
        .filter_map(|job| job.sound.path.canonicalize().ok())
        .collect();
    let items = doc
        .comp(comp)
        .map(|c| comp_footage_items(doc, c))
        .unwrap_or_default();
    for item in items {
        let Some(ProjectItem::Footage(f)) = doc.item(item) else {
            continue;
        };
        let Ok(path) = Path::new(f.media.on_disk()).canonicalize() else {
            continue;
        };
        let source = MediaSource {
            sequence_fps: f.sequence_fps(),
            ..MediaSource::file(&path)
        };
        if let Some((run, _)) = source.run() {
            found.extend((0..run.count as usize).map(|n| run.file_at(n)));
        }
        found.insert(path);
    }
    found
}

pub(super) fn permitted(out: &Path) -> Result<(), String> {
    if lumit_core::connections::permits(out) {
        return Ok(());
    }
    Err(
        match out.to_str().and_then(lumit_core::connections::computer) {
            Some(host) => format!(r"\\{} isn't in Allowed computers", host.name),
            None => format!(
                "{}: {}",
                out.display(),
                std::io::ErrorKind::PermissionDenied
            ),
        },
    )
}

pub fn refuse<'a>(
    doc: &Document,
    comp: Uuid,
    jobs: &[AudioJob],
    outs: impl IntoIterator<Item = &'a Path>,
) -> Result<(), String> {
    let mut sources = None;
    for out in outs {
        permitted(out)?;
        let Ok(there) = out.canonicalize() else {
            continue;
        };
        if sources
            .get_or_insert_with(|| self::sources(doc, comp, jobs))
            .contains(&there)
        {
            let name = out.file_name().unwrap_or(out.as_os_str()).to_string_lossy();
            return Err(format!(
                "{name} is footage this composition uses, so it can't be written over"
            ));
        }
    }
    Ok(())
}

pub(super) fn check(
    doc: &Document,
    comp: Uuid,
    jobs: &[AudioJob],
    out: &Path,
    spec: &ExportSpec,
) -> Result<(), String> {
    permitted(out)?;
    let outs = files(doc, comp, out, spec)?;
    refuse(doc, comp, jobs, outs.iter().map(PathBuf::as_path))
}

pub(super) fn files(
    doc: &Document,
    comp: Uuid,
    out: &Path,
    spec: &ExportSpec,
) -> Result<Vec<PathBuf>, String> {
    let c = doc.comp(comp).ok_or("composition missing")?;
    let total = frame::Span::of(c, spec).total;
    let mut outs = Vec::new();
    let files = std::iter::once((spec.format, out.to_path_buf())).chain(
        spec.also
            .iter()
            .map(|also| (also.format, outputs::path_for(out, also))),
    );
    for (format, path) in files {
        match format {
            ExportFormat::Images(_) => {
                outs.extend((1..=total).map(|n| lumit_media::encode::sequence_frame_path(&path, n)))
            }
            ExportFormat::Stems(_) | ExportFormat::Captions(_) => {}
            _ => outs.push(path),
        }
    }
    let stems = sound_only::stem_names(c, spec);
    outs.extend(sound_only::stem_files(&stems, out, spec.format));
    Ok(outs)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::tests::{solid_doc, spec};
    use super::super::{start, ExportEvent};
    use super::*;
    use lumit_core::model::{FootageItem, LayerKind, MediaRef, SequenceRef};
    use lumit_core::time::FrameRate;
    use lumit_media::encode::{sequence_frame_path, ImageFormat, VideoCodec};
    use std::sync::Arc;

    fn footage_doc(file: &Path, sequence: bool) -> (Arc<Document>, Uuid) {
        let (doc, comp) = solid_doc(32, 16);
        let mut doc = Document::clone(&doc);
        let id = Uuid::now_v7();
        doc.items.push(ProjectItem::Footage(FootageItem {
            sequence: sequence.then(|| SequenceRef {
                frame_rate: FrameRate::new(24, 1).unwrap(),
                extra: serde_json::Map::new(),
            }),
            id,
            name: "Clip".into(),
            media: MediaRef {
                relative_path: String::new(),
                absolute_path: file.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
        doc.comp_mut(comp).unwrap().layers[0].kind = LayerKind::Footage { item: id };
        (Arc::new(doc), comp)
    }

    fn refused(doc: &Arc<Document>, comp: Uuid, out: &Path, spec: ExportSpec) -> String {
        let handle = start(doc.clone(), comp, Vec::new(), out.to_path_buf(), spec);
        loop {
            match handle.events.recv().unwrap() {
                ExportEvent::Failed(e) => return e,
                ExportEvent::Done(_) => panic!("the export wrote over its own footage"),
                _ => {}
            }
        }
    }

    #[test]
    fn an_export_to_another_computer_that_is_not_allowed_names_it() {
        let (doc, comp) = solid_doc(32, 16);
        let out = Path::new(r"\\gone.invalid\exports\shot.mp4");
        let why = refused(
            &doc,
            comp,
            out,
            spec(ExportFormat::Video(VideoCodec::H264), 32, 16),
        );
        assert!(why.starts_with(r"\\gone.invalid "), "{why}");
    }

    #[test]
    fn an_export_never_writes_over_its_own_footage() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        std::fs::write(&clip, b"the only copy").unwrap();
        let (doc, comp) = footage_doc(&clip, false);
        let out = dir.path().join(".").join("clip.mp4");
        let why = refused(
            &doc,
            comp,
            &out,
            spec(ExportFormat::Video(VideoCodec::H264), 32, 16),
        );
        assert!(why.contains("clip.mp4"), "{why}");
        assert_eq!(std::fs::read(&clip).unwrap(), b"the only copy");

        let shot = dir.path().join("shot.png");
        for n in 1..=3 {
            std::fs::write(sequence_frame_path(&shot, n), [n as u8]).unwrap();
        }
        let (doc, comp) = footage_doc(&sequence_frame_path(&shot, 1), true);
        refused(
            &doc,
            comp,
            &shot,
            spec(ExportFormat::Images(ImageFormat::Png), 32, 16),
        );
        for n in 1..=3 {
            assert_eq!(
                std::fs::read(sequence_frame_path(&shot, n)).unwrap(),
                [n as u8]
            );
        }
    }
}
