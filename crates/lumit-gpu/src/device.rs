use crate::GpuError;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn instance() -> wgpu::Instance {
    static OLDEST_KEPT_OPEN: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
    let mut desc = wgpu::InstanceDescriptor::from_env_or_default();
    if cfg!(any(windows, target_os = "linux")) {
        desc.backends = wgpu::Backends::VULKAN;
    } else if cfg!(target_os = "macos") {
        desc.backends = wgpu::Backends::METAL;
    }
    let mut first = None;
    OLDEST_KEPT_OPEN.get_or_init(|| first.insert(wgpu::Instance::new(&desc)).clone());
    first.unwrap_or_else(|| wgpu::Instance::new(&desc))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn engine_adapter() -> Result<wgpu::Adapter, GpuError> {
    #[cfg(windows)]
    let _opening = opening();
    static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _starting = STARTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let power = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance);
    let instance = instance();
    #[cfg(windows)]
    let adapter = pick(&instance, power);
    #[cfg(windows)]
    match &adapter {
        Some(adapter) => driver_seen(adapter),
        None => said_once(&why_no_adapter(&instance)),
    }
    #[cfg(not(windows))]
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: power,
        ..Default::default()
    }));
    adapter.ok_or(GpuError::NoAdapter)
}

#[cfg(windows)]
fn pick(instance: &wgpu::Instance, power: wgpu::PowerPreference) -> Option<wgpu::Adapter> {
    let low = power == wgpu::PowerPreference::LowPower;
    let mut adapters = instance.enumerate_adapters(wgpu::Backends::VULKAN);
    adapters.sort_by_key(|adapter| match adapter.get_info().device_type {
        wgpu::DeviceType::IntegratedGpu if low => 0,
        wgpu::DeviceType::DiscreteGpu if !low => 0,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu => 1,
        wgpu::DeviceType::Other => 2,
        wgpu::DeviceType::VirtualGpu => 3,
        wgpu::DeviceType::Cpu => 4,
    });
    adapters.into_iter().next()
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn why_no_adapter(instance: &wgpu::Instance) -> String {
    // SAFETY: lists the loader's cards and reads their properties; nothing is kept.
    let cards = unsafe {
        instance.as_hal::<wgpu::hal::api::Vulkan>().map(|vulkan| {
            let raw = vulkan.shared_instance().raw_instance();
            raw.enumerate_physical_devices()
                .unwrap_or_default()
                .into_iter()
                .map(|card| {
                    let said = raw.get_physical_device_properties(card);
                    format!(
                        "{} (Vulkan {}.{})",
                        said.device_name_as_c_str()
                            .map_or_else(|_| "?".into(), |name| name.to_string_lossy()),
                        said.api_version >> 22,
                        (said.api_version >> 12) & 0x3ff,
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    match cards {
        None => {
            "Vulkan did not start: no loader (vulkan-1.dll), or no driver that offers it".into()
        }
        Some(cards) if cards.is_empty() => "Vulkan lists no graphics card".into(),
        Some(cards) => format!(
            "no card here has a Vulkan driver the engine can use: {}",
            cards.join(", ")
        ),
    }
}

#[cfg(windows)]
fn said_once(why: &str) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let said = format!("lumit-gpu: no graphics device: {why}");
        note!("{said}");
        crate::diagnose(&said);
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn request(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue), GpuError> {
    pollster::block_on(adapter.request_device(desc, None))
        .map_err(|e| GpuError::Device(e.to_string()))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open<T>(
    adapter: &wgpu::Adapter,
    request: impl Fn(&wgpu::DeviceDescriptor<'_>) -> Result<T, GpuError>,
) -> Result<T, GpuError> {
    let desc = descriptor(adapter);
    let opened = request(&desc).or_else(|err| {
        note!("lumit-gpu: the card refused the usual limits ({err}), asking for its own");
        request(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..desc.clone()
        })
    });
    #[cfg(windows)]
    match &opened {
        Ok(_) => {
            OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Err(err) => said_once(&format!(
            "{} would not open: {err}",
            adapter.get_info().name
        )),
    }
    opened
}

#[cfg(windows)]
static MARKER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
#[cfg(windows)]
static PLAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static TOLD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(windows)]
static ONE_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(windows)]
static OPENING: std::sync::Mutex<(u32, Option<std::fs::File>)> = std::sync::Mutex::new((0, None));
#[cfg(windows)]
const MARKED: &str = "vulkan-opening";
#[cfg(windows)]
const PLAIN_UNTIL: &str = "vulkan-plain";
#[cfg(windows)]
const ONCE: &str = "once";
#[cfg(windows)]
const OK: &str = "ok";
#[cfg(windows)]
const TRIAL: &str = "trial";
#[cfg(windows)]
const STUCK: &str = "stuck";
#[cfg(windows)]
const SHARE_DELETE: u32 = 4;
#[cfg(windows)]
static OPENED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(windows)]
static BEFORE: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

#[cfg(windows)]
pub fn before_first_device(prepare: fn()) {
    let _ = BEFORE.set(prepare);
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub fn guard_startup_with(dir: std::path::PathBuf) {
    MARKER.get_or_init(|| {
        let start = start_in(&dir);
        if start != Start::Normal {
            TOLD.store(start as u8, std::sync::atomic::Ordering::Relaxed);
            ONE_OFF.store(start == Start::Once, std::sync::atomic::Ordering::Relaxed);
            PLAIN.store(true, std::sync::atomic::Ordering::Relaxed);
            std::env::set_var("VK_LOADER_LAYERS_DISABLE", "~implicit~");
            crate::diagnose(&format!(
                "lumit-gpu: {}: no other program's Vulkan layers, no saved pipelines, no kept card memory, no Vulkan Video, the Viewer through memory",
                if start == Start::Once {
                    "the last run stopped while the graphics card was starting, so this run is plain"
                } else {
                    "runs stopped twice while the graphics card was starting, so runs are plain until the driver changes"
                }
            ));
        }
        // SAFETY: registers a function that takes nothing and touches only statics; the C runtime calls it once at a normal exit.
        unsafe {
            atexit(let_go_at_exit);
        }
        dir.join(format!("{MARKED}-{}", std::process::id()))
    });
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    Normal,
    Once,
    Lasting,
    Still,
}

#[cfg(windows)]
pub(crate) fn start_in(dir: &std::path::Path) -> Start {
    let mut crashed = false;
    let mut opening = false;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(MARKED) {
            if let_go(&entry.path()) {
                crashed = true;
            } else {
                opening = true;
            }
        }
    }
    let file = dir.join(PLAIN_UNTIL);
    let seen = std::fs::read_to_string(&file).unwrap_or_default();
    let stage = |stage: &str| {
        let _ = std::fs::write(&file, stage);
    };
    match (crashed, seen.split('\n').next().unwrap_or_default()) {
        (_, STUCK) => Start::Still,
        (false, _) if opening => Start::Normal,
        (true, TRIAL) => {
            stage(STUCK);
            Start::Lasting
        }
        (true, _) => {
            stage(ONCE);
            Start::Once
        }
        (false, OK) => {
            stage(TRIAL);
            Start::Normal
        }
        (false, _) => {
            let _ = std::fs::remove_file(&file);
            Start::Normal
        }
    }
}

#[cfg(windows)]
pub(crate) fn first_frame_in(dir: &std::path::Path) {
    let file = dir.join(PLAIN_UNTIL);
    if std::fs::read_to_string(&file).is_ok_and(|seen| seen == ONCE) {
        let _ = std::fs::write(&file, OK);
    }
}

#[cfg(windows)]
pub(crate) fn driver_in(dir: &std::path::Path, driver: &str) {
    let file = dir.join(PLAIN_UNTIL);
    let Ok(seen) = std::fs::read_to_string(&file) else {
        return;
    };
    match seen.split_once('\n') {
        None if seen == STUCK => {
            let _ = std::fs::write(&file, format!("{STUCK}\n{driver}"));
        }
        Some((STUCK, was)) if was != driver => {
            let _ = std::fs::remove_file(&file);
        }
        _ => {}
    }
}

#[cfg(windows)]
pub(crate) fn hold(marker: &std::path::Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(SHARE_DELETE)
        .open(marker)
        .ok()
}

#[cfg(windows)]
pub(crate) fn let_go(marker: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let unheld = std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(marker)
        .is_ok();
    unheld && std::fs::remove_file(marker).is_ok()
}

#[cfg(windows)]
extern "C" {
    fn atexit(at_exit: extern "C" fn()) -> std::ffi::c_int;
}

#[cfg(windows)]
extern "C" fn let_go_at_exit() {
    if let Ok(mut open) = OPENING.try_lock() {
        let_go_of_mine(&mut open);
    }
}

#[cfg(windows)]
fn let_go_of_mine(open: &mut (u32, Option<std::fs::File>)) {
    if let Some(marker) = MARKER.get() {
        let _ = std::fs::remove_file(marker);
    }
    open.1 = None;
}

#[cfg(windows)]
pub fn quit() {
    QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut open) = OPENING.lock() {
        let_go_of_mine(&mut open);
    }
}

#[cfg(windows)]
#[must_use]
pub fn quitting() -> bool {
    QUIT.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(windows)]
fn state_dir() -> Option<&'static std::path::Path> {
    MARKER.get().and_then(|marker| marker.parent())
}

#[cfg(windows)]
fn driver_seen(adapter: &wgpu::Adapter) {
    if let Some(dir) = state_dir().filter(|_| plain()) {
        let info = adapter.get_info();
        driver_in(
            dir,
            &format!(
                "{} {} {} {}",
                info.vendor, info.device, info.driver, info.driver_info
            ),
        );
    }
}

#[cfg(windows)]
#[must_use]
pub fn crash_to_tell() -> Option<bool> {
    match TOLD.swap(0, std::sync::atomic::Ordering::Relaxed) {
        x if x == Start::Once as u8 => Some(false),
        x if x == Start::Lasting as u8 => Some(true),
        _ => None,
    }
}

#[cfg(windows)]
#[must_use]
pub fn plain() -> bool {
    PLAIN.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(windows)]
pub struct Opening(bool);

#[cfg(windows)]
#[must_use]
pub fn opening() -> Opening {
    static PREPARED: std::sync::Once = std::sync::Once::new();
    PREPARED.call_once(|| {
        if let Some(prepare) = BEFORE.get() {
            prepare();
        }
    });
    if let (Some(marker), Ok(mut open)) = (MARKER.get(), OPENING.lock()) {
        if open.0 == 0 && !quitting() {
            open.1 = hold(marker);
        }
        open.0 += 1;
    }
    Opening(false)
}

#[cfg(windows)]
impl Drop for Opening {
    fn drop(&mut self) {
        if let (Some(_), Ok(mut open)) = (MARKER.get(), OPENING.lock()) {
            open.0 = open.0.saturating_sub(1);
            if open.0 == 0 {
                let_go_of_mine(&mut open);
            }
        }
        if self.0 && !std::thread::panicking() {
            if let Some(dir) =
                state_dir().filter(|_| ONE_OFF.swap(false, std::sync::atomic::Ordering::Relaxed))
            {
                first_frame_in(dir);
            }
        }
    }
}

#[cfg(windows)]
#[must_use]
pub fn first_viewer_frame() -> Option<Opening> {
    static FRAMED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let opened = OPENED.load(std::sync::atomic::Ordering::Relaxed);
    (FRAMED.swap(opened, std::sync::atomic::Ordering::Relaxed) != opened).then(|| {
        let mut frame = opening();
        frame.0 = true;
        frame
    })
}

pub(crate) fn descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let mut features = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
        | wgpu::Features::INDIRECT_FIRST_INSTANCE
        | wgpu::Features::FLOAT32_FILTERABLE;
    if !adapter
        .get_texture_format_features(wgpu::TextureFormat::Rgba32Float)
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE)
    {
        features -= wgpu::Features::FLOAT32_FILTERABLE;
    }
    let clocks = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let features = if adapter.features().contains(clocks) {
        features | clocks
    } else {
        features
    };
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    let features =
        features | wgpu::Features::PIPELINE_CACHE | wgpu::Features::MAPPABLE_PRIMARY_BUFFERS;
    #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
    let features = features | crate::gpu_trace::native::features();
    wgpu::DeviceDescriptor {
        required_features: adapter.features() & features,
        required_limits: widest_texture(adapter),
        memory_hints: memory_hints(adapter),
        ..Default::default()
    }
}

pub(crate) fn memory_hints(adapter: &wgpu::Adapter) -> wgpu::MemoryHints {
    const SMALL_CARD_BUDGET: u64 = 4 << 30;
    const SMALL_BLOCK: u64 = 8 << 20;
    const SHARED_BLOCK: u64 = 64 << 20;
    const PADDED_4K_BLOCK: u64 = (4096 * 4096 * 8) + (4 << 20);
    let small = |budget: u64| budget > 0 && budget < SMALL_CARD_BUDGET;
    let (vram, ram) = lumit_budget::machine();
    let info = adapter.get_info();
    let discrete = info.device_type == wgpu::DeviceType::DiscreteGpu;
    let shared = info.device_type == wgpu::DeviceType::IntegratedGpu;
    let budgets = lumit_budget::process::process_budgets()
        .or_else(|| (vram > 0 && ram > 0).then(|| lumit_budget::budgets_for(vram, ram, shared)));
    let block = match budgets {
        Some((card, _)) if (discrete || shared) && small(card) => Some(SMALL_BLOCK),
        Some((_, host)) if shared && small(host) => Some(SHARED_BLOCK),
        Some(_) => None,
        None => (discrete && vram > 0 && small(lumit_budget::vram_budget_for(vram)))
            .then_some(SMALL_BLOCK),
    };
    match block {
        Some(size) => wgpu::MemoryHints::Manual {
            suballocated_device_memory_block_size: size..size,
        },
        None if discrete && info.backend == wgpu::Backend::Vulkan => wgpu::MemoryHints::Manual {
            suballocated_device_memory_block_size: SMALL_BLOCK..PADDED_4K_BLOCK,
        },
        None => wgpu::MemoryHints::Performance,
    }
}

/// wgpu's guaranteed limits, with the widest 2D texture the adapter takes, a
/// buffer big enough to read one back, a binding as large as it allows for
/// the posing of large models, and up to 16 storage buffers a kernel.
pub(crate) fn widest_texture(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let card = adapter.limits();
    wgpu::Limits {
        max_texture_dimension_2d: card.max_texture_dimension_2d,
        max_buffer_size: card.max_buffer_size,
        max_storage_buffer_binding_size: card.max_storage_buffer_binding_size,
        max_storage_buffers_per_shader_stage: card.max_storage_buffers_per_shader_stage.min(16),
        ..Default::default()
    }
}

pub(crate) const NO_ROOM: &str = "Not enough memory";
const GONE: &str = "Device with '' label is invalid";

/// What went wrong on the card while it was watched ([`crate::GpuContext::faults`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The card had no room for something it was asked to make, or the device
    /// was lost. The picture is black or half drawn, and drawing it again once
    /// the card has caught up may mend it.
    Starved(String),
    /// Something else the card refused. Drawing it again draws it the same.
    Refused(String),
}

impl crate::GpuContext {
    /// Start watching what the card refuses, until the matching
    /// [`Self::faults`]. What it refuses meanwhile is answered there rather
    /// than reported. Pairs nest. The browser build only hears of a lost
    /// device, as it can't wait for the answer in place.
    pub fn watch_faults(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        }
    }

    pub fn made<T>(&self, make: impl FnOnce() -> Option<T>) -> Option<T> {
        self.watch_faults();
        let made = make();
        self.faults().is_none().then_some(made).flatten()
    }

    /// The first thing that went wrong since [`Self::watch_faults`], if
    /// anything did.
    pub fn faults(&self) -> Option<Fault> {
        #[cfg(not(target_arch = "wasm32"))]
        let (full, refused) = (
            pollster::block_on(self.device.pop_error_scope()),
            pollster::block_on(self.device.pop_error_scope()),
        );
        #[cfg(target_arch = "wasm32")]
        let (full, refused): (Option<wgpu::Error>, Option<wgpu::Error>) = (None, None);
        #[cfg(target_os = "macos")]
        self.notice_refused_work();
        let gone = |e: &wgpu::Error| crate::error_chain(e).contains(GONE);
        if full.as_ref().is_some_and(gone) || refused.as_ref().is_some_and(gone) {
            self.lost.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if self.device_lost() {
            return Some(Fault::Starved("the graphics device was lost".into()));
        }
        if let Some(e) = full {
            return Some(Fault::Starved(crate::error_chain(&e)));
        }
        // wgpu files a descriptor heap that is full as a validation error.
        refused.map(|e| {
            let said = crate::error_chain(&e);
            if said.contains(NO_ROOM) {
                Fault::Starved(said)
            } else {
                Fault::Refused(said)
            }
        })
    }
}

/// An error in the browser build, where nothing may wait for the card: a copy
/// lands only once the page's event loop runs, so waiting for one in place
/// never ends. Callers answer it as they answer any failed read-back. Nothing
/// on the desktop, which waits.
pub fn wait_here() -> Result<(), crate::GpuError> {
    if cfg!(target_arch = "wasm32") {
        return Err(crate::GpuError::Readback(
            "the browser build reads back between turns".into(),
        ));
    }
    Ok(())
}

/// The bytes of `buffer`, which the caller has copied into and submitted. The
/// desktop waits for them. The browser build answers with the last copy that
/// landed for `key` ([`read`]), and `None` before one has.
pub fn read_buffer<T: bytemuck::Pod>(
    ctx: &crate::GpuContext,
    key: impl std::hash::Hash,
    buffer: &wgpu::Buffer,
) -> Option<Vec<T>> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        let bytes = read::buffer(key, buffer)?;
        let mut out = vec![T::zeroed(); bytes.len() / std::mem::size_of::<T>()];
        let whole = std::mem::size_of_val(out.as_slice());
        bytemuck::cast_slice_mut(&mut out).copy_from_slice(bytes.get(..whole)?);
        Some(out)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = key;
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device.poll(wgpu::Maintain::Wait);
        rx.recv().ok()?.ok()?;
        ctx.readable().ok()?;
        let out = bytemuck::cast_slice(&slice.get_mapped_range()).to_vec();
        buffer.unmap();
        Some(out)
    }
}

