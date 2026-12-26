use super::*;
use lumit_media::index::FrameIndex;

impl Decoder {
    pub(super) fn open(
        device: &MediaDevice,
        budget: &Arc<DecoderBudget>,
        source: &MediaSource,
        index: FrameIndex,
    ) -> Option<Box<Self>> {
        let video = VulkanVideoDecoder::open(source, index, &device.reference()).ok()?;
        let held = if budget.ledger.exports() {
            None
        } else {
            Some(
                budget
                    .ledger
                    .try_reserve(lumit_budget::Tier::Vram, video.card_bytes())?,
            )
        };
        budget.count.fetch_add(1, Ordering::Relaxed);
        Some(Box::new(Self {
            video,
            budget: budget.clone(),
            _held: held,
        }))
    }
}

impl Stream {
    pub(super) fn open(
        device: &MediaDevice,
        budget: &Arc<DecoderBudget>,
        source: &MediaSource,
        index: FrameIndex,
    ) -> Self {
        Self {
            source: source.clone(),
            decoder: Decoder::open(device, budget, source, index).map(reverse::Reader::Ready),
            last: None,
            backwards: None,
            surface_bytes: 0,
        }
    }
}

impl VideoSources {
    pub(super) fn open_together(&mut self, jobs: &[(&CompJob, usize)]) {
        let Some(device) = &self.device else { return };
        let mut seen = HashSet::new();
        let cold: Vec<_> = jobs
            .iter()
            .filter_map(|&(job, instance)| {
                let reader = (job.layer, instance, false);
                if single_frame(job).is_some_and(|key| !seen.insert(key))
                    || self.active.contains_key(&reader)
                    || self.idle.iter().any(|(_, s)| s.source == job.source)
                    || self
                        .ahead
                        .as_ref()
                        .is_some_and(|a| a.covers(reader, &job.source))
                    || temporal::reads_window(job)
                {
                    return None;
                }
                Some((reader, &job.source, job.source_frame))
            })
            .take(PARALLEL_OPENS)
            .collect();
        if cold.len() < 2 {
            return;
        }
        let cache = crate::media_index::cache_dir();
        let budget = &self.open;
        let last = cold.len() - 1;
        std::thread::scope(|scope| {
            let mut opening = Vec::new();
            for (i, (key, source, frame)) in cold.into_iter().rev().enumerate() {
                if crate::cancel::requested() {
                    break;
                }
                let Ok(index) = crate::media_index::load_until(
                    source,
                    cache.as_deref(),
                    crate::cancel::requested,
                ) else {
                    continue;
                };
                crate::profile::viewer::mark("reader_open", frame as u64, 0, 0);
                if i == last {
                    self.active
                        .insert(key, Stream::open(device, budget, source, index));
                } else if let Ok(task) = std::thread::Builder::new()
                    .name("lumit-video-open".into())
                    .spawn_scoped(scope, move || Stream::open(device, budget, source, index))
                {
                    opening.push((key, task));
                }
            }
            for (key, task) in opening {
                if let Ok(stream) = task.join() {
                    self.active.insert(key, stream);
                }
            }
        });
    }
}
