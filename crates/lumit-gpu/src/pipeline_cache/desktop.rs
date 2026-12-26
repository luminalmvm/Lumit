use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const VERSION: &[u8; 8] = b"LUMVKPC1";
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const SAVE_INTERVAL: Duration = Duration::from_secs(2);
const QUIET_MS: u64 = 120;
static ACTIVE: Mutex<Weak<Session>> = Mutex::new(Weak::new());
static WRITES: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Session {
    device: wgpu::Device,
    cache: Arc<OnceLock<wgpu::PipelineCache>>,
    changes: SyncSender<()>,
    foreground: AtomicUsize,
    clock: Instant,
    quiet_after: AtomicU64,
    warming: AtomicBool,
}

impl Session {
    pub(crate) fn attach(
        device: &wgpu::Device,
        directory: PathBuf,
        compatibility: &str,
    ) -> Option<Arc<Self>> {
        #[cfg(windows)]
        if crate::device::plain() {
            return None;
        }
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return None;
        }
        let mut active = ACTIVE.lock().ok()?;
        if let Some(session) = active.upgrade().filter(|session| &session.device == device) {
            return Some(session);
        }
        let (changes, requests) = mpsc::sync_channel(1);
        let cache = Arc::new(OnceLock::new());
        let session = Arc::new(Self {
            device: device.clone(),
            cache: Arc::clone(&cache),
            changes,
            foreground: AtomicUsize::new(0),
            clock: Instant::now(),
            quiet_after: AtomicU64::new(0),
            warming: AtomicBool::new(false),
        });
        let owner = Arc::downgrade(&session);
        *active = owner.clone();
        drop(active);
        let path = directory.join(format!("vulkan-{compatibility}.bin"));
        let device = device.clone();
        std::thread::Builder::new()
            .name("lumit-pipeline-cache".into())
            .spawn(move || run(&device, &path, &cache, &requests, &owner))
            .ok()?;
        Some(session)
    }

    pub(super) fn cache(&self) -> Option<&wgpu::PipelineCache> {
        self.cache.get()
    }

    pub(super) fn changed(&self) {
        let _ = self.changes.try_send(());
    }

    pub(crate) fn start_warmup(&self) -> bool {
        !self.warming.swap(true, Ordering::Relaxed)
    }

    pub(super) fn enter_foreground(&self) {
        self.foreground.fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn leave_foreground(&self) {
        self.quiet_after
            .fetch_max(self.elapsed_ms() + QUIET_MS, Ordering::Release);
        self.foreground.fetch_sub(1, Ordering::AcqRel);
    }

    fn elapsed_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn idle(&self) -> bool {
        self.foreground.load(Ordering::Acquire) == 0
            && self.elapsed_ms() >= self.quiet_after.load(Ordering::Acquire)
    }
}

pub(crate) fn for_device(device: &wgpu::Device) -> Option<Arc<Session>> {
    let session = ACTIVE.lock().ok()?.upgrade()?;
    (&session.device == device).then_some(session)
}

pub(crate) fn wait_for_background(
    session: &Weak<Session>,
    ctx: &crate::GpuContext,
    cancelled: impl Fn() -> bool,
) -> bool {
    #[cfg(windows)]
    use crate::device::quitting;
    #[cfg(not(windows))]
    let quitting = || false;
    while !ctx.device_lost() && !quitting() && !cancelled() {
        let Some(session) = session.upgrade() else {
            return false;
        };
        if session.cache().is_some() && session.idle() {
            return true;
        }
        drop(session);
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn run(
    device: &wgpu::Device,
    path: &Path,
    cache: &OnceLock<wgpu::PipelineCache>,
    changes: &Receiver<()>,
    owner: &Weak<Session>,
) {
    let data = read(path);
    let mut saved = data.as_deref().map(checksum);
    if std::env::var_os("LUMIT_PIPELINE_TRACE").is_some() {
        note!(
            "lumit-gpu: Vulkan pipeline cache loaded {} bytes",
            data.as_ref().map_or(0, Vec::len)
        );
    }
    // SAFETY: the versioned file is written only from wgpu's get_data. The
    // checksum rejects corrupt entries, and wgpu checks adapter compatibility.
    #[allow(unsafe_code)]
    let handle = unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("Lumit Vulkan pipeline cache"),
            data: data.as_deref(),
            fallback: true,
        })
    };
    if cache.set(handle).is_err() {
        return;
    }
    let Some(cache) = cache.get() else { return };
    while changes.recv().is_ok() {
        std::thread::sleep(SAVE_INTERVAL);
        loop {
            let Some(session) = owner.upgrade() else {
                return;
            };
            if session.idle() {
                break;
            }
            drop(session);
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = changes.try_recv();
        if let Some(data) = cache.get_data() {
            if data.len() as u64 > MAX_BYTES {
                continue;
            }
            let tag = checksum(&data);
            if saved != Some(tag) && write(path, &data, tag).is_ok() {
                saved = Some(tag);
                if std::env::var_os("LUMIT_PIPELINE_TRACE").is_some() {
                    note!(
                        "lumit-gpu: Vulkan pipeline cache saved {} bytes",
                        data.len()
                    );
                }
            }
        }
    }
}

fn checksum(bytes: &[u8]) -> [u8; 8] {
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    hash.finish().to_le_bytes()
}

fn read(path: &Path) -> Option<Vec<u8>> {
    read_payload(File::open(path).ok()?)
}

fn read_payload(mut file: impl Read) -> Option<Vec<u8>> {
    let mut tag = [0; 8];
    let mut expected = [0; 8];
    file.read_exact(&mut tag).ok()?;
    if &tag != VERSION {
        return None;
    }
    file.read_exact(&mut expected).ok()?;
    let mut data = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= MAX_BYTES && checksum(&data) == expected).then_some(data)
}

fn write(path: &Path, data: &[u8], hash: [u8; 8]) -> io::Result<()> {
    let Some(directory) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(directory)?;
    let sequence = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), sequence));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        file.write_all(VERSION)?;
        file.write_all(&hash)?;
        file.write_all(data)?;
        drop(file);
        lumit_ingress::files::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{checksum, read_payload, VERSION};

    #[test]
    fn unverified_pipeline_bytes_cannot_reach_the_driver() {
        let payload = [42, 5, 8, 9];
        let mut cache = VERSION.to_vec();
        cache.extend(checksum(&payload));
        cache.extend(payload);
        assert_eq!(read_payload(cache.as_slice()), Some(payload.to_vec()));
        assert!(read_payload(&cache[..cache.len() - 1]).is_none());
        cache[16] ^= 1;
        assert!(read_payload(cache.as_slice()).is_none());
    }
}
