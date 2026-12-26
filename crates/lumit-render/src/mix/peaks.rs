use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, RwLock};

use lumit_audio::plan::MixPlan;

use super::render::Render;

mod resume;
#[cfg(test)]
mod tails;

const BLOCK_FRAMES: usize = 1024;
const BLOCK_BYTES: usize = BLOCK_FRAMES * 2 * size_of::<f32>();
const BATCH_BLOCKS: usize = 32;
/// What an index past [`MixPeaks::room`] keeps of a block in place of its
/// samples: a summary of every so many frames.
const COARSE_FRAMES: usize = 64;
const COARSE_BYTES: usize = BLOCK_FRAMES / COARSE_FRAMES * size_of::<Coarse>();
const ROOM_BYTES: u64 = 2 << 30;

type Coarse = [f32; 3];

#[derive(Clone, Copy)]
struct Summary {
    low: f32,
    high: f32,
    energy: f64,
}

impl Default for Summary {
    fn default() -> Self {
        Self {
            low: f32::INFINITY,
            high: f32::NEG_INFINITY,
            energy: 0.0,
        }
    }
}

impl Summary {
    fn add(&mut self, other: Self) {
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
        self.energy += other.energy;
    }

    fn sample(&mut self, left: f32, right: f32) {
        self.low = self.low.min(left.min(right));
        self.high = self.high.max(left.max(right));
        let (left, right) = (f64::from(left), f64::from(right));
        self.energy += (left * left + right * right) * 0.5;
    }
}

#[derive(Clone, Copy)]
struct Block {
    offset: u64,
    bytes: usize,
    coarse: bool,
}

#[derive(Default)]
struct Peaks {
    frames: usize,
    blocks: Vec<Block>,
    ranges: Vec<Vec<Summary>>,
}

impl Peaks {
    fn append(&mut self, batch: Vec<(Block, Summary)>, frames: usize) {
        for (block, summary) in batch {
            self.blocks.push(block);
            let mut level = 0;
            let mut summary = summary;
            loop {
                if self.ranges.len() == level {
                    self.ranges.push(Vec::new());
                }
                let row = &mut self.ranges[level];
                row.push(summary);
                if row.len() % 2 == 1 {
                    break;
                }
                summary.add(row[row.len() - 2]);
                level += 1;
            }
        }
        self.frames = frames;
    }

    fn whole_blocks(&self, mut first: usize, last: usize) -> Summary {
        let mut summary = Summary::default();
        while first < last {
            let room = (last - first).ilog2();
            let level = room.min(first.trailing_zeros());
            summary.add(self.ranges[level as usize][first >> level]);
            first += 1 << level;
        }
        summary
    }
}

struct Signal {
    spool: Mutex<(File, u64)>,
    peaks: RwLock<Peaks>,
}

impl Signal {
    fn new() -> io::Result<Self> {
        Ok(Self {
            spool: Mutex::new((tempfile::tempfile()?, 0)),
            peaks: RwLock::new(Peaks::default()),
        })
    }

    fn read(
        &self,
        start: f64,
        end: f64,
        buckets: usize,
        rate: u32,
        total: usize,
    ) -> io::Result<Vec<f32>> {
        let rate = f64::from(rate);
        let width = (end - start) / buckets as f64;
        let edge = |i: usize| {
            let frame = (start + i as f64 * width) * rate;
            let frame = if (frame - frame.round()).abs() < 1e-6 {
                frame.round()
            } else {
                frame.ceil()
            };
            frame.clamp(0.0, total as f64) as usize
        };
        let mut reads = SampleReads::new(&self.spool);
        let mut values = Vec::with_capacity(buckets * 3);
        for i in 0..buckets {
            let (from, to) = if width * rate < 1. - 1e-6 {
                let position = (start + i as f64 * width) * rate;
                let sample = (position + 1e-6).floor().clamp(0., total as f64) as usize;
                (sample, sample.saturating_add(1).min(total))
            } else {
                (edge(i), edge(i + 1))
            };
            let parts = {
                let peaks = self
                    .peaks
                    .read()
                    .map_err(|_| io::Error::other("master peaks"))?;
                if to > peaks.frames {
                    break;
                }
                let first_full = from.div_ceil(BLOCK_FRAMES);
                let last_full = to / BLOCK_FRAMES;
                let prefix_end = to.min(first_full * BLOCK_FRAMES);
                let suffix_start = prefix_end.max(last_full * BLOCK_FRAMES);
                let partial =
                    |a: usize, b: usize| (a < b).then(|| (a, b, peaks.blocks[a / BLOCK_FRAMES]));
                (
                    peaks.whole_blocks(first_full, last_full),
                    partial(from, prefix_end),
                    partial(suffix_start, to),
                )
            };
            let (mut summary, prefix, suffix) = parts;
            for (a, b, block) in [prefix, suffix].into_iter().flatten() {
                summary.add(reads.range(a, b, block)?);
            }
            if to == from {
                values.extend([0.0; 3]);
            } else {
                let rms = (summary.energy / (to - from) as f64).sqrt() as f32;
                values.extend([summary.low, summary.high, rms]);
            }
        }
        Ok(values)
    }
}

