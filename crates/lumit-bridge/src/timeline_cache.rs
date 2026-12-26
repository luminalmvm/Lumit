use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock};

static EPOCH: AtomicU64 = AtomicU64::new(0);
static WRITERS: RwLock<()> = RwLock::new(());

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Generation(u64);

impl Generation {
    pub fn now() -> Self {
        Self(EPOCH.load(Ordering::Acquire))
    }
    #[cfg(feature = "media")]
    pub fn number(self) -> u64 {
        self.0
    }
    pub fn valid(self) -> bool {
        self.0.is_multiple_of(2) && self == Self::now()
    }
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    pub fn write<T>(self, store: impl FnOnce() -> T) -> Option<T> {
        let _guard = WRITERS.read().unwrap_or_else(PoisonError::into_inner);
        self.valid().then(store)
    }
}

pub(crate) struct Clearing;

impl Clearing {
    pub fn begin() -> io::Result<Self> {
        {
            let _guard = WRITERS.write().unwrap_or_else(PoisonError::into_inner);
            if !Generation::now().valid() {
                return Err(io::Error::from(io::ErrorKind::WouldBlock));
            }
            EPOCH.fetch_add(1, Ordering::AcqRel);
        }
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        crate::wave_tiles::clear();
        Ok(Self)
    }
}

impl Drop for Clearing {
    fn drop(&mut self) {
        EPOCH.fetch_add(1, Ordering::Release);
    }
}

use lumit_render::mix::waveform::DIRECTORY as WAVEFORMS;
pub(crate) const SPEECH: &str = "speech-audio-v1";
pub(crate) const COLOURS: &str = "frame-colors-v1";

