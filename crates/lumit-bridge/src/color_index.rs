use crate::timeline_cache::Generation;
use lumit_media::sequence::MediaSource;

const FRAMES: usize = 64;
const WIDTH: u32 = 24;

pub(super) fn identity(src: &MediaSource) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(resolved) = canonical_source(src) {
        return source_key(&resolved);
    }
    source_key(src)
}

#[cfg(not(target_arch = "wasm32"))]
fn canonical_source(src: &MediaSource) -> Option<MediaSource> {
    if src.sequence_fps.is_some() {
        return None;
    }
    let path = lumit_core::connections::target(&src.path)?
        .canonicalize()
        .ok()?;
    if path.extension() != src.path.extension() {
        return None;
    }
    Some(MediaSource {
        path,
        ..src.clone()
    })
}

fn source_key(src: &MediaSource) -> String {
    blake3::hash(format!("{src:?}").as_bytes())
        .to_hex()
        .to_string()
}

pub(super) fn info(src: &MediaSource, _epoch: Generation) -> Option<(String, f64, u32)> {
    let key = identity(src);
    #[cfg(not(target_arch = "wasm32"))]
    let descriptor = src.stamp.as_ref().and_then(|_| {
        lumit_project::media_index_dir().map(|dir| {
            dir.join(crate::timeline_cache::COLOURS)
                .join(format!("{key}.info1"))
        })
    });
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((rate, frames)) = descriptor.as_deref().and_then(native::read_descriptor) {
        return Some((key, rate, frames));
    }
    let probe = crate::probe::ensure_probed(src)?;
    let rate = probe.video.as_ref()?.fps();
    let rate = if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    };
    #[cfg(not(target_arch = "wasm32"))]
    if !lumit_media::reads_own(src) {
        let frames = native::frame_count(src, &key)?;
        if let Some(path) = descriptor {
            _epoch.write(|| native::save_descriptor(&path, rate, frames));
        }
        return Some((key, rate, frames));
    }
    let frames = if probe.runs_as_video() {
        (probe.duration_seconds * rate).round().max(1.0) as u32
    } else {
        1
    };
    Some((key, rate, frames))
}

