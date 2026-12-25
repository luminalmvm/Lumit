use lumit_audio::plan::PlacedClip;
use lumit_audio::stream::Source;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

use super::analysis::{ClipAnalyses, ClipAnalysisWork};
use super::bake::{job_bake, volume_bake};
use super::graph::GraphError;
use super::jobs::{AudioChain, AudioJob, Retimed};
use super::mixdown::{buses, dry_run, place};
use super::rack_stream::{sounds, ClipProcessing, NodeRack};
use super::stage::{in_a_bus, RunOf};

/// What the racks made of each job the last time a plan was built, so the next
/// build runs only the racks an edit changed.
///
/// # In plain terms
///
/// A bake depends only on the stretch of file it was given, where that sits
/// on the timeline, and the racks themselves. A rack that needs its whole
/// input is kept the same way, by what it heard. Streaming inserts keep the
/// original source and use the rack thread during playback.
///
/// Holds what the last plan held and no more: a build takes what it can use
/// and leaves behind only what it used. A build that is stopped leaves it as
/// it was.
#[derive(Default)]
pub struct RackBakes {
    held: Vec<(BakeKey, Baked)>,
    pub(super) whole: Vec<(WholeKey, Baked)>,
    /// Whatever else the racks' answers depend on that the keys cannot see:
    /// the caller's own stamp, and a changed one empties the lot.
    pub(super) stamp: u64,
    pub(super) analyses: ClipAnalyses,
    pub(super) defer_analysis: bool,
    pub(super) preview: Option<Arc<super::rack_preview::RackPreview>>,
    pub soon: Option<i64>,
    pub stand_ins: bool,
    pub(super) faders: Vec<(super::graph::FaderKey, lumit_audio::plan::Fader, u64)>,
    pub(super) fader_build: u64,
}

const STAND_IN_S: f64 = 2.0;

fn stand_in(job: &AudioJob, soon: i64, rate: u32) -> Option<AudioJob> {
    let r = f64::from(rate);
    let latest = (job.out_s - STAND_IN_S).max(job.in_s);
    let from = (soon as f64 / r - 0.1).clamp(job.in_s, latest);
    let to = (from + STAND_IN_S).min(job.out_s);
    (from > job.in_s || to < job.out_s).then(|| AudioJob {
        in_s: from,
        out_s: to,
        ..job.clone()
    })
}

fn bake_of(
    source: &Arc<Source>,
    job: &AudioJob,
    rate: u32,
    offline: bool,
    cancel: &AtomicBool,
) -> Baked {
    dry_run(source, job, rate, offline, cancel).and_then(|(at, dry)| {
        let (samples, latency) = job_bake(job, &dry, at, rate, offline, cancel)
            .or_else(|| job.retime.is_some().then_some((dry, 0)))?;
        Some((
            Source::whole(Arc::new(lumit_media::audio::AudioBuffer { rate, samples })),
            latency,
        ))
    })
}

/// What a job's racks came to: the processed sound and the latency it is
/// placed early by, or `None` where neither rack opened anything as audio.
pub(super) type Baked = Option<(Arc<Source>, u32)>;

#[derive(PartialEq)]
struct BakeKey {
    item: Uuid,
    /// Which file and streams went through the racks: two rows split from
    /// one recording share an item, a span and a rack, and differ in this
    /// alone.
    sound: lumit_media::audio::SoundSource,
    rate: u32,
    start_frame: i64,
    src_start: usize,
    len: usize,
    retimed_to: Option<i64>,
    clip_chain: Option<Arc<AudioChain>>,
    chain: Option<Arc<AudioChain>>,
    retime: Option<Arc<Retimed>>,
}

#[derive(PartialEq)]
pub(super) struct WholeKey {
    pub chain: Arc<AudioChain>,
    pub rate: u32,
    pub start_frame: i64,
    pub heard: [u8; 32],
}

pub(super) struct PlacedAudio {
    pub clips: Vec<PlacedClip>,
    pub racks: Vec<(usize, NodeRack)>,
}

