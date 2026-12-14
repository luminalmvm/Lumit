use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Mutex;

use lumit_gpu::GpuContext;

type Job = Box<dyn FnOnce() + Send>;

const WAITING: usize = 2;

const SPILL_BYTES_PER_MICROSECOND: u64 = 64;

static ROOM: AtomicU64 = AtomicU64::new(0);
static HELD: AtomicU64 = AtomicU64::new(u64::MAX);
static PENDING: AtomicUsize = AtomicUsize::new(0);
static WRITER: Mutex<Option<SyncSender<Job>>> = Mutex::new(None);

pub fn set_room(bytes: u64) {
    ROOM.store(bytes, Ordering::Relaxed);
    if bytes >= HELD.load(Ordering::Relaxed) {
        return;
    }
    let (Some(kept), Some(sender)) = (super::bake::root().map(|r| r.join("kept")), sender()) else {
        return;
    };
    HELD.store(0, Ordering::Relaxed);
    let job: Job = Box::new(move || trim(&kept, None, ROOM.load(Ordering::Relaxed)));
    if sender.try_send(job).is_err() {
        HELD.store(u64::MAX, Ordering::Relaxed);
    }
}

#[must_use]
pub fn busy() -> bool {
    PENDING.load(Ordering::Relaxed) > 0
}

fn dir(name: &[u8; 32]) -> Option<PathBuf> {
    Some(super::bake::root()?.join("kept").join(format!(
        "{}-{}",
        lumit_eval::algo::ALGO_VERSION,
        super::bake::hex(name)
    )))
}

pub(super) fn frames(name: &[u8; 32], ext: &str) -> Vec<i64> {
    let listed = dir(name).and_then(|d| lumit_ingress::files::list(&d).ok());
    let mut frames: Vec<i64> = listed
        .unwrap_or_default()
        .iter()
        .filter_map(|(file, _)| file.strip_suffix(ext)?.parse().ok())
        .collect();
    frames.sort_unstable();
    frames
}

pub(super) fn read(name: &[u8; 32], file: &str) -> Option<Vec<u8>> {
    lumit_ingress::files::read(&dir(name)?.join(file)).ok()
}

pub(super) fn on() -> bool {
    ROOM.load(Ordering::Relaxed) > 0
}

pub(super) fn full() -> bool {
    PENDING.load(Ordering::Relaxed) >= WAITING
}

pub(super) fn wanted(name: &[u8; 32], file: &str) -> bool {
    on() && !full() && dir(name).is_some_and(|d| !d.join(file).is_file())
}

pub(super) fn write(
    name: &[u8; 32],
    file: String,
    pack: impl FnOnce() -> Vec<u8> + Send + 'static,
) -> bool {
    let Some(dir) = dir(name) else {
        return false;
    };
    let job: Job = Box::new(move || {
        let path = dir.join(&file);
        let part = dir.join(format!("{file}.part"));
        let bytes = pack();
        let written = lumit_ingress::files::create_dir_all(&dir).is_ok()
            && lumit_ingress::files::write(&part, &bytes).is_ok()
            && std::fs::rename(&part, &path).is_ok();
        let len = bytes.len() as u64;
        drop(bytes);
        std::thread::sleep(std::time::Duration::from_micros(
            len / SPILL_BYTES_PER_MICROSECOND,
        ));
        if let Some(kept) = dir.parent().filter(|_| written) {
            trim(kept, Some(&path), ROOM.load(Ordering::Relaxed));
        }
        PENDING.fetch_sub(1, Ordering::Relaxed);
    });
    let Some(sender) = sender() else {
        return false;
    };
    PENDING.fetch_add(1, Ordering::Relaxed);
    if sender.try_send(job).is_err() {
        PENDING.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    true
}

pub fn clear() {
    let Some(kept) = super::bake::root().map(|r| r.join("kept")) else {
        return;
    };
    let Some(sender) = sender() else {
        return;
    };
    let job: Job = Box::new(move || {
        let _ = lumit_ingress::files::remove_dir_all(&kept);
    });
    if let Err(std::sync::mpsc::TrySendError::Full(job)) = sender.try_send(job) {
        let _ = std::thread::Builder::new()
            .name("lumit-sim-clear".into())
            .spawn(move || sender.send(job));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn sender() -> Option<SyncSender<Job>> {
    let mut writer = WRITER.lock().ok()?;
    if writer.is_none() {
        let (send, jobs) = std::sync::mpsc::sync_channel::<Job>(WAITING);
        std::thread::Builder::new()
            .name("lumit-sim-spill".into())
            .spawn(move || {
                for job in jobs {
                    job();
                }
            })
            .ok()?;
        *writer = Some(send);
    }
    writer.clone()
}

#[cfg(target_arch = "wasm32")]
fn sender() -> Option<SyncSender<Job>> {
    WRITER.lock().ok()?.clone()
}

fn held(dir: &Path) -> (u64, std::time::SystemTime) {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter_map(|f| f.metadata().ok())
        .fold((0, std::time::UNIX_EPOCH), |(bytes, last), m| {
            let at = m.modified().unwrap_or(std::time::UNIX_EPOCH);
            (bytes + m.len(), last.max(at))
        })
}

fn trim(kept: &Path, written: Option<&Path>, room: u64) {
    let own = written.and_then(Path::parent);
    let mut walks: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(kept)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|p| {
            let (bytes, at) = held(&p);
            (at, bytes, p)
        })
        .collect();
    walks.sort_by_key(|(at, ..)| *at);
    let mut total: u64 = walks.iter().map(|(_, bytes, _)| bytes).sum();
    for (_, bytes, path) in &walks {
        if total <= room {
            break;
        }
        if Some(path.as_path()) != own && lumit_ingress::files::remove_dir_all(path).is_ok() {
            total = total.saturating_sub(*bytes);
        }
    }
    if let Some(written) = written.filter(|_| total > room) {
        let _ = lumit_ingress::files::remove_file(written);
    }
    HELD.store(total, Ordering::Relaxed);
}

pub(super) fn read_back(ctx: &GpuContext, kept: &lumit_gpu::fx::kept::Kept) -> Option<Vec<u8>> {
    use wgpu::BufferUsages as U;
    let (buffer, at, size) = kept.slice();
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fx-phys-spill"),
        size,
        usage: U::COPY_DST | U::MAP_READ,
        mapped_at_creation: false,
    });
    ctx.encoder("fx-phys-spill")
        .copy_buffer_to_buffer(buffer, at, &staging, 0, size);
    ctx.flush();
    lumit_gpu::device::read_buffer(ctx, ("phys-spill", size), &staging)
}