fn frame_colour(rgba: &[u8]) -> u32 {
    let mut sums = [0u64; 3];
    let mut weight = 0u64;
    for pixel in rgba.chunks_exact(4) {
        let alpha = u64::from(pixel[3]);
        weight += alpha;
        for (sum, &channel) in sums.iter_mut().zip(pixel) {
            *sum += u64::from(channel) * alpha;
        }
    }
    if weight == 0 {
        return 0;
    }
    let [r, g, b] = sums.map(|sum| ((sum + weight / 2) / weight) as u32);
    0xff000000 | (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod color_tests {
    use super::frame_colour;
    #[test]
    fn frame_colour_weights_all_visible_pixels() {
        let rgba = [
            250, 8, 10, 255, 248, 12, 14, 255, 0, 0, 255, 255, 0, 0, 255, 0,
        ];
        assert_eq!(frame_colour(&rgba), 0xffa6075d);
        assert_eq!(frame_colour(&[255, 0, 0, 128, 0, 0, 255, 64]), 0xffaa0055);
        assert_eq!(frame_colour(&[0, 255, 0, 0]), 0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod native {
    use super::*;
    use lumit_media::decode::thumbnail::ThumbnailDecoder;
    use std::collections::VecDeque;
    use std::fs::{File, OpenOptions};
    use std::io::{BufReader, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    pub(super) fn read_descriptor(path: &Path) -> Option<(f64, u32)> {
        let mut bytes = [0; 44];
        File::open(path).ok()?.read_exact(&mut bytes).ok()?;
        if blake3::hash(&bytes[..12]).as_bytes() != &bytes[12..] {
            return None;
        }
        let rate = f64::from_le_bytes(bytes[..8].try_into().ok()?);
        let frames = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
        (rate.is_finite() && rate > 0.0 && frames > 0).then_some((rate, frames))
    }

    pub(super) fn save_descriptor(path: &Path, rate: f64, frames: u32) {
        let mut bytes = Vec::from(rate.to_le_bytes());
        bytes.extend_from_slice(&frames.to_le_bytes());
        bytes.extend_from_slice(blake3::hash(&bytes).as_bytes());
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_ok() {
                let _ = std::fs::write(path, bytes);
            }
        }
    }

    pub(super) fn frame_count(src: &MediaSource, key: &str) -> Option<u32> {
        static COUNTS: std::sync::Mutex<VecDeque<(String, u32)>> =
            std::sync::Mutex::new(VecDeque::new());
        if let Some((_, count)) = COUNTS.lock().ok()?.iter().find(|(k, _)| k == key) {
            return Some(*count);
        }
        let index = lumit_render::media_index::load_or_build_index(src).ok()?;
        let count = u32::try_from(index.frame_count()).ok().filter(|n| *n > 0)?;
        let mut counts = COUNTS.lock().ok()?;
        if counts.len() >= 64 {
            counts.pop_front();
        }
        counts.push_back((key.to_owned(), count));
        Some(count)
    }

    const BODY: usize = 1 + 4 * FRAMES;
    const SLOT: usize = BODY + 32;
    const MEAN_COLOUR: u8 = 0x80;

    fn cached(path: &Path, page: u32, pages: u32) -> Option<Vec<u32>> {
        let mut file = File::open(path).ok()?;
        file.seek(SeekFrom::Start(u64::from(page) * SLOT as u64))
            .ok()?;
        let mut reader = BufReader::with_capacity((pages as usize * SLOT).min(64 * 1024), file);
        let mut colors = Vec::new();
        let mut slot = [0; SLOT];
        for _ in 0..pages {
            if reader.read_exact(&mut slot).is_err() {
                break;
            }
            let Some(count) = slot[0].checked_sub(MEAN_COLOUR).map(usize::from) else {
                break;
            };
            if !(1..=FRAMES).contains(&count)
                || blake3::hash(&slot[..BODY]).as_bytes() != &slot[BODY..]
            {
                break;
            }
            colors.extend(
                slot[1..1 + 4 * count]
                    .chunks_exact(4)
                    .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])),
            );
            if count < FRAMES {
                break;
            }
        }
        (!colors.is_empty()).then_some(colors)
    }

    fn save(path: &Path, page: u32, colors: &[u32]) -> std::io::Result<()> {
        let mut slot = [0; SLOT];
        slot[0] = MEAN_COLOUR | colors.len() as u8;
        for (dest, color) in slot[1..BODY].chunks_exact_mut(4).zip(colors) {
            dest.copy_from_slice(&color.to_le_bytes());
        }
        let hash = blake3::hash(&slot[..BODY]);
        slot[BODY..].copy_from_slice(hash.as_bytes());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.seek(SeekFrom::Start(u64::from(page) * SLOT as u64))?;
        file.write_all(&slot)
    }

    struct CacheFiles {
        primary: Option<PathBuf>,
        older: Vec<PathBuf>,
    }

    impl CacheFiles {
        fn for_source(src: &MediaSource, dir: Option<PathBuf>) -> (String, Self) {
            let resolved = canonical_source(src);
            let key = source_key(resolved.as_ref().unwrap_or(src));
            let primary = dir.as_ref().map(|dir| dir.join(&key));
            let mut older = Vec::new();
            if let (Some(dir), Some(resolved)) = (&dir, resolved) {
                let mut consider = |path: PathBuf| {
                    let old = source_key(&MediaSource {
                        path,
                        ..src.clone()
                    });
                    let file = dir.join(&old);
                    if old != key && !older.contains(&file) && file.is_file() {
                        older.push(file);
                    }
                };
                consider(src.path.clone());
                #[cfg(windows)]
                if let Some(verbatim) = resolved.path.to_str().and_then(|p| p.strip_prefix(r"\\?\"))
                {
                    let ordinary = verbatim
                        .strip_prefix(r"UNC\")
                        .map_or_else(|| verbatim.to_owned(), |share| format!(r"\\{share}"));
                    if Path::new(&ordinary).canonicalize().ok().as_ref() == Some(&resolved.path) {
                        consider(ordinary.clone().into());
                        consider(ordinary.replace('\\', "/").into());
                    }
                }
                #[cfg(not(windows))]
                let _ = resolved;
            }
            if let (Some(file), Some(first)) = (&primary, older.first()) {
                if !file.exists() && std::fs::hard_link(first, file).is_ok() {
                    older.remove(0);
                }
            }
            (key, Self { primary, older })
        }

        fn read(&self, page: u32, pages: u32) -> Option<Vec<u32>> {
            self.primary
                .iter()
                .chain(&self.older)
                .find_map(|file| cached(file, page, pages))
        }

        fn ending_at(&self, page: u32, pages: u32) -> Option<Vec<u32>> {
            let edge = self.read(page, 1)?;
            let mut count = pages.min(page.saturating_add(1));
            while count > 1 {
                if let Some(colors) = self.read(page - (count - 1), count) {
                    if colors.len().div_ceil(FRAMES) == count as usize {
                        return Some(colors);
                    }
                }
                count /= 2;
            }
            Some(edge)
        }

        fn write(&self, page: u32, colors: &[u32]) {
            if let Some(path) = &self.primary {
                let _ = save(path, page, colors);
            }
        }
    }

    struct Reader {
        source: MediaSource,
        decoder: Option<ThumbnailDecoder>,
        frames: usize,
    }

    impl Reader {
        fn open(source: MediaSource, epoch: Generation) -> Option<Self> {
            let decoder = if lumit_media::reads_own(&source) {
                None
            } else {
                let index = lumit_render::media_index::load_or_build_index(&source).ok()?;
                Some(ThumbnailDecoder::open(&source, index, WIDTH).ok()?)
            };
            let frames = match &decoder {
                Some(d) => d.frame_count(),
                None => info(&source, epoch)?.2 as usize,
            };
            Some(Self {
                source,
                decoder,
                frames,
            })
        }

        fn accelerated(&self) -> bool {
            self.decoder
                .as_ref()
                .is_some_and(ThumbnailDecoder::hardware_resized)
        }

        fn page(&mut self, page: u32) -> Option<Vec<u32>> {
            let start = (page as usize).checked_mul(FRAMES)?;
            if start >= self.frames {
                return None;
            }
            let frames = start..self.frames.min(start.saturating_add(FRAMES));
            if let Some(reader) = &mut self.decoder {
                let mut colors = Vec::with_capacity(frames.len());
                reader
                    .for_frames(frames, |image| {
                        colors.push(frame_colour(&crate::media::srgb8(image)));
                    })
                    .ok()?;
                return Some(colors);
            }
            frames
                .map(|frame| {
                    let image = lumit_media::read_own(&self.source, frame, Some(WIDTH))?.ok()?;
                    Some(frame_colour(&crate::media::srgb8(image)))
                })
                .collect()
        }
    }

    type Run = (Vec<u32>, bool);

    pub(crate) struct Decoder {
        readers: VecDeque<Reader>,
        next_decode: Instant,
        location: Option<(MediaSource, Generation, String, CacheFiles)>,
    }

    impl Default for Decoder {
        fn default() -> Self {
            Self {
                readers: VecDeque::new(),
                next_decode: Instant::now(),
                location: None,
            }
        }
    }

    impl Decoder {
        pub(crate) fn read(
            &mut self,
            src: MediaSource,
            epoch: Generation,
            key: &str,
            page: u32,
            pages: i32,
        ) -> Option<Run> {
            if !epoch.valid() {
                return None;
            }
            let pages = pages.clamp(-32768, 32768);
            let (_, _, expected, files) = match &self.location {
                Some(entry)
                    if entry.0 == src
                        && entry.1 == epoch
                        && entry.0.path.as_os_str() == src.path.as_os_str() =>
                {
                    entry
                }
                _ => {
                    let dir = lumit_project::media_index_dir()
                        .map(|dir| dir.join(crate::timeline_cache::COLOURS));
                    let (key, files) = epoch.write(|| CacheFiles::for_source(&src, dir))?;
                    self.location.insert((src.clone(), epoch, key, files))
                }
            };
            if expected != key {
                return None;
            }
            if pages == 0 {
                return Some((files.read(page, 256).unwrap_or_default(), false));
            }
            if pages < 0 {
                if let Some(colors) = files.ending_at(page, pages.unsigned_abs()) {
                    return Some((colors, false));
                }
            }
            if let Some(colors) = files.read(page, pages.max(1) as u32) {
                return Some((colors, false));
            }
            let mut reader = match self.readers.iter().position(|r| r.source == src) {
                Some(i) => self.readers.remove(i)?,
                None => Reader::open(src, epoch)?,
            };
            std::thread::sleep(self.next_decode.saturating_duration_since(Instant::now()));
            if !epoch.valid() {
                return None;
            }
            let start = Instant::now();
            let colors = reader.page(page)?;
            if reader.source.stamp != reader.source.refresh_stamp() {
                return None;
            }
            let took = start.elapsed();
            self.next_decode = Instant::now()
                + if reader.accelerated() {
                    (took / 5).min(Duration::from_millis(12))
                } else {
                    (took / 2).min(Duration::from_millis(100))
                };
            self.readers.push_back(reader);
            if self.readers.len() > 2 {
                self.readers.pop_front();
            }
            epoch.write(|| files.write(page, &colors))?;
            Some((colors, true))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn alternate_paths_reuse_existing_colors_but_other_interpretations_do_not(
        ) -> Result<(), Box<dyn std::error::Error>> {
            let temp = tempfile::tempdir()?;
            let dir = temp.path().to_path_buf();
            let original = dir.join("clip.mp4");
            File::create(&original)?;
            let alias = MediaSource {
                path: dir.join("./clip.mp4"),
                ..MediaSource::default()
            }
            .stamped();
            let resolved = canonical_source(&alias).ok_or("unresolved alias")?;
            let key = identity(&alias);
            assert_eq!(key, identity(&resolved));
            let old = dir.join(source_key(&alias));
            assert_ne!(old, dir.join(&key));
            let colors = [0xffedcb23, 0xff13adef];
            save(&old, 4, &colors)?;
            let (id, files) = CacheFiles::for_source(&alias, Some(dir.clone()));
            assert_eq!(id, key);
            assert_eq!(files.read(4, 1).ok_or("missing page")?, colors);
            let changed = MediaSource {
                render_pass: Some("emission".into()),
                ..alias.clone()
            };
            let (changed_id, other) = CacheFiles::for_source(&changed, Some(dir.clone()));
            assert_ne!(id, changed_id);
            assert_eq!(other.read(4, 1), None);
            let restamped = MediaSource {
                stamp: None,
                ..alias
            };
            assert_ne!(id, identity(&restamped));
            Ok(())
        }

        #[test]
        fn sparse_cache_preserves_frames_and_rejects_interrupted_writes(
        ) -> Result<(), Box<dyn std::error::Error>> {
            let path = std::env::temp_dir().join(uuid::Uuid::now_v7().to_string());
            let colors = [0xff123456, 0xff888888];
            save(&path, 70, &colors)?;
            assert_eq!(cached(&path, 0, 64), None);
            assert_eq!(cached(&path, 70, 64).as_deref(), Some(colors.as_slice()));
            let full = vec![0xffabcdef; FRAMES];
            save(&path, 68, &full)?;
            assert_eq!(cached(&path, 68, 64), Some(full.clone()));
            save(&path, 69, &full)?;
            let mut all = full.repeat(2);
            all.extend_from_slice(&colors);
            assert_eq!(cached(&path, 68, 64), Some(all));
            assert_eq!(cached(&path, 68, 1), Some(full.clone()));
            let mut f = OpenOptions::new().write(true).open(&path)?;
            f.seek(SeekFrom::Start(70 * SLOT as u64 + 1))?;
            f.write_all(&[0])?;
            assert_eq!(cached(&path, 70, 64), None);
            assert_eq!(cached(&path, 68, 64), Some(full.repeat(2)));
            drop(f);
            std::fs::remove_file(path)?;
            Ok(())
        }
    }
}
#[cfg(target_arch = "wasm32")]
pub(super) fn read(
    src: MediaSource,
    key: String,
    page: u32,
    pages: i32,
) -> Option<(Vec<u32>, bool)> {
    if key != identity(&src) {
        return None;
    }
    if pages == 0 {
        return Some((Vec::new(), false));
    }
    let start = page.checked_mul(FRAMES as u32)?;
    let frames = info(&src, Generation::now())?.2;
    (start..frames.min(start.saturating_add(FRAMES as u32)))
        .map(|n| {
            let image = crate::media::small_frame(&src, u64::from(n), WIDTH)?;
            Some(frame_colour(&crate::media::srgb8(image)))
        })
        .collect::<Option<Vec<_>>>()
        .map(|colors| (colors, true))
}
