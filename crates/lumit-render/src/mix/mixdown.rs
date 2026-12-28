use lumit_audio::plan::{Fader, MixPlan};
use lumit_audio::stream::Source;
use lumit_core::model::{Composition, Document};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::bake::job_bake;
use super::graph::build_graph;
use super::jobs::{AudioJob, Retimed};
use super::live::RackBakes;
use super::render::{each_step, render};
use super::stage::{bus_runs, in_a_bus, MixRun, PlacedJob};

/// **The comp's mix**, as an export writes it: the jobs built into the comp's
/// desk ([`build_graph`], offline) and played from frame 0 with every rack
/// run in order ([`render`]), so preview, beat detection and export cannot
/// disagree about what the comp sounds like.
///
/// `desk` false leaves the master's fader and limiter out (a plain clamp at
/// the ceiling stays): the mix before the desk, for beat detection, whose
/// onsets are relative and must not be lost because somebody pulled the
/// master down. `listen` is a layer asked for by name, heard whatever its
/// switches and any solo say ([`build_graph`]). `on_progress` is handed how
/// far through the run is, 0 to 1.
///
/// Each file is read through the pool the mixer plays from
/// ([`lumit_audio::stream`]) as the run reaches it; what is held whole is the
/// mix and any racked clip's baked sound.
#[allow(clippy::too_many_arguments)]
pub fn mixdown(
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: Vec<AudioJob>,
    rate: u32,
    duration_s: f64,
    desk: bool,
    listen: Option<uuid::Uuid>,
    on_progress: &mut dyn FnMut(f64),
) -> Vec<f32> {
    let pool = lumit_audio::stream::pool();
    let source_of = |job: &AudioJob| Some(pool.source(&job.sound, rate));
    plan_of(doc, comp, jobs, &source_of, rate, duration_s, desk, listen)
        .map_or_else(Vec::new, |plan| render(plan, rate, desk, on_progress))
}

#[allow(clippy::too_many_arguments)]
pub fn mixdown_in_steps(
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: Vec<AudioJob>,
    rate: u32,
    duration_s: f64,
    desk: bool,
    listen: Option<uuid::Uuid>,
    on_step: &mut dyn FnMut(&[f32], f64),
) {
    let pool = lumit_audio::stream::pool();
    let source_of = |job: &AudioJob| Some(pool.source(&job.sound, rate));
    let Some(plan) = plan_of(doc, comp, jobs, &source_of, rate, duration_s, desk, listen) else {
        return;
    };
    let total = plan.total_frames as f64;
    each_step(plan, rate, desk, &mut |at, step| {
        on_step(step, (at + step.len() / 2) as f64 / total);
        true
    });
}

pub fn mixdown_prepared(
    doc: &Arc<Document>,
    comp: &Composition,
    decoded: &[(Arc<lumit_media::audio::AudioBuffer>, AudioJob)],
    rate: u32,
    duration_s: f64,
) -> Vec<f32> {
    let jobs = decoded.iter().map(|(_, j)| j.clone()).collect();
    let source_of = |job: &AudioJob| {
        decoded
            .iter()
            .find(|(_, j)| j.item == job.item && j.sound == job.sound)
            .map(|(b, _)| Source::whole(Arc::clone(b)))
    };
    plan_of(doc, comp, jobs, &source_of, rate, duration_s, true, None)
        .map_or_else(Vec::new, |plan| render(plan, rate, true, &mut |_| {}))
}

#[allow(clippy::too_many_arguments)]
fn plan_of(
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: Vec<AudioJob>,
    source_of: &dyn Fn(&AudioJob) -> Option<Arc<Source>>,
    rate: u32,
    duration_s: f64,
    desk: bool,
    listen: Option<uuid::Uuid>,
) -> Option<Arc<MixPlan>> {
    let never = AtomicBool::new(false);
    let (mut plan, _) = build_graph(
        doc,
        comp,
        jobs,
        source_of,
        rate,
        duration_s,
        &mut RackBakes::default(),
        None,
        true,
        &never,
        listen,
    )
    .ok()?;
    if !desk {
        plan.master = Fader::default();
    }
    Some(Arc::new(plan))
}