/// [`crate::ColourEngine::readback8`], or in the browser build the last copy of
/// a texture this size that landed at `place` ([`read`]).
pub fn read_texture8(
    ctx: &crate::GpuContext,
    colour: &crate::ColourEngine,
    place: &str,
    tex: &wgpu::Texture,
) -> Result<Vec<u8>, crate::GpuError> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = colour;
        read::texture(ctx, (place, tex.width(), tex.height()), tex)
            .ok_or_else(|| crate::GpuError::Readback("nothing has landed yet".into()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = place;
        colour.readback8(ctx, tex)
    }
}

/// How many read-backs a frame stood in for have since landed with a new
/// answer, in the browser build ([`read`]). A picture drawn before this moved
/// is worth drawing again. Nought on the desktop.
#[must_use]
pub fn reads_landed() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return read::landed();
    #[cfg(not(target_arch = "wasm32"))]
    0
}

/// How many times a frame has drawn from an earlier read-back than its own,
/// in the browser build. A picture drawn while this moved is never kept.
/// Nought on the desktop.
#[must_use]
pub fn read_stand_ins() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return read::stand_ins();
    #[cfg(not(target_arch = "wasm32"))]
    0
}

#[cfg(target_arch = "wasm32")]
pub mod read;

#[cfg(target_arch = "wasm32")]
struct WebDevice {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    lost: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_arch = "wasm32")]
static WEB_DEVICE: std::sync::Mutex<Option<WebDevice>> = std::sync::Mutex::new(None);

