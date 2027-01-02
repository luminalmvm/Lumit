use super::*;
use serde::{Deserialize, Serialize};

pub struct Left {
    pub(super) kept: Completed,
    pub frames: usize,
    pub total: usize,
}

#[derive(Serialize, Deserialize)]
struct Frames {
    version: u32,
    names: Vec<PathBuf>,
    settings: Vec<Option<Settings>>,
    sources: Sources,
}

impl Left {
    pub fn needs(&self, into: &Path) -> u64 {
        let copied = self.kept.copied(into) as f64;
        let moved = self.kept.folder.bytes() as f64 - copied;
        let more = self.total.saturating_sub(self.frames) as f64;
        ((copied * self.total as f64 + moved * more) / self.frames.max(1) as f64) as u64
    }

    pub fn find(
        folders: &[PathBuf],
        doc: &Arc<Document>,
        comp_id: Uuid,
        spec: &ExportSpec,
    ) -> Option<Self> {
        let doc = super::super::deliver::drawn(doc, comp_id, spec);
        let comp = doc.comp(comp_id)?;
        folders
            .iter()
            .filter_map(|folder| {
                let (folder, frames) = Folder::left_at(folder)?;
                let frames: Frames = serde_json::from_slice(&frames).ok()?;
                if frames.version != lumit_eval::algo::ALGO_VERSION {
                    return None;
                }
                let kept = Completed {
                    paths: frames.names.iter().map(|n| folder.path().join(n)).collect(),
                    folder,
                    document: doc.clone(),
                    analyses: None,
                    span: frame::Span::of(comp, spec),
                    written: 0,
                    settings: frames.settings,
                    sources: frames.sources,
                };
                kept.left()
            })
            .max_by_key(|left| left.frames)
    }
}

impl Completed {
    pub(super) fn describe(&self) {
        let frames = Frames {
            version: lumit_eval::algo::ALGO_VERSION,
            names: self
                .paths
                .iter()
                .filter_map(|path| Some(path.file_name()?.into()))
                .collect(),
            settings: self.settings.clone(),
            sources: self.sources.clone(),
        };
        if let Ok(frames) = serde_json::to_vec(&frames) {
            let _ = self.folder.describe(&frames);
        }
    }

    pub(super) fn left(mut self) -> Option<Left> {
        if self.settings.len() != self.paths.len() {
            return None;
        }
        let total = self.span.total;
        let stills = self
            .paths
            .iter()
            .zip(&self.settings)
            .filter(|(_, settings)| settings.is_none())
            .map(|(path, _)| {
                (1..=total)
                    .take_while(|n| sequence_frame_path(path, *n).is_file())
                    .count()
                    .saturating_sub(1)
            })
            .min();
        self.written = stills.unwrap_or(total);
        let frames = self.checkpoints(self.written, total, &|| false);
        self.written = frames;
        (frames > 0).then_some(Left {
            kept: self,
            frames,
            total,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::export::container::{Container::*, Sound};
    use crate::export::tests::{solid_doc, spec};
    use lumit_core::time::{CompTime, Rational};
    use lumit_media::encode::{ImageFormat, VideoCodec};

    const TOTAL: usize = 150;

    fn hidden(dir: &Path) -> Option<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|file| file.unwrap().path())
            .find(|path| path.is_dir())
    }

    fn follow(handle: &ExportHandle, mut seen: impl FnMut(usize)) -> Result<(), String> {
        loop {
            match handle.events.recv().unwrap() {
                ExportEvent::Progress { frame, total } if total > 0 => seen(frame),
                ExportEvent::Failed(why) => return Err(why),
                ExportEvent::Done(_) => return Ok(()),
                _ => {}
            }
        }
    }

    fn carries_on(format: ExportFormat, ext: &str, crashed: bool) {
        let missing = matches!(format, ExportFormat::Video(codec) if !codec.in_this_build());
        if cfg!(target_os = "macos") && missing {
            eprintln!("skipped: this FFmpeg has no encoder for {format:?}");
            return;
        }
        let (mut doc, comp) = solid_doc(64, 48);
        if let Some(ProjectItem::Composition(c)) = Arc::make_mut(&mut doc).item_mut(comp) {
            Arc::make_mut(c).layers[0].out_point = CompTime(Rational::new(47, 30).unwrap());
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("shot.{ext}"));
        std::fs::write(&path, b"an earlier export").unwrap();
        let stills = outputs::AlsoWrite {
            format: ExportFormat::Images(ImageFormat::Png),
            suffix: "_stills".into(),
            own: None,
        };
        let beside = outputs::path_for(&path, &stills);
        let setup = ExportSpec {
            range: Some((0, TOTAL)),
            also: vec![stills],
            ..spec(format, 64, 48)
        };
        let stopped = &crate::export::out::tests::STOPPED;
        stopped.lock().unwrap().push(dir.path().to_path_buf());
        let handle = start(doc.clone(), comp, vec![], path.clone(), setup.clone());
        let aside = dir.path().join("aside");
        let block = if crashed { 140 } else { 120 };
        let mut blocked = false;
        let ended = follow(&handle, |frame| {
            let folder = || hidden(dir.path()).unwrap();
            if !std::mem::replace(&mut blocked, true) {
                let stills = folder().join(beside.file_name().unwrap());
                std::fs::create_dir(sequence_frame_path(&stills, block)).unwrap();
            }
            if crashed && frame >= 110 && !aside.exists() {
                let from = folder();
                std::fs::create_dir(&aside).unwrap();
                for file in std::fs::read_dir(from).unwrap() {
                    let file = file.unwrap();
                    if file.path().is_file() {
                        std::fs::copy(file.path(), aside.join(file.file_name())).unwrap();
                    }
                }
                handle.cancel();
            }
        });
        let why = ended.unwrap_err();
        if why.starts_with("export renderer:") {
            lumit_gpu::no_adapter();
            return;
        }
        let left = if crashed {
            assert!(handle.left().is_none() || why != "cancelled");
            let folder = dir.path().join(".lumit-export-left");
            std::fs::rename(&aside, &folder).unwrap();
            Left::find(&[folder], &doc, comp, &setup)
        } else {
            handle.left()
        };
        let left = left.unwrap_or_else(|| panic!("{format:?} kept nothing: {why}"));
        let kept = left.frames;
        assert!((1..block).contains(&kept), "{format:?} kept {kept}");
        assert_eq!(left.total, TOTAL);
        assert_eq!(std::fs::read(&path).unwrap(), b"an earlier export");
        let handle = start_from(
            Some((left, |_| None)),
            doc,
            comp,
            vec![],
            path.clone(),
            setup,
        );
        let mut first = None;
        follow(&handle, |frame| first = first.or(Some(frame))).unwrap();
        assert_eq!(first, Some(kept), "{format:?}");
        assert_eq!(hidden(dir.path()), None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), TOTAL + 1);
        let lit = |rgba: &[u8]| rgba[4 * (24 * 64 + 32)] > 128;
        for n in 1..=TOTAL {
            let still = std::fs::File::open(sequence_frame_path(&beside, n)).unwrap();
            let mut still = png::Decoder::new(std::io::BufReader::new(still))
                .read_info()
                .unwrap();
            let mut pixels = vec![0; still.output_buffer_size().unwrap()];
            let row = still.next_frame(&mut pixels).unwrap().line_size;
            assert_eq!(
                pixels[24 * row + row / 2] > 128,
                n <= 47,
                "{format:?} still {n}"
            );
        }
        let index = lumit_media::index::build_frame_index(&path).unwrap();
        assert_eq!(index.frame_count(), TOTAL, "{format:?}");
        let mut film = lumit_media::decode::VideoDecoder::open_with(&path, index, false).unwrap();
        for n in 0..TOTAL {
            let frame = film.frame_rgba(n, None).unwrap().narrowed();
            assert_eq!(lit(&frame.rgba), n < 47, "{format:?} at {n}");
        }
    }