/// Where a job lands: [`lumit_audio::mix::place_on_timeline`] over its
/// source. `wait` finds a file's exact length first, which an export always
/// does and the live plan does for a job whose samples it is about to read;
/// without it a file whose length nobody has found yet is placed as if it
/// ran on, and reads as silence past its end, which mixes to the same sound.
pub(super) fn place(
    source: &Source,
    job: &AudioJob,
    rate: u32,
    wait: bool,
) -> Option<(i64, usize, usize)> {
    let frames = if wait {
        source.frames_exactly()
    } else {
        // Long enough that no clip is cut short by it, short enough that
        // adding to it cannot overflow.
        source.frames().unwrap_or(usize::MAX / 4)
    };
    lumit_audio::mix::place_on_timeline(job.in_s, job.out_s, job.offset_s, frames, rate)
}

/// What a job plays before its racks and its Volume: where it starts on the
/// timeline and the samples. A retimed job is read through its map, the rest
/// straight from the file.
pub(super) fn dry_run(
    source: &Arc<Source>,
    job: &AudioJob,
    rate: u32,
    exact: bool,
    cancel: &AtomicBool,
) -> Option<(i64, Vec<f32>)> {
    let Some(retimed) = &job.retime else {
        let (start_frame, src_start, len) = place(source, job, rate, true)?;
        let samples = read_until(source, src_start, len, exact, cancel)?;
        return Some((start_frame, samples));
    };
    read_retimed(
        retimed,
        (job.in_s, job.out_s),
        (job.in_s, job.out_s),
        0.0,
        rate,
        || source.frames_exactly(),
        |first, len| read_until(source, first, len, exact, cancel).unwrap_or_default(),
        cancel,
    )
}

fn read_until(
    source: &Arc<Source>,
    first: usize,
    len: usize,
    exact: bool,
    cancel: &AtomicBool,
) -> Option<Vec<f32>> {
    let step = (source.rate() as usize).max(1) * lumit_audio::stream::BLOCK_SECONDS;
    let mut out = Vec::with_capacity(len.min(1 << 24) * 2);
    let mut at = first;
    while at < first + len {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let n = (step - at % step).min(first + len - at);
        let got = source.read(at, n, exact);
        let short = got.len() < n * 2;
        out.extend_from_slice(&got);
        if short {
            break;
        }
        at += n;
    }
    Some(out)
}

/// Sound read through `retimed` over `span` of the mixed timeline: where it
/// starts and the samples. `whole` is everything the map is heard over, which
/// `span` may be a part of. Source second `s` is frame `s * rate + zero` of
/// what `read` reads, and `total` says how many frames that runs to.
#[allow(clippy::too_many_arguments)]
pub(super) fn read_retimed(
    retimed: &Retimed,
    span: (f64, f64),
    whole: (f64, f64),
    zero: f64,
    rate: u32,
    total: impl FnOnce() -> usize,
    read: impl FnOnce(usize, usize) -> Vec<f32>,
    cancel: &AtomicBool,
) -> Option<(i64, Vec<f32>)> {
    use lumit_audio::speed::{Grid, Reading};
    let r = f64::from(rate);
    let start_frame = (span.0 * r).round() as i64;
    let frames = usize::try_from((span.1 * r).round() as i64 - start_frame)
        .ok()
        .filter(|f| *f > 0)?;
    let grid = if retimed.pitch_follows_speed {
        Grid::tape(start_frame, frames)
    } else {
        Grid::keep_pitch(start_frame, frames, rate)
    };
    let ends = Ends::of(retimed, ((whole.0 * r).round(), (whole.1 * r).round()), r);
    let table: Vec<f64> = grid
        .stops()
        .map(|frame| ends.source_at(retimed, frame as f64, r) * r + zero)
        .collect();
    let (lo, hi) = table
        .iter()
        .filter(|p| p.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(*p), b.max(*p))
        });
    let pad = r / 10.0;
    let first = (lo - pad).floor().max(0.0);
    let first = if first.is_finite() { first as usize } else { 0 };
    let last = if hi.is_finite() {
        ((hi + pad).ceil().max(0.0) as usize).min(total())
    } else {
        0
    };
    let src = if last > first {
        read(first, last - first)
    } else {
        Vec::new()
    };
    let reading = Reading {
        src: &src,
        first,
        table: &table,
    };
    Some((start_frame, grid.play(reading, cancel)?))
}

