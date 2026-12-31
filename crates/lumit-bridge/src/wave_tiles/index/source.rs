use super::{PeakFile, SoundSource, BLOCK, PAGE, SHARD_PAGES};
use crate::timeline_cache::Generation;
use bincode::Options;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

const CELLS: usize = PAGE / BLOCK;
const GROUP: usize = 32;
const CELL_BYTES: usize = 18;
const GROUPS: usize = CELLS / GROUP + 1;
const fn slot_size(bands: usize) -> usize {
    128 + CELLS * bands * CELL_BYTES
}

enum Storage {
    Owned(Vec<u8>),
    #[cfg(windows)]
    Mapped {
        mapping: memmap2::Mmap,
        _guard: std::fs::File,
    },
}
impl Storage {
    fn open(path: &Path, _complete_before: bool, limit: usize) -> Option<Self> {
        #[cfg(windows)]
        if _complete_before {
            use std::os::windows::fs::OpenOptionsExt;
            if let Ok(guard) = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1 | 4)
                .open(path)
            {
                let len = guard.metadata().ok()?.len();
                if len == 0 || len > limit as u64 {
                    return None;
                }
                // SAFETY: the retained guard prevents modification or truncation
                // of this file object, including if its path is replaced.
                let mapping = unsafe { memmap2::Mmap::map(&guard).ok()? };
                return Some(Self::Mapped {
                    mapping,
                    _guard: guard,
                });
            }
        }
        let file = std::fs::File::open(path).ok()?;
        let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if size == 0 || size > limit {
            return None;
        }
        let mut bytes = Vec::with_capacity(size);
        file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() <= limit).then_some(Self::Owned(bytes))
    }
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            #[cfg(windows)]
            Self::Mapped { mapping, .. } => mapping,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Stats {
    low: i16,
    high: i16,
    squares: i64,
}
impl Default for Stats {
    fn default() -> Self {
        Self {
            low: i16::MAX,
            high: i16::MIN,
            squares: 0,
        }
    }
}
impl Stats {
    fn add(&mut self, other: Self, weight: i64) {
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
        self.squares += other.squares * weight;
    }
}
#[derive(Deserialize)]
struct Header {
    channels: u8,
    frames: u32,
    _duration_hint: Option<u64>,
    scale: f32,
    cells: u64,
}

struct Page {
    offset: usize,
    cells: usize,
    bands: usize,
    channels: usize,
    scale: f64,
    terminal: bool,
}
impl Page {
    fn parse(slot: &[u8], slot_start: usize, bands: usize, verify: bool) -> Option<Self> {
        let size = u32::from_le_bytes(slot.get(..4)?.try_into().ok()?) as usize;
        let payload = slot.get(36..36usize.checked_add(size)?)?;
        if verify && blake3::hash(payload).as_bytes() != slot.get(4..36)? {
            return None;
        }
        let mut cursor = Cursor::new(payload);
        let h: Header = bincode::options()
            .with_fixint_encoding()
            .deserialize_from(&mut cursor)
            .ok()?;
        let cells = usize::try_from(h.cells).ok()?;
        let start = cursor.position() as usize;
        if !(1..=2).contains(&h.channels)
            || !(1..=PAGE as u32).contains(&h.frames)
            || cells != (h.frames as usize).div_ceil(BLOCK) * bands
            || !h.scale.is_finite()
            || h.scale <= 0.
            || start + cells * CELL_BYTES != payload.len()
        {
            return None;
        }
        Some(Self {
            offset: slot_start + 36 + start,
            cells: cells / bands,
            bands,
            channels: h.channels.into(),
            scale: f64::from(h.scale) / 32767.,
            terminal: h.frames < PAGE as u32,
        })
    }

    fn cell(&self, bytes: &[u8], index: usize, band: usize, channel: usize) -> Stats {
        if index >= self.cells {
            return Stats {
                low: 0,
                high: 0,
                squares: 0,
            };
        }
        let pos = self.offset + (index * self.bands + band) * CELL_BYTES;
        let cell = &bytes[pos..pos + CELL_BYTES];
        let get = |offset: usize| {
            let at = offset + 2 * channel;
            i16::from_le_bytes([cell[at], cell[at + 1]])
        };
        Stats {
            low: get(0),
            high: get(6),
            squares: i64::from(get(12)).pow(2),
        }
    }
}

type Groups = Vec<[Stats; 2]>;
struct Shard {
    storage: Storage,
    pages: Vec<Option<Page>>,
    groups: Vec<Groups>,
}

