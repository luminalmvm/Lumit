mod checks;
mod index;
pub(crate) use index::{cached_run, SourceRange};

use crate::api::layer::BridgeAudioPeaks;
use crate::peaks::PEAK_RATE;
use checks::CheckedReader;
use lumit_audio::peaks::{WaveformBands, SAMPLE_PREROLL};
use lumit_audio::stream::checks::Checks;
use lumit_media::audio::{SoundReader, SoundSource};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

const BLOCK: usize = 64;
const COARSE: usize = 2048;
const PAGE: usize = 131_072;
type PageKey = (SoundSource, u64, usize);

#[derive(Clone, Copy, Default)]
struct Envelope {
    min: [f32; 3],
    max: [f32; 3],
    squares: [f64; 3],
    count: usize,
}

impl Envelope {
    fn push(&mut self, values: &[f32]) {
        let [l, r] = *values else { return };
        for (c, v) in [l, r, (l + r) * 0.5].into_iter().enumerate() {
            if self.count == 0 {
                self.min[c] = v;
                self.max[c] = v;
            } else {
                self.min[c] = self.min[c].min(v);
                self.max[c] = self.max[c].max(v);
            }
            self.squares[c] += f64::from(v) * f64::from(v);
        }
        self.count += 1;
    }

    fn merge(&mut self, other: Self) {
        if other.count == 0 {
            return;
        }
        if self.count == 0 {
            *self = other;
            return;
        }
        for c in 0..3 {
            self.min[c] = self.min[c].min(other.min[c]);
            self.max[c] = self.max[c].max(other.max[c]);
            self.squares[c] += other.squares[c];
        }
        self.count += other.count;
    }
}

struct Summary {
    block: usize,
    blocks: Vec<Envelope>,
    channels: usize,
    duration: Option<u64>,
    eof: Option<u64>,
}

impl Summary {
    fn overview(&self, bands: usize) -> Self {
        let mut blocks =
            Vec::with_capacity(self.blocks.len().div_ceil(COARSE / BLOCK * bands) * bands);
        for group in self.blocks.chunks(COARSE / BLOCK * bands) {
            let mut merged = [Envelope::default(); 3];
            for block in group.chunks_exact(bands) {
                for (env, &part) in merged.iter_mut().zip(block) {
                    env.merge(part);
                }
            }
            blocks.extend_from_slice(&merged[..bands]);
        }
        Self {
            block: COARSE,
            blocks,
            channels: self.channels,
            duration: self.duration,
            eof: self.eof,
        }
    }
}

#[derive(Default)]
struct Summaries {
    pages: HashMap<PageKey, Arc<Summary>>,
    order: VecDeque<PageKey>,
    units: usize,
}

impl Summaries {
    fn insert(&mut self, key: &PageKey, summary: Arc<Summary>, budget: usize) {
        if self.pages.contains_key(key) {
            return;
        }
        self.pages.insert(key.clone(), summary);
        self.order.push_back(key.clone());
        self.units += key.2;
        while self.units > budget {
            if let Some(oldest) = self.order.pop_front() {
                self.pages.remove(&oldest);
                self.units -= oldest.2;
            }
        }
    }
}

#[derive(Default)]
struct Pages {
    generation: u64,
    detail: Summaries,
    overview: Summaries,
    pcm_units: usize,
    pcm: VecDeque<(PageKey, Arc<Vec<f32>>)>,
}

fn pages() -> &'static Mutex<Pages> {
    static CACHE: OnceLock<Mutex<Pages>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

pub(crate) fn clear() {
    if let Ok(mut cache) = pages().lock() {
        *cache = Pages {
            generation: cache.generation.wrapping_add(1),
            ..Pages::default()
        };
    }
}

struct Page {
    index: u64,
    summary: Arc<Summary>,
    pcm: Option<Arc<Vec<f32>>>,
}