#[cfg(target_arch = "wasm32")]
fn web_device_held() -> std::sync::MutexGuard<'static, Option<WebDevice>> {
    WEB_DEVICE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn web_device_ready() -> bool {
    web_device_held().is_some()
}

#[cfg(target_arch = "wasm32")]
pub fn lose_web_device() {
    let Some(web) = web_device_held().take() else {
        return;
    };
    let said = "lumit-gpu: device lost in the browser";
    note!("{said}");
    crate::diagnose(said);
    web.lost.store(true, std::sync::atomic::Ordering::Relaxed);
    CANVASES.with(|canvases| canvases.borrow_mut().clear());
}

/// Ask the browser for its graphics card. WebGPU answers with promises, and
/// the page's one thread can't wait for those in place, so this is awaited
/// before the first context is made, and again after the browser takes the
/// device away. Every context shares the one device.
#[cfg(target_arch = "wasm32")]
pub async fn prepare_web() -> Result<(), GpuError> {
    if web_device_ready() {
        return Ok(());
    }
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..Default::default()
    });
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .ok_or(GpuError::NoAdapter)?;
    let (device, queue) = adapter
        .request_device(&descriptor(&adapter), None)
        .await
        .map_err(|e| GpuError::Device(e.to_string()))?;
    *web_device_held() = Some(WebDevice {
        instance,
        adapter,
        device,
        queue,
        lost: Default::default(),
    });
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn web_device() -> Result<
    (
        wgpu::Adapter,
        wgpu::Device,
        wgpu::Queue,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ),
    GpuError,
