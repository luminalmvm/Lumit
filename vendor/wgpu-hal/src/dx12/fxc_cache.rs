//! A disk cache of FXC output, keyed on everything that decides it.
//!
//! Entries are read from the shipped folder first, then the own one, and only
//! the own one is written, evicted and touched. A torn or corrupt entry fails
//! its checksum and is compiled again.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::SystemTime;
use windows::Win32::Graphics::Direct3D::{Fxc, ID3DBlob};

const MAGIC: &[u8; 8] = b"lumitfx1";
const MOST_BYTES: u64 = 256 << 20;

static DIRS: RwLock<(Option<PathBuf>, Option<PathBuf>)> = RwLock::new((None, None));

thread_local! {
    static FAILED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Why the last compute pipeline made on this thread failed, if it did. Taking
/// it clears it. Its error goes to wgpu's error scopes as ever, but those are
/// shared by every thread, so the thread that made it can't tell from them.
pub fn take_failure() -> Option<String> {
    FAILED.with(|f| f.borrow_mut().take())
}

pub(super) fn failed(why: &crate::PipelineError) {
    FAILED.with(|f| *f.borrow_mut() = Some(why.to_string()));
}

/// Where entries are read from (`shipped`, then `own`) and written to (`own`).
pub fn set_dirs(shipped: Option<PathBuf>, own: Option<PathBuf>) {
    if let Ok(mut dirs) = DIRS.write() {
        *dirs = (shipped, own);
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *const u8;
}

fn compiler() -> Option<u64> {
    static ID: OnceLock<Option<u64>> = OnceLock::new();
    *ID.get_or_init(|| {
        let name: Vec<u16> = "d3dcompiler_47.dll\0".encode_utf16().collect();
        // SAFETY: the module stays loaded for the process, as D3DCompile is
        // linked from it, and its PE headers sit in its first mapped page.
        let header = unsafe {
            let base = GetModuleHandleW(name.as_ptr());
            if base.is_null() {
                return None;
            }
            let at = base.add(0x3c).cast::<u32>().read_unaligned() as usize;
            if at > 2048 {
                return None;
            }
            std::slice::from_raw_parts(base.add(at), 120)
        };
        Some(identity(header))
    })
}

/// The compiler's PE header without its ImageBase, which the loader rewrites
/// to wherever the DLL landed, so a shipped entry is found in every process.
pub fn identity(header: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    header.get(..48).hash(&mut h);
    header.get(56..).hash(&mut h);
    h.finish()
}

pub(super) fn name(parts: &[&[u8]]) -> Option<String> {
    let fxc = compiler()?;
    let half = |salt: u8| {
        let mut h = DefaultHasher::new();
        (salt, fxc, parts).hash(&mut h);
        h.finish()
    };
    Some(format!("{:016x}{:016x}.dxbc", half(0), half(1)))
}

fn checksum(bytes: &[u8]) -> [u8; 8] {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish().to_le_bytes()
}

pub(super) fn load(name: &str) -> Option<ID3DBlob> {
    let (shipped, own) = DIRS.read().ok()?.clone();
    let found = [(shipped, false), (own, true)]
        .into_iter()
        .find_map(|(dir, touch)| {
            let path = dir?.join(name);
            let file = std::fs::read(&path).ok()?;
            let (head, body) = file.split_at_checked(16)?;
            if head[..8] != MAGIC[..] || head[8..] != checksum(body) {
                return None;
            }
            if touch {
                let _ = std::fs::File::options()
                    .write(true)
                    .open(&path)
                    .and_then(|f| f.set_modified(SystemTime::now()));
            }
            Some(file)
        })?;
    let body = &found[16..];
    // SAFETY: the blob is made `body.len()` bytes long and filled from it.
    unsafe {
        let blob = Fxc::D3DCreateBlob(body.len()).ok()?;
        std::ptr::copy_nonoverlapping(body.as_ptr(), blob.GetBufferPointer().cast(), body.len());
        Some(blob)
    }
}

pub(super) fn store(name: &str, blob: &ID3DBlob) {
    let Some(dir) = DIRS.read().ok().and_then(|dirs| dirs.1.clone()) else {
        return;
    };
    // SAFETY: the blob owns this many bytes for as long as it lives.
    let body = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    };
    if write(&dir, name, body).is_ok() {
        evict(&dir);
    }
}

fn write(dir: &Path, name: &str, body: &[u8]) -> std::io::Result<()> {
    static TAKEN: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    let n = TAKEN.fetch_add(1, Ordering::Relaxed);
    let part = dir.join(format!("{name}.{}.{n}.part", std::process::id()));
    let written = std::fs::File::create(&part).and_then(|mut f| {
        f.write_all(MAGIC)?;
        f.write_all(&checksum(body))?;
        f.write_all(body)
    });
    let kept = written.and_then(|()| std::fs::rename(&part, dir.join(name)));
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept
}

fn evict(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= MOST_BYTES {
        return;
    }
    files.sort();
    for (_, len, path) in files {
        if total <= MOST_BYTES / 4 * 3 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}
