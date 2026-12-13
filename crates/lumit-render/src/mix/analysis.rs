use lumit_audio::stream::Source;
use lumit_core::fx::audio_chain::{AudioAnalysis, AudioProcessor};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct AnalysisResult {
    result: OnceLock<Option<AudioAnalysis>>,
    retired: AtomicBool,
}

impl AnalysisResult {
    pub(super) fn get(&self) -> Option<&Option<AudioAnalysis>> {
        self.result.get()
    }
}

pub(super) type ResultSlot = Arc<AnalysisResult>;

#[derive(Clone)]
struct Kept {
    source: Arc<Source>,
    first: usize,
    frames: usize,
    stamp: u64,
    exact: bool,
    result: ResultSlot,
}

impl Kept {
    fn retire(&self) {
        self.result.retired.store(true, Ordering::Relaxed);
    }
}

struct Read {
    effect: Arc<dyn AudioProcessor>,
    source: Arc<Source>,
    first: usize,
    frames: usize,
    exact: bool,
    result: ResultSlot,
}

#[derive(Default)]
pub(super) struct ClipAnalyses {
    kept: BTreeMap<Uuid, Kept>,
    requested: BTreeMap<Uuid, Kept>,
    waiting: Vec<Read>,
}

#[derive(Default)]
pub struct ClipAnalysisWork(Vec<Read>);

impl ClipAnalyses {
    #[cfg(test)]
    pub(super) fn pending(&self) -> bool {
        self.kept.values().any(|entry| entry.result.get().is_none())
    }

    pub(super) fn begin(&mut self) {
        self.requested.clear();
        self.waiting.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn need(
        &mut self,
        id: Uuid,
        effect: Arc<dyn AudioProcessor>,
        source: &Arc<Source>,
        first: usize,
        frames: usize,
        stamp: u64,
        exact: bool,
    ) -> ResultSlot {
        if let Some(request) = self.requested.get(&id) {
            return Arc::clone(&request.result);
        }
        let kept = self
            .kept
            .get(&id)
            .filter(|kept| {
                Arc::ptr_eq(&kept.source, source)
                    && (kept.first, kept.frames, kept.stamp, kept.exact)
                        == (first, frames, stamp, exact)
            })
            .cloned()
            .unwrap_or_else(|| Kept {
                source: Arc::clone(source),
                first,
                frames,
                stamp,
                exact,
                result: Arc::default(),
            });
        let result = Arc::clone(&kept.result);
        self.requested.insert(id, kept);
        if result.get().is_none() {
            self.waiting.push(Read {
                effect,
                source: Arc::clone(source),
                first,
                frames,
                exact,
                result: Arc::clone(&result),
            });
        }
        result
    }

    pub(super) fn finish(&mut self) {
        let requested = std::mem::take(&mut self.requested);
        for (id, kept) in &self.kept {
            if requested
                .get(id)
                .is_none_or(|next| !Arc::ptr_eq(&next.result, &kept.result))
            {
                kept.retire();
            }
        }
        self.kept = requested;
    }

    pub(super) fn take_work(&mut self) -> ClipAnalysisWork {
        ClipAnalysisWork(std::mem::take(&mut self.waiting))
    }
}

impl Drop for ClipAnalyses {
    fn drop(&mut self) {
        for kept in self.kept.values() {
            kept.retire();
        }
    }
}

impl ClipAnalysisWork {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn run(self, stop: Option<&AtomicBool>) {
        'clips: for read in self.0 {
            let cancel = stop.unwrap_or(&read.result.retired);
            if read.result.get().is_some() || read.result.retired.load(Ordering::Relaxed) {
                continue;
            }
            let mut input = Vec::new();
            let step = (read.source.rate() as usize).max(1);
            for offset in (0..read.frames).step_by(step) {
                if cancel.load(Ordering::Relaxed) {
                    if stop.is_some() {
                        return;
                    }
                    continue 'clips;
                }
                let frames = step.min(read.frames - offset);
                let at = read.first.saturating_add(offset);
                let mut span = read.source.read(at, frames, read.exact);
                if read
                    .source
                    .frames()
                    .is_some_and(|total| span.len() / 2 < frames.min(total.saturating_sub(at)))
                {
                    input.clear();
                    break;
                }
                for sample in &mut span {
                    if !sample.is_finite() {
                        *sample = 0.0;
                    }
                }
                let short = span.len() / 2 < frames;
                input.append(&mut span);
                if short {
                    break;
                }
            }
            let result = if input.is_empty() {
                None
            } else {
                read.effect.prepared_analysis(&input, cancel)
            };
            if cancel.load(Ordering::Relaxed) {
                if stop.is_some() {
                    return;
                }
                continue;
            }
            let _ = read.result.result.set(result);
        }
    }
}