fn page_samples(
    reader: &mut CheckedReader,
    start: u64,
    bands: usize,
) -> Option<(Vec<f32>, Option<Checks>)> {
    if bands == 1 {
        return reader.read_page(start);
    }
    let warm = start.min(SAMPLE_PREROLL as u64) as usize;
    let (pcm, _) = reader
        .sound
        .read(start - warm as u64, PAGE + warm, false)
        .ok()?;
    let mut left = WaveformBands::new(PEAK_RATE as f32);
    let mut right = WaveformBands::new(PEAK_RATE as f32);
    let mut values = Vec::with_capacity(pcm.len().saturating_sub(warm * 2) * bands);
    for (i, pair) in pcm.chunks_exact(2).enumerate() {
        let l = left.run(pair[0]);
        let r = right.run(pair[1]);
        if i >= warm {
            for b in 1..=3 {
                values.extend([l[b], r[b]]);
            }
        }
    }
    Some((values, None))
}

impl Pages {
    fn find(&self, key: &PageKey, block: usize) -> Option<Page> {
        let summary = if block == COARSE {
            self.overview
                .pages
                .get(key)
                .or_else(|| self.detail.pages.get(key))
        } else {
            self.detail.pages.get(key)
        }?;
        let pcm = if block == 1 {
            Some(self.pcm.iter().rev().find(|(k, _)| k == key)?.1.clone())
        } else {
            None
        };
        Some(Page {
            index: key.1,
            summary: summary.clone(),
            pcm,
        })
    }
}

#[derive(Default)]
struct ClaimSet {
    active: Mutex<std::collections::HashSet<(PageKey, u64)>>,
    ready: std::sync::Condvar,
}

static CLAIMS: std::sync::LazyLock<ClaimSet> = std::sync::LazyLock::new(ClaimSet::default);

struct Claim((PageKey, u64));

impl Claim {
    fn acquire(key: &PageKey, generation: u64) -> Option<Self> {
        let id = (key.clone(), generation);
        let mut active = CLAIMS.active.lock().ok()?;
        while !active.insert(id.clone()) {
            active = CLAIMS.ready.wait(active).ok()?;
        }
        Some(Self(id))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut active) = CLAIMS.active.lock() {
            active.remove(&self.0);
        }
        CLAIMS.ready.notify_all();
    }
}

#[derive(Default)]
pub(crate) struct Readers(Mutex<VecDeque<(SoundSource, CheckedReader)>>);

pub(crate) struct Query {
    pub range: std::ops::Range<f64>,
    pub buckets: usize,
    pub stereo: bool,
    pub multiwave: bool,
}

impl Readers {
    fn checkout(&self, sound: &SoundSource, start: u64) -> Option<CheckedReader> {
        let mut idle = self.0.lock().ok()?;
        let i = idle
            .iter()
            .enumerate()
            .filter(|(_, (source, _))| source == sound)
            .min_by_key(|(_, (_, r))| r.sound.reaches(start, false).unwrap_or(u64::MAX))
            .map(|(i, _)| i)?;
        idle.remove(i).map(|(_, r)| r)
    }

    fn put(&self, sound: &SoundSource, reader: CheckedReader) {
        let Ok(mut idle) = self.0.lock() else { return };
        idle.push_back((sound.clone(), reader));
        if idle.len() > 2 {
            let removed = idle.pop_front();
            drop(idle);
            drop(removed);
        }
    }