/// The ends of the audible span, extended to include the map's keyframes.
/// Each holds the output frame, the source second it reads and how far that
/// moves a frame. The sound either side of an end leans on what comes just
/// past it, so a map that stops there carries on at the speed it had.
struct Ends([(f64, f64, f64); 2]);

impl Ends {
    fn of(retimed: &Retimed, (mut from, mut to): (f64, f64), r: f64) -> Self {
        if let lumit_core::anim::Animation::Keyframed(keys) = &retimed.map.animation {
            let frame = |key: &lumit_core::anim::Keyframe| {
                ((key.time.to_f64() + retimed.origin_s) * r).round()
            };
            from = keys.first().map_or(from, |key| from.min(frame(key)));
            to = keys.last().map_or(to, |key| to.max(frame(key)));
        }
        let step = (lumit_audio::speed::STEP as f64).min((to - from) / 2.0);
        let end = |frame: f64, step: f64| {
            let here = retimed.source_at(frame / r);
            let speed = (retimed.source_at((frame + step) / r) - here) / step;
            (frame, here, speed)
        };
        Self([end(from, step), end(to, -step)])
    }

    fn source_at(&self, retimed: &Retimed, frame: f64, r: f64) -> f64 {
        let s = retimed.source_at(frame / r);
        let [from, to] = self.0;
        let (at, here, speed) = if frame < from.0 {
            from
        } else if frame > to.0 {
            to
        } else {
            return match retimed.held {
                Some((lo, hi)) if s < lo || s > hi => f64::NAN,
                _ => s,
            };
        };
        if (s - here).abs() <= speed.abs() + 1e-9 {
            here + (frame - at) * speed
        } else {
            s
        }
    }
}

/// **The buses of a mix**, each with the index of the job it stands in line
/// at: every job arriving through a Precomp layer that carries a rack, read,
/// run through its own racks, summed and run through the layer's
/// ([`bus_runs`]). These are the jobs that have to be in memory together,
/// because a rack hears a sum.
pub(super) fn buses(
    sourced: &[(Arc<Source>, &AudioJob)],
    rate: u32,
    offline: bool,
    cancel: &AtomicBool,
) -> Vec<(usize, MixRun)> {
    struct Member<'a> {
        index: usize,
        job: &'a AudioJob,
        start_frame: i64,
        samples: Vec<f32>,
    }
    let members: Vec<Member<'_>> = sourced
        .iter()
        .enumerate()
        .filter(|(_, (_, job))| in_a_bus(job))
        .take_while(|_| !cancel.load(std::sync::atomic::Ordering::Relaxed))
        .filter_map(|(index, (source, job))| {
            let (start_frame, dry) = dry_run(source, job, rate, offline, cancel)?;
            Some(
                match job_bake(job, &dry, start_frame, rate, offline, cancel) {
                    Some((wet, latency)) => Member {
                        index,
                        job,
                        start_frame: start_frame - i64::from(latency),
                        samples: wet,
                    },
                    None => Member {
                        index,
                        job,
                        start_frame,
                        samples: dry,
                    },
                },
            )
        })
        .collect();
    if members.is_empty() {
        return Vec::new();
    }
    let staged: Vec<PlacedJob<'_>> = members
        .iter()
        .map(|m| PlacedJob {
            job: m.job,
            start_frame: m.start_frame,
            samples: &m.samples,
        })
        .collect();
    bus_runs(&staged, rate, offline, cancel)
        .into_iter()
        .map(|run| (members[run.first].index, run))
        .collect()
}

/// How many audio samples (per channel) belong before the end of video
/// frame `frame_count` — the A/V interleaving rule. Cumulative rounding, so
/// the running total never drifts from `frames / fps × rate`.
pub fn audio_samples_through(frame_count: usize, fps: f64, rate: u32) -> usize {
    if fps <= 0.0 {
        return 0;
    }
    ((frame_count as f64 / fps) * f64::from(rate)).round() as usize
}