fn read_groups(path: &Path, key: &blake3::Hash, bands: usize) -> Option<Vec<Groups>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(256 * 1024 * bands as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    let payload = bytes.get(64..)?;
    if bytes.get(..32)? != key.as_bytes() || bytes.get(32..64)? != blake3::hash(payload).as_bytes()
    {
        return None;
    }
    let groups: Vec<Groups> = bincode::options()
        .with_fixint_encoding()
        .with_limit(256 * 1024 * bands as u64)
        .deserialize(payload)
        .ok()?;
    (groups.len() <= SHARD_PAGES as usize
        && groups
            .iter()
            .all(|g| g.len() == GROUPS * bands || g.is_empty()))
    .then_some(groups)
}

fn save_groups(path: &Path, key: &blake3::Hash, groups: &[Groups]) -> std::io::Result<()> {
    let payload = bincode::serialize(groups).map_err(std::io::Error::other)?;
    let tmp = path.with_extension(uuid::Uuid::now_v7().to_string());
    let mut f = std::fs::File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(key.as_bytes())?;
        f.write_all(blake3::hash(&payload).as_bytes())?;
        f.write_all(&payload)?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

impl Shard {
    fn open(path: &Path, epoch: Generation, bands: usize) -> Option<Self> {
        let slot_bytes = slot_size(bands);
        let sidecar = path.with_extension("ranges1");
        let storage = Storage::open(path, sidecar.is_file(), slot_bytes * SHARD_PAGES as usize)?;
        let bytes = storage.bytes();
        let key = blake3::hash(bytes);
        let saved = read_groups(&sidecar, &key, bands);
        let pages: Vec<_> = bytes
            .chunks(slot_bytes)
            .enumerate()
            .map(|(i, slot)| {
                Page::parse(
                    slot,
                    i * slot_bytes,
                    bands,
                    saved
                        .as_ref()
                        .and_then(|g| g.get(i))
                        .is_none_or(Vec::is_empty),
                )
            })
            .collect();
        let complete = !pages.is_empty()
            && pages.iter().all(Option::is_some)
            && (pages.len() == SHARD_PAGES as usize || pages.last()?.as_ref()?.terminal);
        let groups = if let Some(groups) = saved.filter(|g| {
            g.len() == pages.len()
                && g.iter()
                    .zip(&pages)
                    .all(|(g, p)| g.is_empty() == p.is_none())
        }) {
            groups
        } else {
            let groups: Vec<Groups> = pages
                .iter()
                .map(|p| {
                    let Some(p) = p else { return Vec::new() };
                    let mut groups = vec![[Stats::default(); 2]; GROUPS * bands];
                    for (band, rows) in groups.chunks_exact_mut(GROUPS).enumerate() {
                        for i in 0..CELLS {
                            for (c, stats) in
                                rows[i / GROUP].iter_mut().enumerate().take(p.channels)
                            {
                                stats.add(p.cell(bytes, i, band, c), 1);
                            }
                        }
                        let (parts, total) = rows.split_at_mut(GROUPS - 1);
                        for part in parts {
                            for c in 0..p.channels {
                                total[0][c].add(part[c], 1);
                            }
                        }
                    }
                    groups
                })
                .collect();
            if complete {
                epoch.write(|| {
                    let _ = save_groups(&sidecar, &key, &groups);
                });
            }
            groups
        };
        #[cfg(windows)]
        let storage = if !complete && matches!(storage, Storage::Mapped { .. }) {
            Storage::Owned(storage.bytes().to_vec())
        } else {
            storage
        };
        Some(Self {
            storage,
            pages,
            groups,
        })
    }
}

pub(crate) struct SourceRange {
    first: u32,
    shards: Vec<Arc<Shard>>,
}
impl SourceRange {
    pub(crate) fn open(
        sound: &SoundSource,
        first: u32,
        last: u32,
        multiwave: bool,
        epoch: Generation,
    ) -> Option<Self> {
        if last < first || last - first > 65536 {
            return None;
        }
        let bands = if multiwave { 3 } else { 1 };
        let mut peaks = PeakFile::new(sound, bands);
        peaks.payload_size(u64::from(last))?;
        peaks.payload_size(u64::from(first))?;
        let base = peaks.base.get()?.as_ref()?;
        let begin = first / SHARD_PAGES as u32;
        type MappedShards = HashMap<(Generation, PathBuf), Weak<Shard>>;
        static LIVE: OnceLock<Mutex<MappedShards>> = OnceLock::new();
        let live = LIVE.get_or_init(Default::default);
        let end = last / SHARD_PAGES as u32;
        static OPENING: [Mutex<()>; 16] = [const { Mutex::new(()) }; 16];
        let load = |id: u32| {
            let _guard = OPENING[id as usize % OPENING.len()].lock().ok()?;
            let path = base.with_extension(format!("{bands}-{id}.peaks"));
            let start = id * SHARD_PAGES as u32;
            let a = first.saturating_sub(start) as usize;
            let b = (last - start).min(SHARD_PAGES as u32 - 1) as usize;
            let covers = |s: &Shard| {
                s.pages
                    .get(a..=b)
                    .is_some_and(|p| p.iter().all(Option::is_some))
            };
            let hit = live
                .lock()
                .ok()?
                .get(&(epoch, path.clone()))
                .and_then(Weak::upgrade)
                .filter(|s| covers(s));
            let shard = if let Some(hit) = hit {
                hit
            } else {
                let loaded = Arc::new(Shard::open(&path, epoch, bands)?);
                if !covers(&loaded) {
                    return None;
                }
                let mut map = live.lock().ok()?;
                map.retain(|_, s| s.strong_count() > 0);
                map.insert((epoch, path), Arc::downgrade(&loaded));
                loaded
            };
            Some(shard)
        };
        static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
        let pool = POOL.get_or_init(|| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
                .thread_name(|i| format!("wave-source-{i}"))
                .build()
                .ok()
        });
        let shards = if let Some(pool) = pool.as_ref().filter(|_| begin != end) {
            pool.install(|| {
                (begin..=end)
                    .into_par_iter()
                    .map(load)
                    .collect::<Option<Vec<_>>>()
            })?
        } else {
            (begin..=end).map(load).collect::<Option<Vec<_>>>()?
        };
        Some(Self {
            first: begin * SHARD_PAGES as u32,
            shards,
        })
    }

    pub(crate) fn coverage(&self, mut first: u32, mut last: u32) -> (u32, u32) {
        let present = |index: u32| self.page(u64::from(index) * PAGE as u64).is_some();
        while first > self.first && present(first - 1) {
            first -= 1;
        }
        while last < u32::MAX && present(last + 1) {
            last += 1;
        }
        (first, last)
    }

    pub(crate) fn columns(&self, edges: &[f64]) -> Option<Vec<f32>> {
        if !(2..=32769).contains(&edges.len())
            || edges
                .iter()
                .any(|v| !v.is_finite() || !(0.0..1e16).contains(v))
        {
            return None;
        }
        let (p, _, _) = self.page(edges[0].min(edges[1]).floor() as u64)?;
        match (p.bands, p.channels) {
            (1, 1) => self.read_columns::<1, 1>(edges),
            (1, 2) => self.read_columns::<1, 2>(edges),
            (3, 1) => self.read_columns::<3, 3>(edges),
            (3, 2) => self.read_columns::<3, 6>(edges),
            _ => None,
        }
    }

    fn page(&self, sample: u64) -> Option<(&Page, &Groups, &[u8])> {
        let page = (sample / PAGE as u64).checked_sub(u64::from(self.first))?;
        let shard = self.shards.get(usize::try_from(page / SHARD_PAGES).ok()?)?;
        let j = (page % SHARD_PAGES) as usize;
        Some((
            shard.pages.get(j)?.as_ref()?,
            &shard.groups[j],
            shard.storage.bytes(),
        ))
    }

    fn read_columns<const BANDS: usize, const PLANES: usize>(
        &self,
        edges: &[f64],
    ) -> Option<Vec<f32>> {
        let mut out = Vec::with_capacity((edges.len() - 1) * 3 * PLANES);
        for pair in edges.windows(2) {
            let mut at = pair[0].min(pair[1]).floor() as u64;
            let end = ((pair[0].max(pair[1]) - 1e-8).ceil() as u64).max(at + 1);
            let weight = (end - at) as f64;
            let mut low = [f64::INFINITY; PLANES];
            let mut high = [f64::NEG_INFINITY; PLANES];
            let mut energy = [0.; PLANES];

            while at < end {
                let (p, groups, bytes) = self.page(at)?;
                if PLANES != p.channels * p.bands || BANDS != p.bands {
                    return None;
                }
                let local = (at % PAGE as u64) as usize;
                let stop = local + ((end - at).min((PAGE - local) as u64) as usize);
                let mut i = local;
                let mut sums = [Stats::default(); PLANES];
                while i < stop {
                    let (step, group) = if i == 0 && stop == PAGE {
                        (PAGE, Some(CELLS / GROUP))
                    } else if i.is_multiple_of(GROUP * BLOCK) && i + GROUP * BLOCK <= stop {
                        (GROUP * BLOCK, Some(i / (GROUP * BLOCK)))
                    } else {
                        ((stop - i).min(BLOCK - i % BLOCK), None)
                    };
                    for (c, sum) in sums.iter_mut().enumerate() {
                        if let Some(g) = group {
                            sum.add(groups[(c % BANDS) * GROUPS + g][c / BANDS], BLOCK as i64);
                        } else {
                            sum.add(p.cell(bytes, i / BLOCK, c % BANDS, c / BANDS), step as i64);
                        }
                    }
                    i += step;
                }
                for c in 0..PLANES {
                    low[c] = low[c].min(f64::from(sums[c].low) * p.scale);
                    high[c] = high[c].max(f64::from(sums[c].high) * p.scale);
                    energy[c] += sums[c].squares as f64 * p.scale * p.scale;
                }
                at += (stop - local) as u64;
            }
            for c in 0..PLANES {
                out.extend([
                    low[c] as f32,
                    high[c] as f32,
                    (energy[c] / weight).sqrt() as f32,
                ]);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::PackedPage;
    use super::*;

    fn slot(seed: usize, frames: usize) -> Vec<u8> {
        let cells = (0..frames.div_ceil(BLOCK))
            .map(|i| {
                let amp = ((i * 271 + seed) % 32767) as i16;
                [-amp, -amp / 3, 0, amp, amp / 2, 0, amp / 4, amp / 5, 0]
            })
            .collect();
        let data = bincode::serialize(&PackedPage {
            channels: 2,
            frames: frames as u32,
            duration: Some((PAGE + 13) as u64),
            scale: 1.75,
            cells,
        })
        .unwrap();
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(blake3::hash(&data).as_bytes());
        bytes.extend(data);
        bytes
    }

    #[test]
    fn exact_intervals_survive_restart_reverse_partial_cells_and_eof() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1-0.peaks");
        let mut bytes = slot(35, PAGE);
        bytes.resize(slot_size(1), 0);
        bytes.extend(slot(13, 13));
        std::fs::write(&path, &bytes).unwrap();
        let source = || SourceRange {
            first: 0,
            shards: vec![Arc::new(Shard::open(&path, Generation::now(), 1).unwrap())],
        };
        let first = source();
        assert_eq!(first.coverage(1, 1), (0, 1));
        assert_eq!(first.coverage(0, 0), (0, 1));
        let points = [
            0.,
            31.25,
            2182.75,
            131068.3,
            (PAGE + 21) as f64,
            (PAGE + 130) as f64,
        ];
        let reference = first.columns(&points).unwrap();
        let mut expected = Vec::new();
        for pair in points.windows(2) {
            let a = pair[0].floor() as usize;
            let b = pair[1].ceil() as usize;
            for c in 0..2 {
                let mut low = f64::INFINITY;
                let mut high = f64::NEG_INFINITY;
                let mut sum = 0.;
                for i in a..b {
                    let amp = if i < PAGE {
                        ((i / BLOCK * 271 + 35) % 32767) as i16
                    } else if i < PAGE + BLOCK {
                        13
                    } else {
                        0
                    };
                    let scale = 1.75 / 32767.;
                    low = low.min(f64::from(if c == 0 { -amp } else { -amp / 3 }) * scale);
                    high = high.max(f64::from(if c == 0 { amp } else { amp / 2 }) * scale);
                    let rms = f64::from(if c == 0 { amp / 4 } else { amp / 5 }) * scale;
                    sum += rms * rms;
                }
                expected.extend([
                    low as f32,
                    high as f32,
                    (sum / (b - a) as f64).sqrt() as f32,
                ]);
            }
        }
        assert_eq!(reference, expected);
        drop(first);
        let reopened = source();
        let backwards = reopened
            .columns(&points.into_iter().rev().collect::<Vec<_>>())
            .unwrap();
        assert!(reference.chunks(6).eq(backwards.chunks(6).rev()));
        assert!(reopened.columns(&[0., f64::NAN]).is_none());
        drop(reopened);
        std::fs::write(path.with_extension("ranges1"), b"partial").unwrap();
        assert_eq!(source().columns(&points).unwrap(), reference);
        bytes[100] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        let damaged = source();
        assert_eq!(damaged.coverage(1, 1), (1, 1));
        assert!(damaged.columns(&points).is_none());
        assert!(damaged
            .columns(&[PAGE as f64, (PAGE + 13) as f64])
            .is_some());
    }
}