    fn load(
        &self,
        index: u64,
        block: usize,
        reader: &mut Option<CheckedReader>,
        generation: u64,
        file: &mut index::PeakFile,
    ) -> Option<Page> {
        let (sound, bands) = (file.sound, file.bands);
        let key = (sound.clone(), index, bands);
        let start = index.checked_mul(PAGE as u64)?;
        let cached = || {
            let cache = pages().lock().ok()?;
            (cache.generation == generation)
                .then(|| cache.find(&key, block))
                .flatten()
        };
        if let Some(page) = cached() {
            return Some(page);
        }
        let _claim = Claim::acquire(&key, generation)?;
        if let Some(page) = cached() {
            return Some(page);
        }
        let detail = {
            let cache = pages().lock().ok()?;
            if cache.generation != generation {
                return None;
            }
            cache.detail.pages.get(&key).cloned()
        }
        .or_else(|| file.read(index).map(Arc::new));
        if block != 1 {
            if let Some(detail) = &detail {
                let coarse = Arc::new(detail.overview(bands));
                let mut cache = pages().lock().ok()?;
                if cache.generation != generation {
                    return None;
                }
                cache.overview.insert(&key, coarse.clone(), 8192);
                if block != COARSE {
                    cache.detail.insert(&key, detail.clone(), 384);
                }
                return Some(Page {
                    index,
                    summary: if block == COARSE {
                        coarse
                    } else {
                        detail.clone()
                    },
                    pcm: None,
                });
            }
        }
        if reader.is_none() {
            *reader = self.checkout(sound, start);
        }
        let reader = match reader {
            Some(reader) => reader,
            slot => slot.insert(CheckedReader::new(
                SoundReader::open(sound, PEAK_RATE).ok()?,
            )),
        };
        let channels = if reader.sound.is_mono() { 1 } else { 2 };
        let (pcm, checks) = page_samples(reader, start, bands)?;
        let pcm = Arc::new(pcm);
        if !file.epoch.valid() {
            return None;
        }
        let _ = lumit_media::sequence::MediaSource::file(&sound.path).refresh_stamp();
        if *sound != SoundSource::streams_of(&sound.path, sound.streams()) {
            return None;
        }
        let summary = detail.unwrap_or_else(|| {
            let frame_size = 2 * bands;
            let width = BLOCK;
            let mut blocks = Vec::with_capacity(pcm.len().div_ceil(width * frame_size) * bands);
            for chunk in pcm.chunks(width * frame_size) {
                let mut block = [Envelope::default(); 3];
                for frame in chunk.chunks_exact(frame_size) {
                    for (env, pair) in block.iter_mut().zip(frame.chunks_exact(2)) {
                        env.push(pair);
                    }
                }
                blocks.extend_from_slice(&block[..bands]);
            }
            let summary = Arc::new(Summary {
                block: width,
                blocks,
                channels,
                duration: reader.sound.duration_hint(),
                eof: (pcm.len() < PAGE * frame_size)
                    .then_some(start + (pcm.len() / frame_size) as u64),
            });
            file.write(index, &summary, checks);
            summary
        });
        let coarse = Arc::new(summary.overview(bands));
        let mut cache = pages().lock().ok()?;
        if cache.generation != generation {
            return None;
        }
        cache.overview.insert(&key, coarse.clone(), 8192);
        cache.detail.insert(&key, summary.clone(), 384);
        if let Some(i) = cache.pcm.iter().position(|(k, _)| k == &key) {
            cache.pcm.remove(i);
            cache.pcm_units -= bands;
        }
        cache.pcm.push_back((key, pcm.clone()));
        cache.pcm_units += bands;
        while cache.pcm_units > 12 {
            if let Some((old, _)) = cache.pcm.pop_front() {
                cache.pcm_units -= old.2;
            }
        }
        Some(Page {
            index,
            summary: if block == COARSE { coarse } else { summary },
            pcm: Some(pcm),
        })
    }

    pub(crate) fn read(
        &self,
        sound: &SoundSource,
        query: Query,
        source_time: impl Fn(f64) -> f64,
    ) -> Option<BridgeAudioPeaks> {
        self.read_source(
            sound,
            query,
            source_time,
            crate::timeline_cache::Generation::now(),
            &mut false,
        )
    }

