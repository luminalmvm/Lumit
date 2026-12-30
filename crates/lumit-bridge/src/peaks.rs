//! The session's waveform peak cache (docs/09-AUDIO.md §4).
//!
//! # In plain terms
//!
//! Drawing a waveform means summarising the sound, and summarising it means
//! decoding the whole track — seconds of work for a long file. That is fine
//! once, and unacceptable once per zoom step, so the summary
//! ([`lumit_audio::peaks::PeakPyramid`], which holds every zoom level at once)
//! is built the first time a lane asks for a file. It is then kept twice
//! over: in memory while Lumit runs, and as a small **peak file** beside the
//! file's frame index, so the next run, and this one after the memory has
//! moved on to other files, reads it back in a millisecond instead of
//! decoding the file again. A timeline showing three hundred sources is three
//! hundred small reads.
//!
//! The memory is keyed by **file path**, not by layer or by item: two layers
//! cut from the same music summarise it once between them, which is exactly
//! the case a music video hits on every cut. With the path goes which of the
//! file's audio streams are summarised, since two layers that sound different
//! streams of one recording draw different waves. It is bounded by bytes, and the
//! least recently asked-for entry is dropped when a new one will not fit
//! (docs/14 §5, budgeted allocations).
//!
//! Reads and writes hold the cache lock briefly. A cold source has its own
//! build lock, so a timeline split into several clips shares one decode while
//! unrelated sources can still build in parallel.

#[cfg(feature = "media")]
use lumit_media::audio::SoundSource;
#[cfg(feature = "media")]
use std::sync::{Arc, Mutex, OnceLock, Weak};

#[cfg(feature = "media")]
use lumit_audio::peaks::PeakPyramid;

/// The rate every source is summarised at. The peaks are a picture, not a
/// signal path, so one rate for all of them keeps the buckets comparable
/// between a 44.1 kHz song and a 48 kHz camera track.
#[cfg(feature = "media")]
pub(crate) const PEAK_RATE: u32 = lumit_render::mix::waveform::RATE;

/// How many sources' summaries to keep in memory at once. The byte ceiling is
/// the one that binds; this only bounds the list a look-up walks.
#[cfg(feature = "media")]
const MAX_ENTRIES: usize = 512;

/// The cache's memory ceiling.
///
/// A summary is small — about 0.2 bytes per sample, so a five-minute song costs
/// under 3 MB. What costs is the **mono sample copy** a short source keeps
/// beside it, which is what a fully zoomed lane draws from
/// (`lumit_audio::peaks::SAMPLE_KEEP_SECONDS`): 96 KB a second, so a
/// five-minute song is about 29 MB and the ten-minute ceiling is about 58 MB.
/// A pyramid holds that copy when it was built in this run, or once a lane
/// has zoomed right in on it; one read back from its peak file holds the
/// summary alone. This budget therefore holds two long songs with their
/// samples, or the summaries of an hour and a half of footage, and evicts the
/// least recently asked-for past that. It is deliberately a *byte* budget
/// rather than a count, because the count says nothing about the cost.
#[cfg(feature = "media")]
const MAX_BYTES: usize = 96 * 1024 * 1024;

#[cfg(feature = "media")]
struct PeakEntry {
    sound: SoundSource,
    pyramid: Arc<PeakPyramid>,
    used: u64,
}

#[cfg(feature = "media")]
#[derive(Default)]
struct PeakCache {
    entries: Vec<PeakEntry>,
    tick: u64,
}

#[cfg(feature = "media")]
fn cache() -> &'static Mutex<PeakCache> {
    static CACHE: OnceLock<Mutex<PeakCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(PeakCache::default()))
}

#[cfg(feature = "media")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picture {
    Mixed,
    Sides,
    Spectrum,
}

#[cfg(feature = "media")]
fn peak_build_lock(sound: &SoundSource, picture: Picture) -> Option<Arc<Mutex<()>>> {
    type Builds = Vec<(SoundSource, Picture, Weak<Mutex<()>>)>;
    static BUILDS: OnceLock<Mutex<Builds>> = OnceLock::new();
    let mut builds = BUILDS.get_or_init(Mutex::default).lock().ok()?;
    builds.retain(|(_, _, lock)| lock.strong_count() > 0);
    if let Some(lock) = builds
        .iter()
        .find(|(source, kind, _)| source == sound && *kind == picture)
        .and_then(|(_, _, lock)| lock.upgrade())
    {
        return Some(lock);
    }
    let lock = Arc::new(Mutex::new(()));
    builds.push((sound.clone(), picture, Arc::downgrade(&lock)));
    Some(lock)
}

#[cfg(feature = "media")]
fn cached_pyramid(sound: &SoundSource) -> Option<Arc<PeakPyramid>> {
    let mut held = cache().lock().ok()?;
    held.tick = held.tick.wrapping_add(1);
    let tick = held.tick;
    let entry = held.entries.iter_mut().find(|e| e.sound == *sound)?;
    entry.used = tick;
    let pyramid = Arc::clone(&entry.pyramid);
    // A close view can load samples and increase the pyramid's footprint.
    held.trim(sound);
    Some(pyramid)
}