struct SampleReads<'a> {
    file: &'a Mutex<(File, u64)>,
    packed: Vec<u8>,
    unpacked: Vec<u8>,
    loaded: Option<u64>,
}

impl<'a> SampleReads<'a> {
    fn new(file: &'a Mutex<(File, u64)>) -> Self {
        Self {
            file,
            packed: Vec::new(),
            unpacked: vec![0; BLOCK_BYTES],
            loaded: None,
        }
    }

    fn range(&mut self, first: usize, last: usize, block: Block) -> io::Result<Summary> {
        if block.bytes == 0 {
            return Ok(Summary {
                low: 0.,
                high: 0.,
                energy: 0.,
            });
        }
        if self.loaded != Some(block.offset) {
            self.loaded = None;
            self.packed.resize(block.bytes, 0);
            {
                let mut file = self
                    .file
                    .lock()
                    .map_err(|_| io::Error::other("master peak samples"))?;
                file.0.seek(SeekFrom::Start(block.offset))?;
                file.0.read_exact(&mut self.packed)?;
            }
            if block.coarse {
                self.unpacked[..block.bytes].copy_from_slice(&self.packed);
            } else {
                lz4_flex::block::decompress_into(&self.packed, &mut self.unpacked)
                    .map_err(io::Error::other)?;
            }
            self.loaded = Some(block.offset);
        }
        if block.coarse {
            return Ok(self.coarse(first % BLOCK_FRAMES, last - first));
        }
        let offset = first % BLOCK_FRAMES * 8;
        let len = (last - first) * 8;
        let mut summary = Summary::default();
        for pair in self.unpacked[offset..offset + len].chunks_exact(8) {
            let left = f32::from_ne_bytes([pair[0], pair[1], pair[2], pair[3]]);
            let right = f32::from_ne_bytes([pair[4], pair[5], pair[6], pair[7]]);
            summary.sample(left, right);
        }
        Ok(summary)
    }

    fn coarse(&self, first: usize, count: usize) -> Summary {
        let mut summary = Summary::default();
        let held = self.unpacked[..COARSE_BYTES].chunks_exact(size_of::<Coarse>());
        for (at, part) in held.enumerate() {
            let [low, high, energy]: Coarse = bytemuck::pod_read_unaligned(part);
            let from = (at * COARSE_FRAMES).max(first);
            let to = ((at + 1) * COARSE_FRAMES).min(first + count);
            if from < to {
                summary.add(Summary {
                    low,
                    high,
                    energy: f64::from(energy) * (to - from) as f64,
                });
            }
        }
        summary
    }
}

pub struct MixPeaks {
    master: Signal,
    buses: std::collections::BTreeMap<u16, Signal>,
    /// How many bytes of samples it keeps on disk before it keeps summaries.
    room: u64,
}

impl MixPeaks {
    pub fn new(buses: impl IntoIterator<Item = u16>) -> io::Result<Self> {
        Ok(Self {
            master: Signal::new()?,
            buses: buses
                .into_iter()
                .map(|n| Ok((n, Signal::new()?)))
                .collect::<io::Result<_>>()?,
            room: ROOM_BYTES,
        })
    }