    pub(crate) fn read_source(
        &self,
        sound: &SoundSource,
        query: Query,
        source_time: impl Fn(f64) -> f64,
        epoch: crate::timeline_cache::Generation,
        built: &mut bool,
    ) -> Option<BridgeAudioPeaks> {
        let Query {
            range,
            buckets,
            stereo,
            multiwave,
        } = query;
        let (start, end) = (range.start, range.end);
        let bands = if multiwave { 3 } else { 1 };
        let generation = pages().lock().ok()?.generation;
        let mut reader = None;
        let mut file = index::PeakFile::new(sound, bands);
        file.epoch = epoch;
        let mut page: Option<Page> = None;
        let mut columns = Vec::with_capacity(buckets * bands);
        let sample = |i| {
            let t = start + (end - start) * i as f64 / buckets as f64;
            let at = source_time(t) * f64::from(PEAK_RATE);
            if (at - at.round()).abs() < 1e-6 {
                at.round()
            } else {
                at
            }
        };
        let mut channels = 1;
        let mut a = sample(0);
        for i in 1..=buckets {
            let b = sample(i);
            if !a.is_finite() || !b.is_finite() {
                return None;
            }
            if a.max(b) < 0.0 {
                columns.resize(columns.len() + bands, Envelope::default());
                a = b;
                continue;
            }
            let mut first = a.min(b).floor().max(0.0) as u64;
            let last = (a.max(b).ceil().max(0.0) as u64).max(first.saturating_add(1));
            let aligned = first.is_multiple_of(BLOCK as u64) && last.is_multiple_of(BLOCK as u64);
            let fine = last - first < (BLOCK * 8) as u64 && !aligned;
            let mut column = [Envelope::default(); 3];
            while first < last {
                if page
                    .as_ref()
                    .and_then(|p| p.summary.eof)
                    .is_some_and(|end| first >= end)
                {
                    break;
                }
                let index = first / PAGE as u64;
                let from = (first % PAGE as u64) as usize;
                let len = (last - first).min((PAGE - from) as u64) as usize;
                let to = from + len;
                let block = if fine {
                    1
                } else if (from / BLOCK * BLOCK).is_multiple_of(COARSE)
                    && (to.div_ceil(BLOCK) * BLOCK).is_multiple_of(COARSE)
                {
                    COARSE
                } else {
                    BLOCK
                };
                if page.as_ref().is_none_or(|p| {
                    p.index != index
                        || (fine && p.pcm.is_none())
                        || (!fine && p.summary.block > block)
                }) {
                    page = Some(self.load(index, block, &mut reader, generation, &mut file)?);
                }
                let p = page.as_ref()?;
                channels = p.summary.channels;
                if fine {
                    let samples = p.pcm.as_ref()?;
                    let stride = 2 * bands;
                    let slice = samples
                        .get(from * stride..(to * stride).min(samples.len()))
                        .unwrap_or_default();
                    for frame in slice.chunks_exact(stride) {
                        for (env, pair) in column.iter_mut().zip(frame.chunks_exact(2)) {
                            env.push(pair);
                        }
                    }
                } else {
                    let width = p.summary.block;
                    let blocks = &p.summary.blocks;
                    let slice = blocks
                        .get(from / width * bands..(to.div_ceil(width) * bands).min(blocks.len()))
                        .unwrap_or_default();
                    for block in slice.chunks_exact(bands) {
                        for (env, &part) in column.iter_mut().zip(block) {
                            env.merge(part);
                        }
                    }
                }
                first += len as u64;
            }
            columns.extend_from_slice(&column[..bands]);
            a = b;
        }
        if let Some(reader) = reader {
            self.put(sound, reader);
        }
        let channels = if stereo { channels } else { 1 };
        let mut values = Vec::with_capacity(channels * bands * buckets * 3);
        for channel in 0..channels {
            let c = if stereo { channel } else { 2 };
            for band in 0..bands {
                for col in columns.iter().skip(band).step_by(bands) {
                    values.extend([
                        col.min[c],
                        col.max[c],
                        (col.squares[c] / col.count.max(1) as f64).sqrt() as f32,
                    ]);
                }
            }
        }
        *built = file.built;
        Some(BridgeAudioPeaks {
            duration_seconds: page.and_then(|p| p.summary.duration).map_or_else(
                || source_time(start).max(source_time(end)).max(0.0),
                |n| n as f64 / f64::from(PEAK_RATE),
            ),
            start_seconds: start,
            end_seconds: end,
            bands: bands as u32,
            buckets: buckets as u32,
            channels: channels as u32,
            values,
        })
    }
}
