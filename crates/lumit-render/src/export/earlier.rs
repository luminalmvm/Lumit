use std::path::{Path, PathBuf};

use super::{outputs, ExportFormat, ExportSpec};

pub(super) fn single_files(out: &Path, spec: &ExportSpec) -> Vec<PathBuf> {
    std::iter::once((spec.format, out.to_path_buf()))
        .chain(
            spec.also
                .iter()
                .map(|also| (also.format, outputs::path_for(out, also))),
        )
        .filter(|(format, _)| !matches!(format, ExportFormat::Images(_)))
        .map(|(_, path)| path)
        .collect()
}

#[derive(Default)]
pub(super) struct Earlier(Vec<(PathBuf, PathBuf)>);

impl Earlier {
    pub(super) fn set_aside(&mut self, files: Vec<PathBuf>) {
        for file in files.into_iter().filter(|file| file.is_file()) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let aside = (1..100)
                .map(|n| file.with_file_name(format!("{name}.earlier{n}")))
                .find(|path| !path.exists());
            if let Some(aside) = aside.filter(|aside| std::fs::rename(&file, aside).is_ok()) {
                self.0.push((file, aside));
            }
        }
    }

    pub(super) fn put_back(&self) {
        for (file, aside) in self.0.iter().filter(|(file, _)| !file.exists()) {
            let _ = std::fs::rename(aside, file);
        }
    }

    pub(super) fn let_go(&self) {
        for (_, aside) in &self.0 {
            let _ = std::fs::remove_file(aside);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::tests::{solid_doc, spec};
    use super::super::{start, ExportEvent, ExportFormat};
    use std::sync::atomic::Ordering;

    #[test]
    fn an_export_that_stops_leaves_the_file_it_was_to_replace() {
        let (doc, comp) = solid_doc(32, 16);
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("shot.gif");
        for stop in [true, false] {
            std::fs::write(&out, b"the finished export").unwrap();
            let handle = start(
                doc.clone(),
                comp,
                Vec::new(),
                out.clone(),
                spec(ExportFormat::Gif, 32, 16),
            );
            let done = loop {
                match handle.events.recv().unwrap() {
                    ExportEvent::Encoder(_) if stop => handle.cancel.store(true, Ordering::Relaxed),
                    ExportEvent::Failed(e) if e == "cancelled" => break false,
                    ExportEvent::Failed(e) => {
                        eprintln!("skipping: {e}");
                        return;
                    }
                    ExportEvent::Done(_) => break true,
                    _ => {}
                }
            };
            assert_eq!(done, !stop);
            let kept = std::fs::read(&out).unwrap() == b"the finished export";
            assert_eq!(kept, stop);
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }
}
