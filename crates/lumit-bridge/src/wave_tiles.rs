//! Source-clock audio pages for the Cut waveform. Trimmed copies share pages.
//! The hot pages retain PCM for close zoom. Smaller peak blocks survive eviction
//! of the PCM and serve wider views without decoding the source again.

use crate::api::layer::BridgeAudioPeaks;
use crate::peaks::PEAK_RATE;
use lumit_media::audio::{SoundReader, SoundSource};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

const BLOCK: usize = 64;
const PAGE: usize = 131_072;
type PageKey = (SoundSource, u64);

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
    blocks: Vec<Envelope>,
    channels: usize,
    duration: Option<u64>,
}

#[derive(Default)]
struct Pages {
    summaries: HashMap<PageKey, Arc<Summary>>,
    order: VecDeque<PageKey>,
    pcm: VecDeque<(PageKey, Arc<Vec<f32>>)>,
}

fn pages() -> &'static Mutex<Pages> {
    static CACHE: OnceLock<Mutex<Pages>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

pub(crate) fn clear() {
    if let Ok(mut cache) = pages().lock() {
        *cache = Pages::default();
    }
}

struct Page {
    index: u64,
    summary: Arc<Summary>,
    pcm: Option<Arc<Vec<f32>>>,
}

fn load(
    sound: &SoundSource,
    index: u64,
    fine: bool,
    reader: &mut Option<SoundReader>,
) -> Option<Page> {
    let key = (sound.clone(), index);
    {
        let cache = pages().lock().ok()?;
        if let Some(summary) = cache.summaries.get(&key) {
            let pcm = fine
                .then(|| {
                    cache
                        .pcm
                        .iter()
                        .rev()
                        .find(|(k, _)| k == &key)
                        .map(|(_, p)| p.clone())
                })
                .flatten();
            if !fine || pcm.is_some() {
                return Some(Page {
                    index,
                    summary: summary.clone(),
                    pcm,
                });
            }
        }
    }
    let reader = match reader {
        Some(reader) => reader,
        slot => slot.insert(SoundReader::open(sound, PEAK_RATE).ok()?),
    };
    let channels = if reader.is_mono() { 1 } else { 2 };
    let (samples, _) = reader
        .read(index.checked_mul(PAGE as u64)?, PAGE, false)
        .ok()?;
    let pcm = Arc::new(samples);
    let mut blocks = Vec::with_capacity(pcm.len().div_ceil(BLOCK * 2));
    for chunk in pcm.chunks(BLOCK * 2) {
        let mut block = Envelope::default();
        for pair in chunk.chunks_exact(2) {
            block.push(pair);
        }
        blocks.push(block);
    }
    let summary = Arc::new(Summary {
        blocks,
        channels,
        duration: reader.duration_hint(),
    });
    let mut cache = pages().lock().ok()?;
    if !cache.summaries.contains_key(&key) {
        cache.summaries.insert(key.clone(), summary.clone());
        cache.order.push_back(key.clone());
        // Bound the shared summary store and retain at most 12 MiB of PCM.
        if cache.order.len() > 640 {
            if let Some(oldest) = cache.order.pop_front() {
                cache.summaries.remove(&oldest);
            }
        }
    }
    cache.pcm.retain(|(k, _)| k != &key);
    cache.pcm.push_back((key, pcm.clone()));
    if cache.pcm.len() > 12 {
        cache.pcm.pop_front();
    }
    Some(Page {
        index,
        summary,
        pcm: Some(pcm),
    })
}

pub(crate) fn read(
    sound: &SoundSource,
    start: f64,
    end: f64,
    buckets: usize,
    stereo: bool,
    source_time: impl Fn(f64) -> f64,
) -> Option<BridgeAudioPeaks> {
    let mut reader = None;
    let mut page: Option<Page> = None;
    let mut columns = Vec::with_capacity(buckets);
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
            columns.push(Envelope::default());
            a = b;
            continue;
        }
        let mut first = a.min(b).floor().max(0.0) as u64;
        let last = (a.max(b).ceil().max(0.0) as u64).max(first.saturating_add(1));
        let fine = last - first < (BLOCK * 8) as u64;
        let mut column = Envelope::default();
        while first < last {
            let index = first / PAGE as u64;
            if page
                .as_ref()
                .is_none_or(|p| p.index != index || (fine && p.pcm.is_none()))
            {
                page = Some(load(sound, index, fine, &mut reader)?);
            }
            let p = page.as_ref()?;
            channels = p.summary.channels;
            let from = (first % PAGE as u64) as usize;
            let len = (last - first).min((PAGE - from) as u64) as usize;
            let to = from + len;
            if fine {
                let samples = p.pcm.as_ref()?;
                for pair in samples
                    .get(from * 2..(to * 2).min(samples.len()))
                    .unwrap_or_default()
                    .chunks_exact(2)
                {
                    column.push(pair);
                }
            } else {
                for &block in p
                    .summary
                    .blocks
                    .get(from / BLOCK..to.div_ceil(BLOCK).min(p.summary.blocks.len()))
                    .unwrap_or_default()
                {
                    column.merge(block);
                }
            }
            first += len as u64;
        }
        columns.push(column);
        a = b;
    }
    let channels = if stereo { channels } else { 1 };
    let mut values = Vec::with_capacity(channels * buckets * 3);
    for channel in 0..channels {
        let c = if stereo { channel } else { 2 };
        for col in &columns {
            values.extend([
                col.min[c],
                col.max[c],
                (col.squares[c] / col.count.max(1) as f64).sqrt() as f32,
            ]);
        }
    }
    Some(BridgeAudioPeaks {
        duration_seconds: page.and_then(|p| p.summary.duration).map_or_else(
            || source_time(start).max(source_time(end)).max(0.0),
            |n| n as f64 / f64::from(PEAK_RATE),
        ),
        start_seconds: start,
        end_seconds: end,
        bands: 1,
        buckets: buckets as u32,
        channels: channels as u32,
        values,
    })
}
