//! Read arbitrary sample intervals directly from the canonical 64-sample cells.
//! The optional sidecar contains only exact aggregate statistics. The source
//! cells stay in the original shard and every zoom uses the same range query.
use super::{source_key, PeakFile, SoundSource, BLOCK, PAGE, SHARD_PAGES};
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
const SLOT: usize = 128 + CELLS * CELL_BYTES;
const MAX_SHARD: usize = SLOT * SHARD_PAGES as usize;

enum Storage {
    Owned(Vec<u8>),
    #[cfg(windows)]
    Mapped {
        mapping: memmap2::Mmap,
        _guard: std::fs::File,
    },
}
impl Storage {
    fn open(path: &Path, _complete_before: bool) -> Option<Self> {
        #[cfg(windows)]
        if _complete_before {
            use std::os::windows::fs::OpenOptionsExt;
            // Windows denies both existing and future write handles while this
            // guard is open. An actively written shard uses an owned copy.
            if let Ok(guard) = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1 | 4)
                .open(path)
            {
                let len = guard.metadata().ok()?.len();
                if len == 0 || len > MAX_SHARD as u64 {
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
        if size == 0 || size > MAX_SHARD {
            return None;
        }
        let mut bytes = Vec::with_capacity(size);
        file.take(MAX_SHARD as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() <= MAX_SHARD).then_some(Self::Owned(bytes))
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
// Same fixed-int bincode header as PackedPage, up to the Vec's element count.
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
    channels: usize,
    scale: f64,
    terminal: bool,
}
impl Page {
    fn parse(slot: &[u8], slot_start: usize, verify: bool) -> Option<Self> {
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
            || cells != (h.frames as usize).div_ceil(BLOCK)
            || !h.scale.is_finite()
            || h.scale <= 0.
            || start + cells * CELL_BYTES != payload.len()
        {
            return None;
        }
        Some(Self {
            offset: slot_start + 36 + start,
            cells,
            channels: h.channels.into(),
            scale: f64::from(h.scale) / 32767.,
            terminal: h.frames < PAGE as u32,
        })
    }

    fn cell(&self, bytes: &[u8], index: usize, c: usize) -> Stats {
        if index >= self.cells {
            return Stats {
                low: 0,
                high: 0,
                squares: 0,
            };
        }
        let pos = self.offset + index * CELL_BYTES + c * 2;
        let get = |o| i16::from_le_bytes([bytes[pos + o], bytes[pos + o + 1]]);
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

fn read_groups(path: &Path, key: &blake3::Hash) -> Option<Vec<Groups>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(256 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let payload = bytes.get(64..)?;
    if bytes.get(..32)? != key.as_bytes() || bytes.get(32..64)? != blake3::hash(payload).as_bytes()
    {
        return None;
    }
    let groups: Vec<Groups> = bincode::options()
        .with_fixint_encoding()
        .with_limit(256 * 1024)
        .deserialize(payload)
        .ok()?;
    (groups.len() <= SHARD_PAGES as usize
        && groups
            .iter()
            .all(|g| g.len() == CELLS / GROUP + 1 || g.is_empty()))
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
    fn open(path: &Path) -> Option<Self> {
        let sidecar = path.with_extension("ranges1");
        let storage = Storage::open(path, sidecar.is_file())?;
        let bytes = storage.bytes();
        let key = blake3::hash(bytes);
        let saved = read_groups(&sidecar, &key);
        let pages: Vec<_> = bytes
            .chunks(SLOT)
            .enumerate()
            .map(|(i, slot)| {
                Page::parse(
                    slot,
                    i * SLOT,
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
                    let mut groups = vec![[Stats::default(); 2]; CELLS / GROUP + 1];
                    for i in 0..CELLS {
                        for c in 0..p.channels {
                            groups[i / GROUP][c].add(p.cell(bytes, i, c), 1);
                        }
                    }
                    for i in 0..CELLS / GROUP {
                        let part = groups[i];
                        for c in 0..p.channels {
                            groups[CELLS / GROUP][c].add(part[c], 1);
                        }
                    }
                    groups
                })
                .collect();
            if complete {
                let _ = save_groups(&sidecar, &key, &groups);
            }
            groups
        };
        // Release the deny-write handle on incomplete shards so background
        // analysis can continue adding pages while this window is displayed.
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
    pub(crate) fn for_samples(sound: &SoundSource, samples: &[f64]) -> Option<Self> {
        if !(2..=32769).contains(&samples.len()) {
            return None;
        }
        let mut first = u32::MAX;
        let mut last = 0;
        for pair in samples.windows(2) {
            if pair
                .iter()
                .any(|v| !v.is_finite() || !(0.0..1e16).contains(v))
            {
                return None;
            }
            let a = pair[0].min(pair[1]).floor() as u64;
            let b = ((pair[0].max(pair[1]) - 1e-8).ceil() as u64).max(a + 1);
            first = first.min(u32::try_from(a / PAGE as u64).ok()?);
            last = last.max(u32::try_from((b - 1) / PAGE as u64).ok()?);
        }
        Self::open(sound, first, last)
    }

    pub(crate) fn open(sound: &SoundSource, first: u32, last: u32) -> Option<Self> {
        if last < first || last - first > 65536 {
            return None;
        }
        // A new import usually has a prefix on disk. Let its page scheduler
        // continue immediately instead of opening that entire prefix again.
        let mut peaks = PeakFile::new(sound, 1);
        peaks.payload_size(u64::from(last))?;
        peaks.payload_size(u64::from(first))?;
        let base = lumit_project::media_index_dir()?
            .join(crate::timeline_cache::WAVEFORMS)
            .join(source_key(sound)?);
        let begin = first / SHARD_PAGES as u32;
        // Clips, panels and trims can share the same source shard.
        static LIVE: OnceLock<Mutex<HashMap<PathBuf, Weak<Shard>>>> = OnceLock::new();
        let live = LIVE.get_or_init(Default::default);
        let end = last / SHARD_PAGES as u32;
        static OPENING: [Mutex<()>; 16] = [const { Mutex::new(()) }; 16];
        let load = |id: u32| {
            let _guard = OPENING[id as usize % OPENING.len()].lock().ok()?;
            let path = base.with_extension(format!("1-{id}.peaks"));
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
                .get(&path)
                .and_then(Weak::upgrade)
                .filter(|s| covers(s));
            let shard = if let Some(hit) = hit {
                hit
            } else {
                let loaded = Arc::new(Shard::open(&path)?);
                if !covers(&loaded) {
                    return None;
                }
                let mut map = live.lock().ok()?;
                map.retain(|_, s| s.strong_count() > 0);
                map.insert(path, Arc::downgrade(&loaded));
                loaded
            };
            Some(shard)
        };
        // Bound simultaneous disk reads across panels and overlapping clips.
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

    pub(crate) fn columns(&self, edges: &[f64]) -> Option<Vec<f32>> {
        if !(2..=32769).contains(&edges.len())
            || edges
                .iter()
                .any(|v| !v.is_finite() || !(0.0..1e16).contains(v))
        {
            return None;
        }
        let mut out = Vec::with_capacity((edges.len() - 1) * 6);
        for pair in edges.windows(2) {
            let mut at = pair[0].min(pair[1]).floor() as u64;
            let end = ((pair[0].max(pair[1]) - 1e-8).ceil() as u64).max(at + 1);
            let weight = (end - at) as f64;
            let mut low = [f64::INFINITY; 2];
            let mut high = [f64::NEG_INFINITY; 2];
            let mut energy = [0.; 2];
            let mut channels = 0;
            while at < end {
                let page = (at / PAGE as u64).checked_sub(u64::from(self.first))?;
                let shard = self.shards.get(usize::try_from(page / SHARD_PAGES).ok()?)?;
                let j = (page % SHARD_PAGES) as usize;
                let p = shard.pages.get(j)?.as_ref()?;
                if channels != 0 && channels != p.channels {
                    return None;
                }
                channels = p.channels;
                let groups = &shard.groups[j];
                let local = (at % PAGE as u64) as usize;
                let stop = local + ((end - at).min((PAGE - local) as u64) as usize);
                let mut i = local;
                let mut sums = [Stats::default(); 2];
                while i < stop {
                    let (step, group) = if i == 0 && stop == PAGE {
                        (PAGE, Some(CELLS / GROUP))
                    } else if i % (GROUP * BLOCK) == 0 && i + GROUP * BLOCK <= stop {
                        (GROUP * BLOCK, Some(i / (GROUP * BLOCK)))
                    } else {
                        ((stop - i).min(BLOCK - i % BLOCK), None)
                    };
                    for c in 0..channels {
                        if let Some(g) = group {
                            sums[c].add(groups[g][c], BLOCK as i64);
                        } else {
                            sums[c].add(p.cell(shard.storage.bytes(), i / BLOCK, c), step as i64);
                        }
                    }
                    i += step;
                }
                for c in 0..channels {
                    low[c] = low[c].min(f64::from(sums[c].low) * p.scale);
                    high[c] = high[c].max(f64::from(sums[c].high) * p.scale);
                    energy[c] += sums[c].squares as f64 * p.scale * p.scale;
                }
                at += (stop - local) as u64;
            }
            for c in 0..channels {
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
        bytes.resize(SLOT, 0);
        bytes.extend(slot(13, 13));
        std::fs::write(&path, &bytes).unwrap();
        let source = || SourceRange {
            first: 0,
            shards: vec![Arc::new(Shard::open(&path).unwrap())],
        };
        let first = source();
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
        // Damaged helpers are derived again. A damaged canonical page is
        // never drawn, even if an old aggregate for its position exists.
        std::fs::write(path.with_extension("ranges1"), b"partial").unwrap();
        assert_eq!(source().columns(&points).unwrap(), reference);
        bytes[100] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        let damaged = source();
        assert!(damaged.columns(&points).is_none());
        assert!(damaged
            .columns(&[PAGE as f64, (PAGE + 13) as f64])
            .is_some());
    }
}
