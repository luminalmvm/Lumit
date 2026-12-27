use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_core::model::Document;
use uuid::Uuid;

use super::{captions, own_footage, sound_only, ExportSpec};
use crate::mix::jobs::AudioJob;

#[derive(Default)]
pub(super) struct Earlier(Vec<(PathBuf, PathBuf)>);

impl Earlier {
    pub(super) fn make_way(
        &mut self,
        doc: &Arc<Document>,
        comp: Uuid,
        jobs: &[AudioJob],
        out: &Path,
        spec: &ExportSpec,
        cancel: &AtomicBool,
    ) -> Result<Vec<PathBuf>, String> {
        let stop = || cancel.load(Ordering::Relaxed);
        super::outputs::check(spec)?;
        own_footage::check(doc, comp, jobs, out, spec)?;
        if let Some(dir) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            own_footage::permitted(dir)?;
            lumit_ingress::files::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut written = captions::write_files(doc, comp, out, spec, self, &stop)?;
        match sound_only::write_stems(doc, comp, jobs, out, spec, self, cancel) {
            Ok(stems) => written.extend(stems),
            Err(e) => {
                for file in written {
                    let _ = std::fs::remove_file(file);
                }
                return Err(e);
            }
        }
        self.set_aside(own_footage::files(doc, comp, out, spec)?);
        Ok(written)
    }

    pub(super) fn set_aside(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        for file in files
            .into_iter()
            .filter(|file| lumit_core::connections::permits(file) && file.is_file())
        {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let aside = (1..100)
                .map(|n| file.with_file_name(format!("{name}.earlier{n}")))
                .find(|path| lumit_core::connections::permits(path) && !path.exists());
            if let Some(aside) = aside.filter(|aside| std::fs::rename(&file, aside).is_ok()) {
                self.0.push((file, aside));
            }
        }
    }

    pub(super) fn put_back(&self) {
        for (file, aside) in &self.0 {
            let _ = lumit_ingress::files::rename(aside, file);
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
    fn a_still_that_was_half_written_gives_way_to_the_earlier_one() {
        let dir = tempfile::tempdir().unwrap();
        let still = dir.path().join("shot_0002.png");
        std::fs::write(&still, b"the finished still").unwrap();
        let mut earlier = super::Earlier::default();
        earlier.set_aside([still.clone()]);
        std::fs::write(&still, b"the fin").unwrap();
        earlier.put_back();
        assert_eq!(std::fs::read(&still).unwrap(), b"the finished still");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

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