/// This sound's summary: from memory, else from its peak file, else built by
/// decoding the file through once (a stretch at a time, never the whole of
/// it in hand) and written to a peak file for next time. `None` when the file
/// cannot be decoded (a missing path, a video with no audio stream), which a
/// lane draws as no waveform at all rather than as an error.
#[cfg(feature = "media")]
pub(crate) fn pyramid_for(sound: &SoundSource) -> Option<Arc<PeakPyramid>> {
    if let Some(pyramid) = cached_pyramid(sound) {
        return Some(pyramid);
    }
    let build = peak_build_lock(sound, Picture::Mixed)?;
    let _build = build.lock().ok()?;
    if let Some(pyramid) = cached_pyramid(sound) {
        return Some(pyramid);
    }

    let pyramid = Arc::new(lumit_audio::peaks::load_or_build(
        sound,
        PEAK_RATE,
        lumit_project::media_index_dir().as_deref(),
    )?);

    if let Ok(mut held) = cache().lock() {
        held.tick = held.tick.wrapping_add(1);
        let tick = held.tick;
        held.entries.retain(|e| e.sound != *sound);
        held.entries.push(PeakEntry {
            sound: sound.clone(),
            pyramid: Arc::clone(&pyramid),
            used: tick,
        });
        held.trim(sound);
    }
    Some(pyramid)
}

/// A sound's left and right summaries, or `None` for a mono sound, kept apart
/// from the mixed ones and asked for only by a lane that draws them stacked.
/// The answer is kept either way, so a mono file is decoded once to find out.
#[cfg(feature = "media")]
pub(crate) fn channel_pyramids_for(sound: &SoundSource) -> Option<Arc<[PeakPyramid; 2]>> {
    let cache = channels_cache();
    let cached = || {
        cache
            .lock()
            .ok()?
            .iter()
            .find(|(s, _)| s == sound)
            .map(|(_, p)| p.clone())
    };
    if let Some(pyramids) = cached() {
        return pyramids;
    }
    let build = peak_build_lock(sound, Picture::Sides)?;
    let _build = build.lock().ok()?;
    if let Some(pyramids) = cached() {
        return pyramids;
    }
    let built = lumit_audio::stereo_peaks::load_or_build_channels(
        sound,
        PEAK_RATE,
        lumit_project::media_index_dir().as_deref(),
    )
    .map(Arc::new);
    if let Ok(mut held) = cache.lock() {
        held.retain(|(s, _)| s != sound);
        held.push((sound.clone(), built.clone()));
        // Oldest out, past half the mixed cache's budget.
        let bytes = |held: &Held| -> usize {
            held.iter()
                .flat_map(|(_, p)| p.iter().flat_map(|both| both.iter()))
                .map(PeakPyramid::bytes)
                .sum()
        };
        while held.len() > 1 && (held.len() > MAX_ENTRIES || bytes(&held) > MAX_BYTES / 2) {
            held.remove(0);
        }
    }
    built
}

#[cfg(feature = "media")]
type Held = Vec<(SoundSource, Option<Arc<[PeakPyramid; 2]>>)>;

#[cfg(feature = "media")]
fn channels_cache() -> &'static Mutex<Held> {
    static CHANNELS: OnceLock<Mutex<Held>> = OnceLock::new();
    CHANNELS.get_or_init(Mutex::default)
}

#[cfg(feature = "media")]
impl PeakCache {
    /// Drop the stalest entries until both budgets are met again, never the
    /// one for `keep`: it was just asked for, and on a machine where one file
    /// alone breaks the budget, dropping it would mean fetching it again on
    /// the very next paint.
    fn trim(&mut self, keep: &SoundSource) {
        while self.entries.len() > MAX_ENTRIES
            || self
                .entries
                .iter()
                .map(|e| e.pyramid.bytes())
                .sum::<usize>()
                > MAX_BYTES
        {
            let Some(stalest) = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.sound != *keep)
                .min_by_key(|(_, e)| e.used)
                .map(|(i, _)| i)
            else {
                break;
            };
            self.entries.remove(stalest);
        }
    }
}

/// The spectrogram cache's own byte ceiling: ~4.5 KB/s means a five-minute
/// song is under 2 MB, so this holds every file a session plausibly opens.
#[cfg(feature = "media")]
const MAX_SPECTRA_BYTES: usize = 32 * 1024 * 1024;

#[cfg(feature = "media")]
const DECODE_FRAMES: usize = 1 << 16;

#[cfg(feature = "media")]
struct SpectraEntry {
    sound: SoundSource,
    grid: Arc<lumit_audio::spectra::Spectrogram>,
    used: u64,
}

#[cfg(feature = "media")]
#[derive(Default)]
struct SpectraCache {
    entries: Vec<SpectraEntry>,
    tick: u64,
}

#[cfg(feature = "media")]
fn spectra_cache() -> &'static Mutex<SpectraCache> {
    static CACHE: OnceLock<Mutex<SpectraCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SpectraCache::default()))
}

