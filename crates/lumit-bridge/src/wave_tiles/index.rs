//! Sparse, source-clock peak files. Each bounded shard holds 64 independently
//! checked pages, so a seek can fill a distant window without decoding gaps.
//! An interrupted or concurrent write fails its checksum and is rebuilt.

use super::{Envelope, SoundSource, Summary, BLOCK, PAGE, PEAK_RATE};
use bincode::Options;
use std::cell::OnceCell;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const SHARD_PAGES: u64 = 64;

// The content fingerprint is shared with the media index. Include the precise
// modification time and stream selection, as the in-memory audio key does.
fn source_key(sound: &SoundSource) -> Option<String> {
    static KEYS: OnceLock<Mutex<VecDeque<(SoundSource, String)>>> = OnceLock::new();
    let keys = KEYS.get_or_init(Mutex::default);
    if let Some((_, key)) = keys.lock().ok()?.iter().find(|(s, _)| s == sound) {
        return Some(key.clone());
    }
    let fp = lumit_media::Fingerprint::of(&sound.path).ok()?;
    let modified = std::fs::metadata(&sound.path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    if &SoundSource::streams_of(&sound.path, sound.streams()) != sound {
        return None;
    }
    let streams = sound
        .streams()
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join("-");
    let key = format!("{}-{modified}-{PEAK_RATE}-{streams}", fp.cache_key());
    let mut keys = keys.lock().ok()?;
    keys.push_back((sound.clone(), key.clone()));
    if keys.len() > 32 {
        keys.pop_front();
    }
    Some(key)
}

pub(super) struct PeakFile<'a> {
    sound: &'a SoundSource,
    bands: usize,
    base: OnceCell<Option<PathBuf>>,
    open: Option<(u64, bool, File)>,
}

impl<'a> PeakFile<'a> {
    pub(super) fn new(sound: &'a SoundSource, bands: usize) -> Self {
        Self {
            sound,
            bands,
            base: OnceCell::new(),
            open: None,
        }
    }

    // Fixed slots bound both the allocation and the largest sparse write.
    fn slot_size(&self) -> usize {
        128 + PAGE / BLOCK * self.bands * 18
    }

    fn seek(&mut self, index: u64, write: bool) -> Option<&mut File> {
        let shard = index / SHARD_PAGES;
        let at = (index % SHARD_PAGES) * self.slot_size() as u64;
        if !self
            .open
            .as_ref()
            .is_some_and(|(s, writable, _)| *s == shard && (!write || *writable))
        {
            let base = self
                .base
                .get_or_init(|| {
                    Some(
                        lumit_project::media_index_dir()?
                            .join(crate::timeline_cache::WAVEFORMS)
                            .join(source_key(self.sound)?),
                    )
                })
                .as_ref()?;
            let path = base.with_extension(format!("{}-{shard}.peaks", self.bands));
            let file = if write {
                std::fs::create_dir_all(path.parent()?).ok()?;
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(path)
                    .ok()?
            } else {
                File::open(path).ok()?
            };
            self.open = Some((shard, write, file));
        }
        let file = &mut self.open.as_mut()?.2;
        file.seek(SeekFrom::Start(at)).ok()?;
        Some(file)
    }

    // A background walk only needs to know which slots were written. A
    // foreground restore always verifies the digest before displaying a page.
    fn payload_size(&mut self, index: u64) -> Option<usize> {
        let limit = self.slot_size() - 36;
        let file = self.seek(index, false)?;
        let mut size = [0; 4];
        file.read_exact(&mut size).ok()?;
        let size = u32::from_le_bytes(size) as usize;
        (1..=limit).contains(&size).then_some(size)
    }

    fn packed(&mut self, index: u64) -> Option<PackedPage> {
        let limit = self.slot_size() - 36;
        let size = self.payload_size(index)?;
        let file = &mut self.open.as_mut()?.2;
        let mut check = [0; 32];
        file.read_exact(&mut check).ok()?;
        let mut bytes = vec![0; size];
        file.read_exact(&mut bytes).ok()?;
        if blake3::hash(&bytes).as_bytes() != &check {
            return None;
        }
        let packed: PackedPage = bincode::options()
            .with_fixint_encoding()
            .with_limit(limit as u64)
            .deserialize(&bytes)
            .ok()?;
        packed.valid(self.bands).then_some(packed)
    }