impl RackBakes {
    pub fn set_preview(&mut self, preview: Arc<super::rack_preview::RackPreview>) {
        self.preview = Some(preview);
    }
    pub fn defer_clip_analysis(&mut self, defer: bool) {
        self.defer_analysis = defer;
    }

    #[cfg(test)]
    pub fn clip_analysis_pending(&self) -> bool {
        self.analyses.pending()
    }

    pub fn clear_clip_analysis(&mut self) {
        self.analyses = ClipAnalyses::default();
    }

    pub fn take_clip_analysis(&mut self) -> ClipAnalysisWork {
        self.analyses.take_work()
    }

    /// Forget every bake unless `stamp` is the one they were made under. The
    /// caller folds in what a rack's sound depends on beyond the job itself,
    /// which today is the list of plugins switched off for now.
    pub fn stamped(&mut self, stamp: u64) {
        if self.stamp != stamp {
            self.held.clear();
            self.whole.clear();
            self.clear_clip_analysis();
            self.stamp = stamp;
        }
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        self.held
            .iter()
            .map(|(_, baked)| baked)
            .chain(self.whole.iter().map(|(_, baked)| baked))
            .filter_map(Option::as_ref)
            .map(|(source, _)| source.frames().unwrap_or(0) * 2 * std::mem::size_of::<f32>())
            .sum()
    }
}

