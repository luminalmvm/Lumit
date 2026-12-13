use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, RwLock};

use lumit_audio::plan::MixPlan;

use super::render::Render;

const BLOCK_FRAMES: usize = 1024;
const BLOCK_BYTES: usize = BLOCK_FRAMES * 2 * size_of::<f32>();
const BATCH_BLOCKS: usize = 32;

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

pub struct MasterPeaks {
    spool: Mutex<File>,
    peaks: RwLock<Peaks>,
}

impl MasterPeaks {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            spool: Mutex::new(tempfile::tempfile()?),
            peaks: RwLock::new(Peaks::default()),
        })
    }

    pub fn writer(&self, plan: Arc<MixPlan>, rate: u32) -> MasterPeaksWriter {
        let total = plan.total_frames;
        let mut snapshot = (*plan).clone();
        snapshot.live = Arc::default();
        MasterPeaksWriter {
            mixed: vec![0.0; BATCH_BLOCKS * BLOCK_FRAMES * 2],
            packed: vec![0; lz4_flex::block::get_maximum_output_size(BLOCK_BYTES)],
            offset: 0,
            frames: 0,
            total,
            render: Render::new(Arc::new(snapshot), rate, true),
        }
    }

    pub fn read(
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
            let frame = ((start + i as f64 * width) * rate).ceil();
            frame.clamp(0.0, total as f64) as usize
        };
        let mut reads = SampleReads::new(&self.spool);
        let mut values = Vec::with_capacity(buckets * 3);
        for i in 0..buckets {
            let from = edge(i);
            let to = edge(i + 1);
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
    file: &'a Mutex<File>,
    packed: Vec<u8>,
    unpacked: Vec<u8>,
    loaded: Option<u64>,
}

impl<'a> SampleReads<'a> {
    fn new(file: &'a Mutex<File>) -> Self {
        Self {
            file,
            packed: Vec::new(),
            unpacked: vec![0; BLOCK_BYTES],
            loaded: None,
        }
    }

    fn range(&mut self, first: usize, last: usize, block: Block) -> io::Result<Summary> {
        if self.loaded != Some(block.offset) {
            self.packed.resize(block.bytes, 0);
            {
                let mut file = self
                    .file
                    .lock()
                    .map_err(|_| io::Error::other("master peak samples"))?;
                file.seek(SeekFrom::Start(block.offset))?;
                file.read_exact(&mut self.packed)?;
            }
            lz4_flex::block::decompress_into(&self.packed, &mut self.unpacked)
                .map_err(io::Error::other)?;
            self.loaded = Some(block.offset);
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
}

pub struct MasterPeaksWriter {
    mixed: Vec<f32>,
    packed: Vec<u8>,
    offset: u64,
    pub frames: usize,
    total: usize,
    render: Render,
}

impl MasterPeaksWriter {
    pub fn step(&mut self, index: &MasterPeaks, stop: usize) -> io::Result<()> {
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
        self.render.fill(mixed);
        let mut batch = Vec::with_capacity(len.div_ceil(BLOCK_FRAMES));
        for block in mixed.chunks(BLOCK_FRAMES * 2) {
            let mut summary = Summary::default();
            for pair in block.chunks_exact(2) {
                summary.sample(pair[0], pair[1]);
            }
            let bytes =
                lz4_flex::block::compress_into(bytemuck::cast_slice(block), &mut self.packed)
                    .map_err(io::Error::other)?;
            {
                let mut output = index
                    .spool
                    .lock()
                    .map_err(|_| io::Error::other("master peak samples"))?;
                output.seek(SeekFrom::Start(self.offset))?;
                output.write_all(&self.packed[..bytes])?;
            }
            batch.push((
                Block {
                    offset: self.offset,
                    bytes,
                },
                summary,
            ));
            self.offset += bytes as u64;
        }
        self.frames += len;
        index
            .peaks
            .write()
            .map_err(|_| io::Error::other("master peaks"))?
            .append(batch, self.frames);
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
    fn master_peak_index_matches_the_processed_samples_at_every_bucket_size() {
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
        let bin = MasterPeaks::new().expect("temporary peak file");
        let mut writer = bin.writer(Arc::clone(&plan), rate);
        let seconds = |sample: usize| (sample as f64 - 0.125) / f64::from(rate);
        assert!(bin
            .read(seconds(1), seconds(frames), 7, rate, frames)
            .expect("before samples are ready")
            .is_empty());
        writer.step(&bin, frames).expect("first batch");
        let partial = bin
            .read(seconds(1), seconds(frames), 7, rate, frames)
            .expect("partial query");
        assert!(!partial.is_empty() && partial.len() < 7 * 3);
        while writer.frames < frames {
            writer.step(&bin, frames).expect("remaining samples");
        }
        let mut rendered = vec![0.0; frames * 2];
        Render::new(plan, rate, true).fill(&mut rendered);
        for (start, width, count) in [
            (7, 1, 200),
            (113, 15, 830),
            (23, 4113, 10),
            (99, frames - 99, 1),
        ] {
            let peaks = bin
                .read(
                    seconds(start),
                    seconds(start + width * count),
                    count,
                    rate,
                    frames,
                )
                .expect("indexed mix samples");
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
    }
}