    pub(super) fn read(&mut self, index: u64) -> Option<Summary> {
        self.packed(index)?.unpack(index, self.bands)
    }

    pub(super) fn write(&mut self, index: u64, summary: &Summary) {
        if summary.blocks.is_empty() {
            return;
        }
        let packed = PackedPage::from_summary(summary, self.bands);
        let Ok(bytes) = bincode::serialize(&packed) else {
            return;
        };
        if bytes.len() > self.slot_size() - 36 {
            return;
        }
        let Some(file) = self.seek(index, true) else {
            return;
        };
        let mut record = Vec::with_capacity(bytes.len() + 36);
        record.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        record.extend_from_slice(blake3::hash(&bytes).as_bytes());
        record.extend_from_slice(&bytes);
        let _ = file.write_all(&record);
    }
}

// One permanent resolution, shared by all timeline scales. A page-wide
// scale keeps peaks above full scale and quiet recordings representable.
// Squared energy is stored as an amplitude, giving quiet signals the same
// absolute precision as the extrema. Frame counts come from the page extent.
#[derive(serde::Serialize, serde::Deserialize)]
struct PackedPage {
    channels: u8,
    frames: u32,
    duration: Option<u64>,
    scale: f32,
    cells: Vec<[i16; 9]>,
}

impl PackedPage {
    fn from_summary(summary: &Summary, bands: usize) -> Self {
        let peak = summary.blocks.iter().fold(0.0_f32, |p, e| {
            e.min.iter().chain(&e.max).fold(p, |p, v| p.max(v.abs()))
        });
        let scale = if peak > 0.0 { peak } else { 1.0 };
        let quantize = |v: f32| ((v / scale) * 32767.0).round() as i16;
        let mut cells = Vec::with_capacity(summary.blocks.len());
        for e in &summary.blocks {
            let mut cell = [0; 9];
            for c in 0..3 {
                cell[c] = quantize(e.min[c]);
                cell[3 + c] = quantize(e.max[c]);
                cell[6 + c] = quantize((e.squares[c] / e.count as f64).sqrt() as f32);
            }
            cells.push(cell);
        }
        Self {
            channels: summary.channels as u8,
            frames: summary
                .blocks
                .iter()
                .step_by(bands)
                .map(|e| e.count as u32)
                .sum(),
            duration: summary.duration,
            scale,
            cells,
        }
    }

    fn valid(&self, bands: usize) -> bool {
        let frames = self.frames as usize;
        (1..=PAGE).contains(&frames)
            && (1..=2).contains(&self.channels)
            && self.scale.is_finite()
            && self.scale > 0.0
            && self.cells.len() == frames.div_ceil(BLOCK) * bands
    }

    fn unpack(self, index: u64, bands: usize) -> Option<Summary> {
        let frames = self.frames as usize;
        let amplitude = |v| f32::from(v) / 32767.0 * self.scale;
        let blocks = self
            .cells
            .into_iter()
            .enumerate()
            .map(|(i, cell)| {
                let count = (frames - (i / bands) * BLOCK).min(BLOCK);
                let mut e = Envelope {
                    count,
                    ..Envelope::default()
                };
                for c in 0..3 {
                    e.min[c] = amplitude(cell[c]);
                    e.max[c] = amplitude(cell[3 + c]);
                    e.squares[c] = f64::from(amplitude(cell[6 + c])).powi(2) * count as f64;
                }
                e
            })
            .collect();
        Some(Summary {
            block: BLOCK,
            blocks,
            channels: self.channels.into(),
            duration: self.duration,
            eof: (frames < PAGE)
                .then_some(index.checked_mul(PAGE as u64)?.checked_add(frames as u64)?),
        })
    }
}

mod source;
pub(crate) use source::SourceRange;