#[cfg(feature = "media")]
fn cached_spectrogram(sound: &SoundSource) -> Option<Arc<lumit_audio::spectra::Spectrogram>> {
    let mut held = spectra_cache().lock().ok()?;
    held.tick = held.tick.wrapping_add(1);
    let tick = held.tick;
    let entry = held.entries.iter_mut().find(|e| e.sound == *sound)?;
    entry.used = tick;
    Some(Arc::clone(&entry.grid))
}

/// This sound's spectrogram, decoding and building it on the first ask —
/// the same look-up/decode/store discipline as [`pyramid_for`], with the
/// same rule about the lock: never held across the decode (docs/14 §3).
#[cfg(feature = "media")]
pub(crate) fn spectrogram_for(
    sound: &SoundSource,
) -> Option<Arc<lumit_audio::spectra::Spectrogram>> {
    if let Some(grid) = cached_spectrogram(sound) {
        return Some(grid);
    }
    let build = peak_build_lock(sound, Picture::Spectrum)?;
    let _build = build.lock().ok()?;
    if let Some(grid) = cached_spectrogram(sound) {
        return Some(grid);
    }

    let mut reader = lumit_media::audio::SoundReader::open(sound, PEAK_RATE).ok()?;
    let mut builder = lumit_audio::spectra::SpectrogramBuilder::new(PEAK_RATE);
    let mut at = 0u64;
    loop {
        let (chunk, _) = reader.read(at, DECODE_FRAMES, true).ok()?;
        if chunk.is_empty() {
            break;
        }
        at += (chunk.len() / 2) as u64;
        builder.push(&chunk);
    }
    let grid = Arc::new(builder.finish());
    if grid.is_empty() {
        return None;
    }

    if let Ok(mut held) = spectra_cache().lock() {
        held.tick = held.tick.wrapping_add(1);
        let tick = held.tick;
        held.entries.retain(|e| e.sound != *sound);
        held.entries.push(SpectraEntry {
            sound: sound.clone(),
            grid: Arc::clone(&grid),
            used: tick,
        });
        while held.entries.len() > MAX_ENTRIES
            || held.entries.iter().map(|e| e.grid.bytes()).sum::<usize>() > MAX_SPECTRA_BYTES
        {
            let Some(stalest) = held
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.used)
                .map(|(i, _)| i)
            else {
                break;
            };
            if held.entries.len() <= 1 {
                break;
            }
            held.entries.remove(stalest);
        }
    }
    Some(grid)
}

/// Forget everything summarised so far — peaks and spectrograms both. Called
/// when a project closes: the next project's files are different files, and a
/// stale entry is memory held for nothing.
pub(crate) fn clear() {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    crate::wave_tiles::clear();
    #[cfg(feature = "media")]
    if let Ok(mut held) = cache().lock() {
        held.entries.clear();
    }
    #[cfg(feature = "media")]
    if let Ok(mut held) = spectra_cache().lock() {
        held.entries.clear();
    }
    #[cfg(feature = "media")]
    if let Ok(mut held) = channels_cache().lock() {
        held.clear();
    }
}

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A file that is not one answers "no peaks" rather than panicking, and
    /// nothing is cached for it — the next ask must be free to try again once
    /// the media is relinked.
    #[test]
    fn an_unreadable_file_caches_nothing() {
        clear();
        let gone = SoundSource::file("/definitely/not/a/file.wav");
        assert!(pyramid_for(&gone).is_none());
        let held = cache().lock().unwrap();
        assert!(held.entries.is_empty());
    }

    fn write_noise(path: &std::path::Path, seconds: u32) {
        let frames = seconds * PEAK_RATE;
        let bytes = frames * 2;
        let mut wav: Vec<u8> = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
        wav.extend(
            [PEAK_RATE, PEAK_RATE * 2]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        );
        wav.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.extend((0..frames).flat_map(|i| (i.wrapping_mul(7_919) as i16 / 4).to_le_bytes()));
        std::fs::write(path, wav).unwrap();
    }

    #[test]
    fn lanes_asking_for_one_spectrogram_at_once_share_it() {
        let dir = tempfile::tempdir().unwrap();
        let shared = (0..4).any(|n| {
            let path = dir.path().join(format!("{n}.wav"));
            write_noise(&path, 5);
            let sound = SoundSource::file(&path);
            let start = std::sync::Barrier::new(4);
            let grids: Vec<_> = std::thread::scope(|scope| {
                let ask = || {
                    start.wait();
                    spectrogram_for(&sound).unwrap()
                };
                let lanes: Vec<_> = (0..4).map(|_| scope.spawn(ask)).collect();
                lanes.into_iter().map(|lane| lane.join().unwrap()).collect()
            });
            assert!((grids[0].duration_seconds() - 5.0).abs() < 1e-3);
            grids.iter().all(|grid| Arc::ptr_eq(grid, &grids[0]))
        });
        assert!(shared, "each lane read the file for itself");
    }
}