    fn has_room(&self) -> bool {
        let kept = std::iter::once(&self.master)
            .chain(self.buses.values())
            .filter_map(|signal| signal.spool.lock().ok())
            .map(|spool| spool.1)
            .sum::<u64>();
        kept < self.room
    }

    pub fn read(
        &self,
        node: Option<u16>,
        start: f64,
        end: f64,
        buckets: usize,
        rate: u32,
        total: usize,
    ) -> io::Result<Vec<f32>> {
        if buckets == 0 || rate == 0 || !start.is_finite() || !end.is_finite() || end <= start {
            return Ok(Vec::new());
        }
        let signal = match node {
            Some(id) => self
                .buses
                .get(&id)
                .ok_or_else(|| io::Error::other("missing bus"))?,
            None => &self.master,
        };
        signal.read(start, end, buckets, rate, total)
    }

    pub fn writer(&self, plan: Arc<MixPlan>, rate: u32) -> MixPeaksWriter {
        let total = plan.total_frames;
        let mut snapshot = (*plan).clone();
        snapshot.live = Arc::default();
        let mut render = Render::new(Arc::new(snapshot), rate, true);
        for &node in self.buses.keys() {
            render.observe_input(node, BATCH_BLOCKS * BLOCK_FRAMES);
        }
        MixPeaksWriter {
            mixed: vec![0.0; BATCH_BLOCKS * BLOCK_FRAMES * 2],
            packed: vec![0; lz4_flex::block::get_maximum_output_size(BLOCK_BYTES)],
            frames: 0,
            total,
            render,
            history: Vec::new(),
            rate,
        }
    }
}
pub struct MixPeaksWriter {
    mixed: Vec<f32>,
    packed: Vec<u8>,
    pub frames: usize,
    total: usize,
    render: Render,
    rate: u32,
    history: Vec<(usize, lumit_audio::block::MixHistory)>,
}

impl MixPeaksWriter {
    pub fn step(&mut self, index: &MixPeaks, stop: usize) -> io::Result<()> {
        self.step_until(index, stop, &std::sync::atomic::AtomicBool::new(false))
    }

