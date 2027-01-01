use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) enum Location {
    #[default]
    AppData,

    BesideProject,

    Custom(PathBuf),
}

static BUDGET: AtomicU64 = AtomicU64::new(lumit_render::diskio::DEFAULT_CAP_BYTES);
static CLEARS: AtomicU64 = AtomicU64::new(0);
static USED: AtomicU64 = AtomicU64::new(0);
static ENTRIES: AtomicU64 = AtomicU64::new(0);

static PENDING_PARKS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn publish_pending_parks(n: u64) {
    PENDING_PARKS.store(n, Ordering::Relaxed);
}

pub(crate) fn pending_parks() -> u64 {
    PENDING_PARKS.load(Ordering::Relaxed)
}

static LOCATION: Mutex<Option<(u64, Location)>> = Mutex::new(None);
static LOCATION_EPOCH: AtomicU64 = AtomicU64::new(0);

static ROOT: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn set_budget(bytes: u64) {
    BUDGET.store(bytes, Ordering::Relaxed);
}

pub(crate) fn budget() -> u64 {
    BUDGET.load(Ordering::Relaxed)
}

pub(crate) fn request_clear() {
    CLEARS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn clears() -> u64 {
    CLEARS.load(Ordering::Relaxed)
}

pub(crate) fn set_location(location: Location) {
    let epoch = LOCATION_EPOCH.fetch_add(1, Ordering::Relaxed) + 1;
    let mut guard = LOCATION.lock().unwrap_or_else(|p| p.into_inner());
    *guard = Some((epoch, location));
}

pub(crate) fn location() -> (u64, Location) {
    let guard = LOCATION.lock().unwrap_or_else(|p| p.into_inner());
    guard.clone().unwrap_or((0, Location::default()))
}

pub(crate) fn publish(used: u64, entries: u64) {
    USED.store(used, Ordering::Relaxed);
    ENTRIES.store(entries, Ordering::Relaxed);
}

pub(crate) fn stats() -> (u64, u64) {
    (
        USED.load(Ordering::Relaxed),
        ENTRIES.load(Ordering::Relaxed),
    )
}

pub(crate) fn publish_root(root: Option<String>) {
    let mut guard = ROOT.lock().unwrap_or_else(|p| p.into_inner());
    *guard = root;
}

pub(crate) fn root() -> Option<String> {
    let guard = ROOT.lock().unwrap_or_else(|p| p.into_inner());
    guard.clone()
}

const KEEP_FREE_BYTES: u64 = 10 << 30;

pub(crate) fn room(root: &Path, used: u64) -> u64 {
    free_bytes(root).map_or(u64::MAX, |free| {
        used.saturating_add(free).saturating_sub(KEEP_FREE_BYTES)
    })
}

pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    if !lumit_core::connections::permits(path) {
        return None;
    }
    let path = path.ancestors().find(|p| p.is_dir())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;

        unsafe {
            windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                windows::core::PCWSTR(wide.as_ptr()),
                Some(&mut free),
                None,
                None,
            )
        }
        .ok()?;
        Some(free)
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;

        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
            return None;
        }

        #[allow(clippy::unnecessary_cast)]
        let free = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
        Some(free)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        None
    }
}