fn append_range(bytes: &mut Vec<u8>, (lo, hi, squares): (i16, i16, i64), scale: f64) {
    for number in [
        f64::from(lo) * scale,
        f64::from(hi) * scale,
        squares as f64 * scale * scale,
    ] {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
}

/// Transfer existing quantized cells directly to the timeline. Each record
/// starts with channel count and amplitude scale (u32, f32), followed by
/// channel-major min/max/RMS i16 triples, padded to the full page at EOF.
/// The following f64 triples hold extrema and squared energy for each
/// 32-cell group and then each channel, in the same units as the UI queries.
pub(crate) fn cached_run(
    sound: &SoundSource,
    page: u32,
    pages: u32,
    background: bool,
) -> (u32, Vec<u8>) {
    let mut peaks = PeakFile::new(sound, 1);
    let mut bytes = Vec::new();
    let mut count = 0;
    for offset in 0..pages.min(256) {
        let at = u64::from(page) + u64::from(offset);
        if background {
            if peaks.payload_size(at).is_none() {
                break;
            }
        } else {
            let Some(packed) = peaks.packed(at) else {
                break;
            };
            bytes.extend_from_slice(&u32::from(packed.channels).to_le_bytes());
            bytes.extend_from_slice(&packed.scale.to_le_bytes());
            for c in 0..usize::from(packed.channels) {
                for cell in &packed.cells {
                    for v in [cell[c], cell[3 + c], cell[6 + c]] {
                        bytes.extend_from_slice(&v.to_le_bytes());
                    }
                }
                bytes.resize(bytes.len() + (PAGE / BLOCK - packed.cells.len()) * 6, 0);
            }
            let scale = f64::from(packed.scale) / 32767.0;
            let mut totals = Vec::with_capacity(usize::from(packed.channels) * 24);
            for c in 0..usize::from(packed.channels) {
                let mut whole = (i16::MAX, i16::MIN, 0_i64);
                for start in (0..PAGE / BLOCK).step_by(32) {
                    let mut group = (i16::MAX, i16::MIN, 0_i64);
                    for i in start..start + 32 {
                        let cell = packed.cells.get(i).copied().unwrap_or_default();
                        group.0 = group.0.min(cell[c]);
                        group.1 = group.1.max(cell[3 + c]);
                        group.2 += i64::from(cell[6 + c]).pow(2);
                    }
                    whole.0 = whole.0.min(group.0);
                    whole.1 = whole.1.max(group.1);
                    whole.2 += group.2;
                    append_range(&mut bytes, group, scale);
                }
                append_range(&mut totals, whole, scale);
            }
            bytes.extend(totals);
        }
        count += 1;
    }
    (count, bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn waveform_index_survives_reopening_and_rejects_incomplete_pages() {
        let dir = tempfile::tempdir().unwrap();
        let sound = SoundSource::streams_of(dir.path().join("fixture.wav"), &[1]);
        let open = |bands| {
            let file = PeakFile::new(&sound, bands);
            file.base.set(Some(dir.path().join("fixture"))).unwrap();
            file
        };
        let mut env = Envelope::default();
        env.push(&[-0.5, 0.25]);
        let summary = Summary {
            block: BLOCK,
            blocks: vec![env; 3],
            channels: 2,
            duration: Some(65 * PAGE as u64 + 1),
            eof: Some(65 * PAGE as u64 + 1),
        };
        open(3).write(65, &summary);
        let mut file = open(3);
        assert!(file.read(64).is_none());
        assert!(open(1).read(65).is_none());
        // The source has no backing audio file. Both zoom resolutions must
        // be served by exactly the same on-disk record.
        let generation = crate::wave_tiles::pages().lock().unwrap().generation;
        let mut reader = None;
        for width in [crate::wave_tiles::COARSE, BLOCK] {
            let page =
                crate::wave_tiles::load(&sound, 65, width, 3, &mut reader, generation, &mut file)
                    .unwrap();
            assert_eq!(page.summary.block, width);
            assert!((page.summary.blocks[0].min[0] + 0.5).abs() < 0.00002);
        }
        assert!(reader.is_none());
        let restored = file.read(65).unwrap();
        assert_eq!(restored.eof, summary.eof);
        for c in 0..3 {
            assert!((restored.blocks[2].squares[c] - env.squares[c]).abs() < 0.00002);
        }
        let shard = file.seek(65, true).unwrap();
        shard.seek(SeekFrom::Current(36)).unwrap();
        shard.write_all(&[0xff]).unwrap();
        assert!(open(3).read(65).is_none());
        file.write(65, &summary);
        assert!(open(3).read(65).is_some());
    }
}