fn belongs(folder: &str, path: &Path) -> bool {
    let extension = path.extension().and_then(|value| value.to_str());
    match folder {
        WAVEFORMS => matches!(
            extension,
            Some("peaks" | "ranges1" | lumit_audio::stream::checks::EXTENSION)
        ),
        SPEECH => {
            let length = match extension {
                Some("pcm") => 64,
                Some("part") => 32,
                _ => return false,
            };
            path.file_stem()
                .and_then(|v| v.to_str())
                .is_some_and(|key| {
                    key.len() == length && key.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        }
        COLOURS => {
            matches!(extension, None | Some("info1"))
                && path
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .is_some_and(|key| {
                        key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
        }
        _ => extension == Some("peak"),
    }
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_dir() && !is_link(&meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(not(any(test, target_arch = "wasm32")))]
const LIMIT: u64 = 8 << 30;

#[cfg(not(any(test, target_arch = "wasm32")))]
pub(crate) fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("lumit-timeline-cache".into())
            .spawn(|| lumit_project::media_index_dir().map(|root| trim(&root, LIMIT)));
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn trim(root: &Path, limit: u64) -> io::Result<()> {
    if !directory(root)? {
        return Ok(());
    }
    let mut kept = Vec::new();
    let mut total = 0u64;
    for folder in ["", WAVEFORMS, COLOURS, SPEECH] {
        let dir = root.join(folder);
        if !directory(&dir)? {
            continue;
        }
        for entry in fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !belongs(folder, &path) || !meta.is_file() || is_link(&meta) {
                continue;
            }
            let used = meta.modified().ok().max(meta.accessed().ok());
            total = total.saturating_add(meta.len());
            kept.push((used, meta.len(), path));
        }
    }
    if total <= limit {
        return Ok(());
    }
    kept.sort_unstable();
    for (_, size, path) in kept {
        if total <= limit {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
    Ok(())
}

type Usage = (u64, Option<(u64, u64)>);

#[cfg(unix)]
fn file_usage(_path: &Path, meta: &fs::Metadata) -> io::Result<Usage> {
    use std::os::unix::fs::MetadataExt;
    Ok((
        meta.blocks() * 512,
        (meta.nlink() > 1).then(|| (meta.dev(), meta.ino())),
    ))
}

#[cfg(windows)]
fn file_usage(path: &Path, _meta: &fs::Metadata) -> io::Result<Usage> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FileStandardInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_STANDARD_INFO,
    };
    let file = fs::File::open(path)?;
    let handle = HANDLE(file.as_raw_handle());
    let mut info = FILE_STANDARD_INFO::default();
    let mut identity = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the file owns the live handle and both output buffers have the requested type and size.
    unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileStandardInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )?;
        if info.NumberOfLinks > 1 {
            GetFileInformationByHandle(handle, &raw mut identity)?;
        }
    }
    let key = (info.NumberOfLinks > 1).then(|| {
        (
            u64::from(identity.dwVolumeSerialNumber),
            u64::from(identity.nFileIndexHigh) << 32 | u64::from(identity.nFileIndexLow),
        )
    });
    Ok((info.AllocationSize.max(0) as u64, key))
}

#[cfg(not(any(unix, windows)))]
fn file_usage(_path: &Path, meta: &fs::Metadata) -> io::Result<Usage> {
    Ok((meta.len(), None))
}

fn entry_bytes(path: &Path, clear: bool, links: &mut HashSet<(u64, u64)>) -> io::Result<u64> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || is_link(&meta) {
        return Ok(0);
    }
    let (size, key) = file_usage(path, &meta)?;
    if clear {
        fs::remove_file(path)?;
        return Ok(if key.is_none() { size } else { 0 });
    }
    Ok(if key.is_none_or(|key| links.insert(key)) {
        size
    } else {
        0
    })
}

pub(crate) fn visit(
    root: &Path,
    clear: bool,
    mut progress: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let mut bytes = 0u64;
    let mut links = HashSet::new();
    let mut last_update = std::time::Instant::now();
    let mut failed = None;
    if progress(0) && directory(root)? {
        for folder in ["", WAVEFORMS, COLOURS, SPEECH] {
            let dir = root.join(folder);
            if !directory(&dir)? {
                continue;
            }
            for entry in fs::read_dir(dir)? {
                if last_update.elapsed() >= std::time::Duration::from_millis(100) {
                    if !progress(bytes) {
                        return Ok(());
                    }
                    last_update = std::time::Instant::now();
                }
                let entry = entry?;
                let path = entry.path();
                if !belongs(folder, &path) {
                    continue;
                }
                match entry_bytes(&path, clear, &mut links) {
                    Ok(size) => bytes = bytes.saturating_add(size),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => failed = Some(error),
                }
            }
        }
    }
    if let Some(error) = failed {
        return Err(error);
    }
    progress(bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(root: &Path) -> io::Result<u64> {
        let mut bytes = 0;
        visit(root, false, |total| {
            bytes = total;
            true
        })?;
        Ok(bytes)
    }

    #[test]
    fn clear_keeps_seek_indexes_and_unrelated_files() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let speech = root.join(SPEECH);
        fs::create_dir(&speech)?;
        let pcm = speech.join(format!("{}.pcm", "c".repeat(64)));
        let unrelated = speech.join("recording.pcm");
        fs::write(&unrelated, [7; 100])?;
        let colours = root.join(COLOURS);
        let waves = root.join(WAVEFORMS);
        fs::create_dir(&colours)?;
        fs::create_dir(&waves)?;
        let strip = colours.join("a".repeat(64));
        let peaks = waves.join("source.1-0.peaks");
        for path in [
            &pcm,
            &strip,
            &peaks,
            &peaks.with_extension("ranges1"),
            &peaks.with_extension(lumit_audio::stream::checks::EXTENSION),
            &root.join("old.r.peak"),
        ] {
            fs::write(path, [5; 8192])?;
        }
        let used = measured(root)?;
        assert!(used > 0);
        fs::hard_link(&strip, colours.join("b".repeat(64)))?;
        assert_eq!(measured(root)?, used);
        let keep = [
            root.join("clip.2.kidx"),
            waves.join("movie.mp4"),
            colours.join("edit.lum"),
        ];
        for path in &keep {
            fs::write(path, b"keep")?;
        }
        visit(root, true, |_| false)?;
        assert_eq!(measured(root)?, used);
        visit(root, true, |_| true)?;
        assert_eq!(measured(root)?, 0);
        assert!(!pcm.exists());
        assert!(unrelated.exists());
        for path in &keep {
            assert_eq!(fs::read(path)?, b"keep");
        }
        assert!(!strip.exists() && !peaks.exists());
        Ok(())
    }

    #[test]
    fn the_oldest_files_go_first_once_the_limit_is_passed() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let waves = tmp.path().join(WAVEFORMS);
        fs::create_dir(&waves)?;
        let now = std::time::SystemTime::now();
        let made = |name: &str, hours: u64| -> io::Result<std::path::PathBuf> {
            let path = waves.join(name);
            fs::write(&path, [1; 1000])?;
            let used = now - std::time::Duration::from_secs(hours * 3600);
            let times = fs::FileTimes::new().set_modified(used).set_accessed(used);
            fs::File::options()
                .write(true)
                .open(&path)?
                .set_times(times)?;
            Ok(path)
        };
        let old = made("old.peaks", 9)?;
        let movie = made("movie.mp4", 20)?;
        let recent = [made("a.peaks", 2)?, made("b.peaks", 1)?];
        trim(tmp.path(), 3000)?;
        assert!(old.exists());
        trim(tmp.path(), 2500)?;
        assert!(!old.exists() && movie.exists());
        assert!(recent.iter().all(|path| path.exists()));
        Ok(())
    }
}