> {
    let held = web_device_held();
    let web = held.as_ref().ok_or(GpuError::NoAdapter)?;
    Ok((
        web.adapter.clone(),
        web.device.clone(),
        web.queue.clone(),
        std::sync::Arc::clone(&web.lost),
    ))
}

#[cfg(target_arch = "wasm32")]
struct Canvas {
    canvas: web_sys::OffscreenCanvas,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static CANVASES: std::cell::RefCell<Vec<(u32, Canvas)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static SHOWN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(target_arch = "wasm32")]
fn has_texture(canvas: &web_sys::OffscreenCanvas) -> bool {
    use wasm_bindgen::JsCast;
    let texture = || {
        let context = canvas.get_context("webgpu").ok()??;
        let ask = js_sys::Reflect::get(&context, &"getCurrentTexture".into()).ok()?;
        ask.dyn_into::<js_sys::Function>()
            .ok()?
            .call0(&context)
            .ok()
    };
    texture().is_some()
}

/// Put `picture` on view `view`'s canvas and leave it for the page as an
/// `ImageBitmap` at `globalThis.lumitViewer[view]`, where the front end takes
/// it. The picture stays on the card the whole way. Answers a number that
/// grows with each picture shown.
#[cfg(target_arch = "wasm32")]
pub fn show_on_canvas(
    ctx: &crate::GpuContext,
    picture: &wgpu::Texture,
    view: u32,
) -> Result<u64, String> {
    if ctx.device_lost() {
        return Err("the graphics card was lost".into());
    }
    let held = web_device_held();
    let web = held.as_ref().ok_or("no graphics card")?;
    let (width, height) = (picture.width(), picture.height());
    let format = picture.format().remove_srgb_suffix();
    CANVASES.with(|canvases| {
        let mut canvases = canvases.borrow_mut();
        let at = match canvases.iter().position(|(v, _)| *v == view) {
            Some(at) => at,
            None => {
                let canvas = web_sys::OffscreenCanvas::new(width, height)
                    .map_err(|_| "no canvas".to_string())?;
                let surface = web
                    .instance
                    .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone()))
                    .map_err(|e| e.to_string())?;
                let config = wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format,
                    width,
                    height,
                    present_mode: wgpu::PresentMode::Fifo,
                    desired_maximum_frame_latency: 1,
                    alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
                    view_formats: Vec::new(),
                };
                surface.configure(&ctx.device, &config);
                canvases.push((
                    view,
                    Canvas {
                        canvas,
                        surface,
                        config,
                    },
                ));
                canvases.len() - 1
            }
        };
        let shown = &mut canvases[at].1;
        if (shown.config.width, shown.config.height, shown.config.format) != (width, height, format)
        {
            shown.canvas.set_width(width);
            shown.canvas.set_height(height);
            shown.config.width = width;
            shown.config.height = height;
            shown.config.format = format;
            shown.surface.configure(&ctx.device, &shown.config);
        }
        if !has_texture(&shown.canvas) {
            shown.surface.configure(&ctx.device, &shown.config);
            if !has_texture(&shown.canvas) {
                return Err("the canvas has no texture".into());
            }
        }
        let target = shown
            .surface
            .get_current_texture()
            .map_err(|e| e.to_string())?;
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("canvas"),
            });
        encoder.copy_texture_to_texture(
            picture.as_image_copy(),
            target.texture.as_image_copy(),
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue.submit([encoder.finish()]);
        target.present();
        let bitmap = shown
            .canvas
            .transfer_to_image_bitmap()
            .map_err(|_| "no picture from the canvas".to_string())?;
        leave_for_the_page(view, bitmap.into());
        Ok(SHOWN.with(|n| {
            n.set(n.get() + 1);
            n.get()
        }))
    })
}