    #[test]
    fn a_start_that_is_refused_keeps_the_frames_there_were() {
        let (doc, comp) = solid_doc(16, 16);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.mp4");
        std::fs::create_dir(&path).unwrap();
        let setup = spec(ExportFormat::Video(VideoCodec::H264), 16, 16);
        let kept = |settings: Vec<Option<Settings>>| {
            let folder = Folder::beside(dir.path()).unwrap();
            let stills = folder.path().join("shot.png");
            for n in 1..=3 {
                std::fs::write(sequence_frame_path(&stills, n), b"still").unwrap();
            }
            Completed {
                folder,
                paths: vec![stills],
                document: doc.clone(),
                analyses: None,
                span: frame::Span::of(doc.comp(comp).unwrap(), &setup),
                written: 0,
                settings,
                sources: vec![(
                    dir.path().join("gone.mov"),
                    Some((1, std::time::UNIX_EPOCH)),
                )],
            }
        };
        assert!(kept(vec![]).left().is_none());
        let kept = kept(vec![None]);
        assert_eq!(kept.missing().unwrap(), "gone.mov is missing");
        let left = kept.left().unwrap();
        assert_eq!((left.frames, left.kept.copied(dir.path())), (2, 0));
        let left = Some((left, (|_| None) as FreeSpace));
        let handle = start_from(left, doc.clone(), comp, vec![], path, setup.clone());
        assert!(follow(&handle, |_| {}).is_err());
        assert_eq!(handle.left().unwrap().frames, 2);
    }

    #[test]
    fn a_stopped_export_carries_on_from_the_frames_it_kept() {
        use VideoCodec::*;
        for (codec, container) in [
            (H264, Mp4),
            (H264, Mov),
            (H264, Mkv),
            (Hevc, Mp4),
            (Vp9, WebM),
            (Vp9, Mkv),
            (Av1, WebM),
            (Av1, Mkv),
            (HapQ, Mov),
            (ProRes422, Mov),
            (ProRes422, Mkv),
        ] {
            let format = ExportFormat::video(codec, container, Sound::usual(codec)).unwrap();
            for crashed in [false, true] {
                carries_on(format, container.extension(), crashed);
            }
        }
        let mp4 = ExportFormat::video(Av1, Mp4, Sound::Aac).unwrap();
        for crashed in [false, true] {
            carries_on(mp4, "mp4", crashed);
        }
    }
}