/// Place the jobs as clips, each on the node `node_of` names for its strip
/// ([`AudioJob::layer`]).
///
/// The same placement, racks, bus stage and gain bake whether the plan is
/// played or exported. A job with no rack on it reads nothing here: it names
/// its source and the stretch it plays, and the blocks are decoded as the
/// mix nears them. Offline every file's exact length is found and racks run
/// their slower path. A job whose source `source_of` does not know, or knows
/// at another rate, contributes nothing.
///
/// `cancel` stops it between jobs and between rack blocks; the bakes are then
/// left as they were.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_clips(
    jobs: &[AudioJob],
    comp: Uuid,
    source_of: &dyn Fn(&AudioJob) -> Option<Arc<Source>>,
    node_of: &dyn Fn(Uuid) -> u16,
    rate: u32,
    offline: bool,
    bakes: &mut RackBakes,
    cancel: &AtomicBool,
) -> Result<PlacedAudio, GraphError> {
    let stopped = || cancel.load(Ordering::Relaxed);
    let sourced = super::nested::sources(jobs, source_of, rate, offline, bakes, cancel)?;
    let mut kept: Vec<(BakeKey, Baked)> = Vec::new();
    let give_back = |bakes: &mut RackBakes, kept: Vec<(BakeKey, Baked)>| {
        bakes.held.extend(kept);
        Err(GraphError::Cancelled)
    };
    let mut clips = Vec::with_capacity(sourced.len());
    let mut racks = Vec::new();
    bakes.analyses.begin();
    let staged = buses(&sourced, rate, offline, cancel);
    if stopped() {
        return Err(GraphError::Cancelled);
    }
    let mut staged = staged.into_iter().peekable();
    for (index, (source, job)) in sourced.iter().enumerate() {
        if stopped() {
            return give_back(bakes, kept);
        }
        if in_a_bus(job) {
            // The bus stage: everything arriving through a nested comp's
            // rack or retime was summed and run through it, and comes back as
            // one run of its own on the strip it arrives on (docs/09 §3.1).
            if let Some((_, run)) = staged.next_if(|(at, _)| *at == index) {
                if let RunOf::Bus(samples) = run.of {
                    let frames = samples.len() / 2;
                    clips.push(PlacedClip {
                        source: Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
                            rate,
                            samples,
                        })),
                        start_frame: run.start_frame,
                        src_start: 0,
                        len: frames,
                        gain: run.gain,
                        envelope: run.envelope.map(Arc::new),
                        node: node_of(run.layer),
                        silent: false,
                    });
                }
            }
            continue;
        }
        let streamed = job
            .clip_chain
            .as_ref()
            .filter(|chain| job.chain.is_none() && chain.comp == comp && sounds(&chain.effects))
            .and_then(|chain| {
                let rack = NodeRack::new(Arc::clone(chain), bakes.stamp)
                    .with_preview(bakes.preview.clone());
                let processing = rack.clip_processing(rate, offline, job.retime.is_none());
                (!matches!(processing, ClipProcessing::Bake)).then_some((rack, processing))
            });
        let dry;
        let skip_clip_bake = streamed.is_some()
            || job
                .clip_chain
                .as_ref()
                .is_some_and(|chain| !sounds(&chain.effects));
        let job = if skip_clip_bake {
            dry = AudioJob {
                clip_chain: None,
                ..(*job).clone()
            };
            &dry
        } else {
            job
        };
        // A retimed job is worked out ahead like a racked one, since the
        // file can't be read straight off at its speed.
        let racked = job.chain.is_some() || job.clip_chain.is_some() || job.retime.is_some();
        let placed = |job: &AudioJob| {
            if job.retime.is_some() {
                Some(((job.in_s * f64::from(rate)).round() as i64, 0, 0))
            } else {
                place(source, job, rate, racked || offline)
            }
        };
        let Some((start_frame, src_start, len)) = placed(job) else {
            continue;
        };
        let mut start = start_frame;
        // The clip's insert chain (and a strip's own where it has no node of
        // its own), ahead of the gains. The processed span **replaces** the
        // file in the plan, so the mix plays finished sound and never waits
        // on a plugin; a job whose stacks open nothing keeps its file and
        // reads it in blocks like any other.
        let baked: Baked = if racked {
            let key = BakeKey {
                item: job.item,
                sound: job.sound.clone(),
                rate,
                start_frame,
                src_start,
                len,
                retimed_to: (job.retime.as_ref())
                    .map(|_| (job.out_s * f64::from(rate)).round() as i64),
                clip_chain: job.clip_chain.clone(),
                chain: job.chain.clone(),
                retime: job.retime.clone(),
            };
            let held = bakes.held.iter().position(|(k, _)| *k == key);
            let near = held
                .is_none()
                .then_some(bakes.soon)
                .flatten()
                .and_then(|soon| stand_in(job, soon, rate));
            let baked = match (held, &near) {
                (Some(at), _) => bakes.held.swap_remove(at).1,
                (None, Some(near)) => bake_of(source, near, rate, offline, cancel),
                (None, None) => bake_of(source, job, rate, offline, cancel),
            };
            if stopped() {
                return give_back(bakes, kept);
            }
            match &near {
                Some(near) => {
                    bakes.stand_ins = true;
                    if baked.is_some() {
                        start = placed(near).map_or(start_frame, |p| p.0);
                    }
                }
                None => kept.push((key, baked.clone())),
            }
            baked
        } else {
            None
        };
        let start_frame = start;
        let (source, start_frame, src_start, len) = match baked {
            // Placed the chain's summed latency earlier, so the wet lands
            // where the dry did, and as long as the run came back, so a tail
            // rings on past the out point.
            Some((wet, latency)) => {
                let frames = wet.frames().unwrap_or(0);
                (wet, start_frame - i64::from(latency), 0, frames)
            }
            None => (Arc::clone(source), start_frame, src_start, len),
        };
        let (gain, envelope) = volume_bake(job, start_frame, len, rate);
        if let Some((mut rack, processing)) = streamed {
            if let ClipProcessing::Prepare(id, processor) = processing {
                let stamp = bakes.stamp ^ crate::voice::stamp();
                let analysis = bakes
                    .analyses
                    .need(id, processor, &source, src_start, len, stamp, offline);
                rack = rack.with_analysis(id, start_frame, analysis);
            }
            racks.push((clips.len(), rack));
        }
        clips.push(PlacedClip {
            source,
            start_frame,
            src_start,
            len,
            gain,
            envelope: envelope.map(Arc::new),
            node: node_of(job.layer),
            silent: false,
        });
    }
    bakes.held = kept;
    Ok(PlacedAudio { clips, racks })
}