/// `globalThis.lumitViewer[view] = bitmap`, closing a picture the page never
/// took.
#[cfg(target_arch = "wasm32")]
fn leave_for_the_page(view: u32, bitmap: wasm_bindgen::JsValue) {
    use wasm_bindgen::JsCast;
    let global = js_sys::global();
    let key = wasm_bindgen::JsValue::from_str("lumitViewer");
    let shelf = match js_sys::Reflect::get(&global, &key) {
        Ok(shelf) if shelf.is_object() => shelf,
        _ => {
            let shelf: wasm_bindgen::JsValue = js_sys::Object::new().into();
            let _ = js_sys::Reflect::set(&global, &key, &shelf);
            shelf
        }
    };
    let slot = wasm_bindgen::JsValue::from(view);
    if let Ok(old) = js_sys::Reflect::get(&shelf, &slot) {
        if let Some(old) = old.dyn_ref::<web_sys::ImageBitmap>() {
            old.close();
        }
    }
    let _ = js_sys::Reflect::set(&shelf, &slot, &bitmap);
}

#[cfg(not(target_arch = "wasm32"))]
pub fn hardware_adapter_ready() -> bool {
    engine_adapter().is_ok_and(|adapter| {
        !matches!(
            adapter.get_info().device_type,
            wgpu::DeviceType::Cpu | wgpu::DeviceType::Other
        )
    })
}

impl crate::GpuContext {
    pub fn readable(&self) -> Result<(), crate::GpuError> {
        if self.device_lost() {
            return Err(crate::GpuError::Readback(
                "the graphics device was lost".into(),
            ));
        }
        Ok(())
    }
}