    pub fn step_until(
        &mut self,
        index: &MixPeaks,
        stop: usize,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> io::Result<()> {
        let goal = stop
            .div_ceil(BLOCK_FRAMES)
            .saturating_mul(BLOCK_FRAMES)
            .min(self.total);
        let len = goal
            .saturating_sub(self.frames)
            .min(BATCH_BLOCKS * BLOCK_FRAMES);
        if len == 0 {
            return Ok(());
        }
        let mixed = &mut self.mixed[..len * 2];
        if !self.render.fill_until(mixed, cancel) {
            return Ok(());
        }
        let end = self.frames + len;
        let whole = index.has_room();
        for (&node, index) in &index.buses {
            let input = self
                .render
                .input(node)
                .ok_or_else(|| io::Error::other("missing bus tap"))?;
            let samples = input
                .get(..mixed.len())
                .ok_or_else(|| io::Error::other("incomplete bus tap"))?;
            index.store(samples, &mut self.packed, end, whole)?;
            input.drain(..mixed.len());
        }
        index.master.store(mixed, &mut self.packed, end, whole)?;
        self.frames = end;
        self.checkpoint(index);
        Ok(())
    }
}

impl Signal {
    fn store(&self, mixed: &[f32], packed: &mut [u8], end: usize, whole: bool) -> io::Result<()> {
        let mut batch = Vec::with_capacity(mixed.len().div_ceil(BLOCK_FRAMES * 2));
        for block in mixed.chunks(BLOCK_FRAMES * 2) {
            let mut summary = Summary::default();
            for pair in block.chunks_exact(2) {
                summary.sample(pair[0], pair[1]);
            }
            let location = if summary.energy == 0.0 {
                Block {
                    bytes: 0,
                    offset: 0,
                    coarse: false,
                }
            } else {
                let bytes = if whole {
                    lz4_flex::block::compress_into(bytemuck::cast_slice(block), packed)
                        .map_err(io::Error::other)?
                } else {
                    packed[..COARSE_BYTES].fill(0);
                    let parts = block.chunks(COARSE_FRAMES * 2);
                    for (to, part) in packed.chunks_exact_mut(size_of::<Coarse>()).zip(parts) {
                        let mut summary = Summary::default();
                        for pair in part.chunks_exact(2) {
                            summary.sample(pair[0], pair[1]);
                        }
                        let mean = summary.energy / (part.len() / 2) as f64;
                        to.copy_from_slice(bytemuck::bytes_of::<Coarse>(&[
                            summary.low,
                            summary.high,
                            mean as f32,
                        ]));
                    }
                    COARSE_BYTES
                };
                let mut file = self
                    .spool
                    .lock()
                    .map_err(|_| io::Error::other("mix samples"))?;
                let offset = file.1;
                file.0.seek(SeekFrom::Start(offset))?;
                file.0.write_all(&packed[..bytes])?;
                file.1 += bytes as u64;
                Block {
                    offset,
                    bytes,
                    coarse: !whole,
                }
            };
            batch.push((location, summary));
        }
        self.peaks
            .write()
            .map_err(|_| io::Error::other("mix peaks"))?
            .append(batch, end);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumit_audio::plan::PlacedClip;
    use lumit_audio::stream::Source;
    use lumit_media::audio::AudioBuffer;

    #[test]
    fn plan_peaks_bucket_the_mixed_output() -> Result<(), Box<dyn std::error::Error>> {
        let rate = 48_000;
        let frames = rate as usize;
        let mut samples = vec![-0.25; 6];
        samples.extend(std::iter::repeat_n(0.5, frames));
        samples.extend(std::iter::repeat_n(0., frames));
        let plan = MixPlan::single(
            vec![PlacedClip {
                source: Source::whole(Arc::new(AudioBuffer { rate, samples })),
                start_frame: 0,
                src_start: 3,
                len: frames,
                gain: [1.; 2],
                envelope: None,
                node: 0,
                silent: false,
            }],
            frames,
        );
        let bin = MixPeaks::new([])?;
        let mut writer = bin.writer(Arc::new(plan), rate);
        while writer.frames < frames {
            writer.step(&bin, frames)?;
        }
        let peaks = bin.read(None, 0., 1., 2, rate, frames)?;
        assert_eq!(peaks.len(), 6);
        assert_eq!(&peaks[..3], &[0.5; 3]);
        assert_eq!(&peaks[3..], &[0.; 3]);
        assert_eq!(bin.read(None, 0., 1., 1, rate, frames)?[1], 0.5);
        assert!(bin.read(None, 1., 0.5, 4, rate, frames)?.is_empty());
        assert!(bin.read(None, 0., 1., 0, rate, frames)?.is_empty());
        Ok(())
    }

    #[test]
    fn master_peak_index_matches_the_processed_samples_at_every_bucket_size(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let rate = 48_000;
        let frames = BLOCK_FRAMES * 40 + 317;
        let wave = (0..frames)
            .flat_map(|at| {
                let left = (at as f32 * 0.091).sin() * 1.8;
                let right = (at as f32 * 0.031).cos() * 1.3;
                [left, right]
            })
            .collect();
        let plan = Arc::new(MixPlan::single(
            vec![PlacedClip {
                source: Source::whole(Arc::new(AudioBuffer {
                    rate,
                    samples: wave,
                })),
                start_frame: 0,
                src_start: 0,
                len: frames,
                gain: [1.0; 2],
                envelope: None,
                node: 0,
                silent: false,
            }],
            frames,
        ));
        let bin = MixPeaks::new([])?;
        let mut writer = bin.writer(Arc::clone(&plan), rate);
        writer.step_until(&bin, frames, &std::sync::atomic::AtomicBool::new(true))?;
        assert_eq!(writer.frames, 0);
        let seconds = |sample: usize| (sample as f64 - 0.125) / f64::from(rate);
        assert!(bin
            .read(None, seconds(1), seconds(frames), 7, rate, frames)?
            .is_empty());
        writer.step(&bin, frames)?;
        let partial = bin.read(None, seconds(1), seconds(frames), 7, rate, frames)?;
        assert!(!partial.is_empty() && partial.len() < 7 * 3);
        while writer.frames < frames {
            writer.step(&bin, frames)?;
        }
        let mut rendered = vec![0.0; frames * 2];
        Render::new(plan, rate, true).fill(&mut rendered);
        for (start, width, count) in [
            (7, 1, 200),
            (113, 15, 830),
            (23, 4113, 10),
            (99, frames - 99, 1),
        ] {
            let peaks = bin.read(
                None,
                seconds(start),
                seconds(start + width * count),
                count,
                rate,
                frames,
            )?;
            assert_eq!(peaks.len(), count * 3);
            for (bucket, peak) in peaks.chunks_exact(3).enumerate() {
                let first = (start + width * bucket) * 2;
                let samples = &rendered[first..first + width * 2];
                let lo = samples.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = samples.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let energy = samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
                let rms = (energy / samples.len() as f64).sqrt() as f32;
                assert_eq!((peak[0], peak[1]), (lo, hi));
                assert!((peak[2] - rms).abs() < 1e-6);
            }
        }
        Ok(())
    }
    #[test]
    fn an_index_out_of_room_keeps_summaries_that_hold_every_peak(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let rate = 48_000;
        let frames = BLOCK_FRAMES * 70 + 317;
        let samples = (0..frames)
            .flat_map(|at| [(at as f32 * 0.091).sin(), (at as f32 * 0.031).cos()])
            .collect();
        let plan = Arc::new(MixPlan::single(
            vec![PlacedClip {
                source: Source::whole(Arc::new(AudioBuffer { rate, samples })),
                start_frame: 0,
                src_start: 0,
                len: frames,
                gain: [0.5; 2],
                envelope: None,
                node: 0,
                silent: false,
            }],
            frames,
        ));
        let index = |room: u64| -> io::Result<MixPeaks> {
            let mut index = MixPeaks::new([])?;
            index.room = room;
            let mut writer = index.writer(Arc::clone(&plan), rate);
            while writer.frames < frames {
                writer.step(&index, frames)?;
            }
            Ok(index)
        };
        let spool = |index: &MixPeaks| index.master.spool.lock().map_or(0, |s| s.1);
        let (exact, coarse) = (index(ROOM_BYTES)?, index(1)?);
        assert!(spool(&coarse) < spool(&exact) * 3 / 4);
        let seconds = |frame: usize| frame as f64 / f64::from(rate);
        for (first, last, count) in [(0, frames, 40), (31_000, 71_000, 61), (70_000, 70_800, 9)] {
            let read = |index: &MixPeaks| {
                index.read(None, seconds(first), seconds(last), count, rate, frames)
            };
            let (want, got) = (read(&exact)?, read(&coarse)?);
            assert_eq!(want.len(), got.len());
            for (want, got) in want.chunks_exact(3).zip(got.chunks_exact(3)) {
                assert!(got[0] <= want[0] && got[1] >= want[1]);
                assert!((got[2] - want[2]).abs() < 0.12, "{got:?} {want:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn pre_fader_bus_and_master_share_the_mix_through_cancellation_and_mutes(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use lumit_audio::plan::{Fader, MixNode, MixSend};
        let rate = 48000;
        let frames = BLOCK_FRAMES * 66 + 21;
        let signal = |sign: f32| PlacedClip {
            source: Source::whole(Arc::new(AudioBuffer {
                rate,
                samples: (0..frames)
                    .flat_map(|i| [if i % 4001 < 19 { 0.25 * sign } else { 0. }; 2])
                    .collect(),
            })),
            start_frame: 0,
            src_start: 0,
            len: frames,
            gain: [1.; 2],
            envelope: None,
            node: 0,
            silent: false,
        };
        for (one, two) in [(true, true), (false, true), (true, false), (false, false)] {
            let mut plan = MixPlan::single(vec![signal(1.), signal(-1.)], frames);
            plan.clips[1].node = 1;
            plan.nodes = (0..3).map(|_| MixNode::default()).collect();
            for (node, on) in plan.nodes.iter_mut().zip([one, two]) {
                node.fader = Fader::constant([0.; 2]);
                node.out_on = false;
                node.sends.push(MixSend {
                    to: 2,
                    level: Fader::default(),
                    pre: true,
                    on,
                });
            }
            plan.nodes[2].fader = Fader::constant([0.5; 2]);
            let plan = Arc::new(plan.finish()?);
            let bin = MixPeaks::new([2])?;
            let mut writer = bin.writer(Arc::clone(&plan), rate);
            while writer.frames < frames {
                writer.step(&bin, frames)?;
            }
            let seconds = |i: usize| i as f64 / f64::from(rate);
            let bus = bin.read(Some(2), 0., seconds(frames), 1, rate, frames)?;
            let amplitude = match (one, two) {
                (true, false) => 0.25_f32,
                (false, true) => -0.25,
                _ => 0.,
            };
            assert_eq!((bus[0], bus[1]), (amplitude.min(0.), amplitude.max(0.)));
            for sample in [0, 4001, 4001 * 9, 4001 * 16, frames - 4] {
                let read = |node| {
                    bin.read(
                        node,
                        seconds(sample),
                        seconds(sample) + 0.875 / f64::from(rate),
                        1,
                        rate,
                        frames,
                    )
                };
                let input = read(Some(2))?;
                let output = read(None)?;
                let actual = if sample % 4001 < 19 { amplitude } else { 0. };
                assert!((input[2] - actual.abs()).abs() < 1e-6);
                assert!((output[2] - actual.abs() * 0.5).abs() < 1e-5);
            }
        }
        Ok(())
    }
    #[test]
    fn editing_late_reuses_unchanged_sound_with_limiter_and_duck_history(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use lumit_audio::duck::Duck;
        use lumit_audio::plan::MixNode;
        let rate = 8000;
        let frames = BLOCK_FRAMES * 101 + 173;
        let edit = BLOCK_FRAMES * 78;
        let make = |start: usize, len: usize, v: f32, node: u16| PlacedClip {
            source: Source::whole(Arc::new(AudioBuffer {
                rate,
                samples: vec![v; len * 2],
            })),
            start_frame: start as i64,
            src_start: 0,
            len,
            gain: [1.; 2],
            envelope: None,
            node,
            silent: false,
        };
        let build = |clips| {
            let mut p = MixPlan::single(clips, frames);
            p.nodes = vec![MixNode::default(); 3];
            p.nodes[0].out_on = false;
            p.nodes[1].out = Some(2);
            p.nodes[1].duck = Some(Duck {
                key: 0,
                depth: 0.25,
                threshold: 0.04,
                attack_frames: 37,
                hold_frames: 1300,
                release_frames: 3800,
            });
            p.finish().map(Arc::new)
        };
        let mut clips = vec![
            make(0, 65500, 0.2, 0),
            make(0, frames, 0.57, 1),
            make(65500, 52, 1.9, 1),
            make(edit, frames - edit, 0.3, 1),
        ];
        let peaks = MixPeaks::new([2])?;
        let mut writer = peaks.writer(build(clips.clone())?, rate);
        while writer.frames < frames {
            writer.step(&peaks, frames)?;
        }
        clips[3].gain = [-1.; 2];
        let plan = build(clips.clone())?;
        let (peaks, mut writer) = writer.restart(peaks, &[2], plan.clone(), rate)?;
        assert_eq!(writer.frames, BLOCK_FRAMES * 64);
        let fresh = MixPeaks::new([2])?;
        let mut reference = fresh.writer(plan, rate);
        while writer.frames < frames {
            writer.step(&peaks, frames)?;
        }
        while reference.frames < frames {
            reference.step(&fresh, frames)?;
        }
        let at = |i: usize| i as f64 / f64::from(rate);
        for id in [Some(2), None] {
            for (from, to, count) in [(0, frames, 133), (64000, 81000, 17000), (65528, 65592, 64)] {
                let query =
                    |index: &MixPeaks| index.read(id, at(from), at(to), count, rate, frames);
                assert_eq!(query(&peaks)?, query(&fresh)?);
            }
        }
        clips[0].gain = [0.; 2];
        let (_, reset) = writer.restart(peaks, &[2], build(clips)?, rate)?;
        assert_eq!(reset.frames, 0);
        Ok(())
    }
}
