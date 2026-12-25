use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use lumit_audio::mix::{GainEnvelope, PlacedAudio};
use lumit_media::audio::AudioBuffer;

use super::bake::gain_bake;
use super::jobs::{retimed_reach, AudioJob, BusRetime};
use super::mixdown::read_retimed;

type SoundOf<'a> = dyn Fn(&AudioJob) -> Option<Arc<AudioBuffer>> + 'a;

pub(crate) struct Piece {
    start_frame: i64,
    buffer: Arc<AudioBuffer>,
    head: usize,
    len: usize,
    gain: [f32; 2],
    envelope: Option<GainEnvelope>,
}

impl Piece {
    pub(crate) fn placed(&self, from: i64) -> PlacedAudio<'_> {
        PlacedAudio {
            start_frame: self.start_frame - from,
            samples: &self.buffer.samples[self.head * 2..(self.head + self.len) * 2],
            gain: self.gain,
            envelope: self.envelope.clone(),
        }
    }
}

pub(crate) fn pieces(
    jobs: &[&AudioJob],
    first: i64,
    last: i64,
    rate: u32,
    sound: &SoundOf<'_>,
) -> Vec<Piece> {
    pieces_at(jobs, 0, first, last, rate, sound)
}

fn bus_of(job: &AudioJob, depth: usize) -> Option<(usize, &Arc<BusRetime>)> {
    let mut carriers = job.carriers.iter().enumerate().skip(depth);
    carriers.find_map(|(at, c)| Some((at, c.retime.as_ref()?)))
}

fn pieces_at(
    jobs: &[&AudioJob],
    depth: usize,
    first: i64,
    last: i64,
    rate: u32,
    sound: &SoundOf<'_>,
) -> Vec<Piece> {
    let r = f64::from(rate);
    let mut out = Vec::new();
    let mut summed: Vec<*const BusRetime> = Vec::new();
    for job in jobs {
        let Some((at, bus)) = bus_of(job, depth) else {
            out.extend(own(job, depth, first, last, rate, sound));
            continue;
        };
        let mark = Arc::as_ptr(bus);
        if summed.contains(&mark) {
            continue;
        }
        summed.push(mark);
        let span = (
            bus.span.0.max(first as f64 / r),
            bus.span.1.min(last as f64 / r),
        );
        if span.1 <= span.0 {
            continue;
        }
        let Some((lo, _)) = retimed_reach(&bus.retime, span) else {
            continue;
        };
        let group: Vec<&AudioJob> = jobs
            .iter()
            .copied()
            .filter(|j| bus_of(j, depth).is_some_and(|(_, b)| Arc::as_ptr(b) == mark))
            .collect();
        let base = ((bus.zero_s + lo) * r).floor() as i64;
        let ends = group
            .iter()
            .map(|j| bus_of(j, at + 1).map_or(j.out_s, |(_, inner)| inner.span.1))
            .fold(0.0, f64::max);
        let total = usize::try_from((ends * r).ceil() as i64 - base).unwrap_or(0);
        let read = |from: usize, len: usize| {
            let from = base + from as i64;
            let inner = pieces_at(&group, at + 1, from, from + len as i64, rate, sound);
            let placed: Vec<_> = inner.iter().map(|p| p.placed(from)).collect();
            lumit_audio::mix::sum_stereo(&placed, len)
        };
        let zero = bus.zero_s * r - base as f64;
        let Some((start_frame, samples)) = read_retimed(
            &bus.retime,
            span,
            zero,
            rate,
            || total,
            read,
            &AtomicBool::new(false),
        ) else {
            continue;
        };
        let len = samples.len() / 2;
        let carriers = job.carriers.get(depth..=at).unwrap_or_default();
        let (gain, envelope) = gain_bake(None, carriers, start_frame, len, rate);
        out.push(Piece {
            start_frame,
            buffer: Arc::new(AudioBuffer { rate, samples }),
            head: 0,
            len,
            gain,
            envelope,
        });
    }
    out
}

fn plays_in(job: &AudioJob, first: i64, last: i64, rate: u32) -> bool {
    let r = f64::from(rate);
    let clear = job.out_s * r + 1.0 < first as f64 || job.in_s * r - 1.0 > last as f64;
    !clear
}

fn own(
    job: &AudioJob,
    depth: usize,
    first: i64,
    last: i64,
    rate: u32,
    sound: &SoundOf<'_>,
) -> Option<Piece> {
    if !plays_in(job, first, last, rate) {
        return None;
    }
    let file = sound(job)?;
    let (start_frame, len, buffer, head) = match &job.retime {
        None => {
            let (start, src_start, len) = lumit_audio::mix::place_on_timeline(
                job.in_s,
                job.out_s,
                job.offset_s,
                file.frames(),
                rate,
            )?;
            let from = start.max(first);
            let to = (start + len as i64).min(last);
            if to <= from {
                return None;
            }
            let head = src_start + (from - start) as usize;
            (from, (to - from) as usize, file, head)
        }
        Some(retimed) => {
            let r = f64::from(rate);
            let from = first.max((job.in_s * r).round() as i64);
            let to = last.min((job.out_s * r).round() as i64);
            let (start_frame, samples) = read_retimed(
                retimed,
                (from as f64 / r, to as f64 / r),
                0.0,
                rate,
                || file.frames(),
                |at, n| file.samples[at * 2..(at + n) * 2].to_vec(),
                &AtomicBool::new(false),
            )?;
            let len = samples.len() / 2;
            (start_frame, len, Arc::new(AudioBuffer { rate, samples }), 0)
        }
    };
    let carriers = job.carriers.get(depth..).unwrap_or_default();
    let (gain, envelope) = gain_bake(Some(job), carriers, start_frame, len, rate);
    Some(Piece {
        start_frame,
        buffer,
        head,
        len,
        gain,
        envelope,
    })
}
