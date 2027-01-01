use std::path::{Path, PathBuf};

use lumit_core::model::Composition;

use super::write::Sink;
use super::{captions, cause, frame, ExportSpec};

pub(super) type File = (PathBuf, Result<(), String>);

pub(super) fn verdict(files: &[File]) -> Result<(), String> {
    let failed = || {
        files
            .iter()
            .filter_map(|(path, wrote)| Some((path, wrote.as_ref().err()?)))
    };
    let Some((_, first)) = failed().next() else {
        return Ok(());
    };
    if failed().count() == files.len() && failed().all(|(_, why)| why == first) {
        return Err(first.clone());
    }
    let said = |(path, why): (&PathBuf, &String)| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        format!("{}{}: {why}", cause::NOT_WRITTEN, name.to_string_lossy())
    };
    Err(failed().map(said).collect::<Vec<_>>().join("; "))
}

pub(super) struct Out {
    pub(super) spec: ExportSpec,
    pub(super) path: PathBuf,
    pub(super) subtitles: captions::Embedded,
    pub(super) sink: Sink,
    pub(super) limit: Option<u64>,
    cut: Option<usize>,
    pub(super) failed: Option<String>,
    pub(super) pack: frame::Pack,
}

impl Out {
    pub(super) fn new(
        spec: ExportSpec,
        path: PathBuf,
        subtitles: captions::Embedded,
        sink: Sink,
        comp: &Composition,
    ) -> Self {
        let pack = frame::Pack::new(&spec, comp, sink.size());
        Self {
            spec,
            path,
            subtitles,
            sink,
            limit: None,
            cut: None,
            failed: None,
            pack,
        }
    }

    pub(super) fn split(&mut self) -> (&frame::Pack, Writing<'_>) {
        let writing = Writing {
            sound: frame::carries_sound(&self.spec),
            sink: &mut self.sink,
            subtitles: &mut self.subtitles,
            path: &self.path,
            limit: self.limit,
            cut: &mut self.cut,
            failed: &mut self.failed,
        };
        (&self.pack, writing)
    }

    fn share(&self, total: usize) -> f64 {
        let Some(limit) = self.limit else {
            return 0.0;
        };
        let size = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        let share = size as f64 / limit.max(1) as f64;
        self.cut
            .map_or(share, |n| share * total as f64 / n.max(1) as f64)
    }

    pub(super) fn done(&mut self, total: usize) -> Result<f64, String> {
        let Some(why) = self.failed.take() else {
            return Ok(self.share(total));
        };
        self.sink.discard(&self.path);
        Err(why)
    }
}

pub(super) struct Writing<'a> {
    pub(super) sink: &'a mut Sink,
    pub(super) subtitles: &'a mut captions::Embedded,
    pub(super) sound: bool,
    path: &'a Path,
    limit: Option<u64>,
    cut: &'a mut Option<usize>,
    failed: &'a mut Option<String>,
}

impl Writing<'_> {
    pub(super) fn hear(&mut self, block: &[f32]) -> Result<(), String> {
        let hears = self.sound && !self.over();
        match self.sink {
            Sink::Video { encoder, .. } if hears => {
                encoder.write_audio(block).map_err(|e| e.to_string())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn over(&self) -> bool {
        self.cut.is_some() || self.failed.is_some()
    }

    pub(super) fn full(&mut self, written: usize) -> bool {
        if !self.over() && written.is_multiple_of(16) {
            let over = |limit| std::fs::metadata(self.path).is_ok_and(|m| m.len() > limit);
            *self.cut = self.limit.is_some_and(over).then_some(written);
        }
        self.over()
    }
}

pub(super) fn fail(
    writers: &mut [Writing<'_>],
    at: usize,
    why: String,
    (written, total): (usize, usize),
) -> Result<(), String> {
    let needs = |w: &Writing<'_>| {
        w.sink.bytes(w.path) as f64 * total.saturating_sub(written) as f64 / written.max(1) as f64
    };
    let others = writers.iter().enumerate();
    let least = others
        .filter(|(n, w)| *n != at && !w.over())
        .map(|(_, w)| needs(w))
        .reduce(f64::min);
    let Some(file) = writers.get_mut(at) else {
        return Err(why);
    };
    #[cfg(test)]
    if (tests::STOPPED.lock()).is_ok_and(|at| at.iter().any(|dir| file.path.starts_with(dir))) {
        return Err(why);
    }
    if let Some(least) = least.filter(|_| cause::no_room(&why)) {
        if least > file.sink.bytes(file.path) as f64 {
            return Err(why);
        }
        file.sink.discard(file.path);
    }
    *file.failed = Some(why);
    Ok(())
}

pub(super) fn finish(outs: &mut [Out], whole: bool) -> Result<(), String> {
    let mut left = outs.iter().filter(|out| out.failed.is_none()).count();
    for out in outs.iter_mut().filter(|out| out.failed.is_none()) {
        let fed = if whole {
            out.subtitles.feed(&mut out.sink, f64::INFINITY)
        } else {
            Ok(())
        };
        let Err(why) = fed.and_then(|()| out.sink.finish()) else {
            continue;
        };
        left -= 1;
        if left > 0 && cause::no_room(&why) {
            out.sink.discard(&out.path);
        }
        out.failed = Some(why);
    }
    if left > 0 {
        return Ok(());
    }
    let failed = |out: &Out| Some((out.path.clone(), Err(out.failed.clone()?)));
    verdict(&outs.iter().filter_map(failed).collect::<Vec<File>>())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(super) mod tests;
