use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static DIR: OnceLock<PathBuf> = OnceLock::new();

const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
const LARGEST: usize = 256 << 20;

pub fn keep_in(dir: PathBuf) {
    let _ = DIR.set(dir);
}

#[derive(Clone)]
pub(crate) struct Kept {
    pub(crate) cache: wgpu::PipelineCache,
    file: Arc<Path>,
    saved: Arc<AtomicUsize>,
}

fn sum(data: &[u8]) -> [u8; 8] {
    let mut hasher = std::hash::DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish().to_le_bytes()
}

#[allow(unsafe_code)]
pub(crate) fn open(adapter: &wgpu::Adapter, device: &wgpu::Device) -> Option<Kept> {
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        return None;
    }
    let key = wgpu::util::pipeline_cache_key(&adapter.get_info())?;
    let file: Arc<Path> = DIR
        .get()?
        .join(format!("{key}_{}.bin", env!("CARGO_PKG_VERSION")))
        .into();
    #[cfg(windows)]
    if crate::device::plain() {
        let _ = std::fs::remove_file(&file);
        return None;
    }
    let mut read = Vec::new();
    let read = std::fs::File::open(&file)
        .and_then(|f| {
            std::io::Read::read_to_end(&mut std::io::Read::take(f, LARGEST as u64 + 1), &mut read)
        })
        .ok()
        .filter(|&n| n <= LARGEST)
        .map(|_| read);
    let data = read.as_deref().and_then(|all| {
        let (data, tail) = all.split_at_checked(all.len().checked_sub(8)?)?;
        (tail == sum(data)).then_some(data)
    });
    // SAFETY: the data is only what `save` wrote for this adapter and build,
    // its sum checked; wgpu checks the header and falls back on a mismatch.
    let cache = unsafe {
        device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
            label: Some("lumit"),
            data,
            fallback: true,
        })
    };
    Some(Kept {
        cache,
        file,
        saved: Arc::new(AtomicUsize::new(data.map_or(0, <[u8]>::len))),
    })
}

pub(crate) fn save_now_and_then(kept: &Kept) {
    static LAST: Mutex<Option<web_time::Instant>> = Mutex::new(None);
    let Ok(mut last) = LAST.lock() else {
        return;
    };
    if last.is_some_and(|at| at.elapsed() < SAVE_EVERY) {
        return;
    }
    *last = Some(web_time::Instant::now());
    drop(last);
    let kept = kept.clone();
    let _ = std::thread::Builder::new()
        .name("lumit-pipeline-cache".into())
        .spawn(move || {
            let Some(mut data) = kept.cache.get_data() else {
                return;
            };
            if data.len() == kept.saved.load(Ordering::Relaxed) || data.len() > LARGEST {
                return;
            }
            let len = data.len();
            data.extend_from_slice(&sum(&data));
            let part = kept.file.with_extension("part");
            let written = kept
                .file
                .parent()
                .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
                && std::fs::write(&part, &data).is_ok()
                && std::fs::rename(&part, &kept.file).is_ok();
            if written {
                kept.saved.store(len, Ordering::Relaxed);
            }
        });
}

impl crate::GpuContext {
    #[must_use]
    pub fn pipeline_cache(&self) -> Option<&wgpu::PipelineCache> {
        self.pipeline_cache.as_ref().map(|kept| &kept.cache)
    }

    pub(crate) fn save_pipeline_cache(&self) {
        if let Some(kept) = self.pipeline_cache.as_ref().filter(|_| !self.device_lost()) {
            save_now_and_then(kept);
        }
    }
}
