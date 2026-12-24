// Declared first, and with `#[macro_use]`, so `note!` is in scope for the whole
// crate — see [`note`] for why nothing here may `eprintln!`.
#[macro_use]
mod note;

pub use own_shader::OwnShaders;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error("no suitable GPU adapter")]
    NoAdapter,
    #[error("device request failed: {0}")]
    Device(String),
    #[error("readback failed: {0}")]
    Readback(String),
}

pub struct GpuContext {
    #[cfg(all(windows, feature = "vulkan-video"))]
    video: Option<std::sync::Arc<video::VideoDevice>>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// True when the adapter is a CPU rasteriser (Mesa's lavapipe in CI, or
    /// SwiftShader) rather than real hardware. Only tests read it, and only to
    /// choose how strict a *bit-exactness* claim may be: two mathematically
    /// identical shader paths agree to the bit on a given GPU, but fp16
    /// rounding differs between implementations, so a software rasteriser can
    /// land a least-significant bit away from hardware. The pixels are still
    /// checked — within one 8-bit step instead of exactly (see
    /// `accumulation_still_scene_is_identity_and_moving_scene_smears`).
    pub software: bool,
    /// Exactly which multisample counts this adapter will give the working
    /// format, asked at device creation and never assumed
    /// (docs/impl/anti-aliasing.md §2). Read it through
    /// [`Self::sample_count`] rather than directly.
    ///
    /// The whole set rides here rather than just a maximum because the counts
    /// are reported per count, and a card that offers 4 is not thereby promised
    /// to offer 2. Keeping the set is what lets the check stay a check.
    ///
    /// It rides on the context at all because the probe needs the *adapter*,
    /// which only [`Self::headless`] holds — every other handle in the engine
    /// is a cheap clone of a device and a queue.
    pub sample_flags: wgpu::TextureFormatFeatureFlags,
    /// The same for the depth that 3D layers too tangled to cut into pieces
    /// are cut by, which has to take the frame's count (see
    /// [`Self::cut_sample_count`]).
    pub depth_sample_flags: wgpu::TextureFormatFeatureFlags,
    /// The frame's open command buffer, while one is being batched.
    ///
    /// A submit is a round trip to the driver. Every pass in this crate used to
    /// make its own encoder and submit it, so a frame cost one round trip per
    /// layer and per effect; all of a frame's passes are in order on one queue,
    /// so they can be encoded once and handed over once instead. Between
    /// [`Self::begin_frame`] and the matching [`Self::end_frame`], every
    /// [`Self::encoder`] hands back *this* encoder rather than a fresh one, and
    /// nothing is submitted until the batch closes.
    ///
    /// A `RefCell` rather than a lock because a context is used by one thread at
    /// a time — the same reason the realiser's LUT cache is one — and because a
    /// lock here would be held across GPU work, which
    /// docs/14-ENGINEERING-RULES.md forbids. It keeps `GpuContext: Send`, which
    /// is what the renderer living on a worker thread actually needs; it was
    /// never `Sync`.
    /// What this context's passes work in — the project's colour depth
    /// (docs/06 §3.4), as a texture format.
    ///
    /// A `Cell` beside the frame batch below, and for the same reason: it is
    /// per-render state on a context used by one thread at a time, not a fact
    /// about the adapter like [`Self::sample_flags`]. The realiser sets it
    /// once at the top of a render and every pass reads it, which is what
    /// keeps a depth change from being a signature on forty functions.
    ///
    /// **Every pipeline that targets it is cached per format**, exactly as the
    /// composite's are cached per multisample count, so switching depth costs
    /// one rebuild and then nothing.
    working: std::cell::Cell<wgpu::TextureFormat>,
    frame: std::cell::RefCell<Option<wgpu::CommandEncoder>>,
    /// How many [`Self::begin_frame`] calls are open. The realise walk recurses
    /// — nested comps, adjustment layers, one whole render per motion-blur
    /// sample — so the batch is closed by the *outermost* caller, not the first
    /// one to finish.
    frame_depth: std::cell::Cell<u32>,
    passes_held: std::cell::Cell<u32>,
    /// Work textures an earlier pass in this frame has finished with, waiting
    /// to be handed out again.
    ///
    /// A frame is one command buffer, so nothing a pass allocates comes back
    /// until the frame ends: three effects on an 8K layer held six frame-sized
    /// textures at once, about a gigabyte above the plain frame. The commands
    /// on one queue run in the order they were recorded, so a pass may safely
    /// write into a texture an earlier recorded pass read. [`Self::recycle`]
    /// puts one here and `fx::work_texture` takes it back.
    ///
    /// A `RefCell` beside the frame batch and for the batch's own reason: a
    /// context is used by one thread at a time. What is left at the outermost
    /// [`Self::end_frame`] is kept briefly, charged, while the card is easy.
    pool: work_pool::WorkPool,
    to_blank: std::cell::RefCell<Vec<wgpu::Texture>>,
    work_made: std::cell::Cell<u64>,
    unsent: std::cell::Cell<u64>,
    staging: std::sync::Arc<std::sync::Mutex<colour_upload::Ring>>,
    staged: std::cell::RefCell<colour_upload::Staged>,
    lending: std::cell::RefCell<lent::Lending>,
    /// The governor's ledger: what this renderer is holding, across every
    /// context that shares it (docs/13 §3).
    ///
    /// Shared by `Arc` because a nested comp gets a context of its own
    /// ([`Self::clone_handle`]) and the card does not: two contexts drawing one
    /// frame are spending one pool of video memory, and a ledger per context
    /// would let each of them believe it had all of it.
    ledger: std::sync::Arc<lumit_budget::Ledger>,
    /// What this frame has charged the ledger for, given back at the outermost
    /// [`Self::end_frame`].
    ///
    /// One reservation rather than one per texture, folded as the frame goes:
    /// a work texture's life *is* the frame (the pool is emptied when the frame
    /// closes, and nothing is meant to outlive it), so one value released at
    /// the one moment they all end is both simpler and harder to get wrong than
    /// a reservation travelling beside each texture.
    frame_charge: std::cell::RefCell<Option<lumit_budget::Reservation>>,
    /// Bytes this frame asked for and the ledger would not grant.
    ///
    /// A frame cannot be stopped half way through by a texture that will not
    /// fit — `work_texture` has no way to say no, and a pass without its output
    /// would draw nothing rather than something smaller. So the overdraft is
    /// *recorded* instead, which is what makes the next frame's grant honest
    /// and what the readout shows. Nought on a frame that stayed inside its
    /// budget, which is every ordinary frame.
    overdrawn: std::cell::Cell<u64>,
    /// What the *last closed* frame overdrew by, latched as it closed.
    ///
    /// `overdrawn` is live and is zeroed at `end_frame`, which is right for the
    /// next frame's grant and wrong for anyone reading after the frame — the
    /// worker publishes the readout at the start of its next turn, by which
    /// time a live figure has always been reset to nought. This is the figure
    /// that survives the close.
    last_overdrawn: std::cell::Cell<u64>,
    /// How many command buffers **this context** has handed to the driver
    /// ([`Self::submits_so_far`]).
    ///
    /// Every submission in the engine goes through [`Self::submit`], which
    /// counts here. It exists because "a frame submits once, not once per
    /// layer" is a claim about behaviour that would otherwise only be checkable
    /// with a stopwatch on real hardware — and a submit is a round trip to the
    /// driver whose cost does not depend on the card, so the *count* is the
    /// honest gate and it runs anywhere, including on a software rasteriser
    /// (docs/16-ROADMAP.md standing rules: verification beats assertion).
    ///
    /// **Per context, not per process.** It began as one global atomic, which
    /// made the count a shared number: the test suite runs its cases in
    /// parallel threads, each with a renderer of its own, so any *other* test
    /// rendering between the two reads was counted as this render's work. The
    /// gate failed on CI — where there are cores enough for that overlap —
    /// while passing on a quieter machine, which is the worst way for a test to
    /// be wrong. A renderer owns its context, so counting here is both
    /// unshared and the honest scope for the question: what did *this* render
    /// hand over.
    ///
    /// Whether the graphics memory and the system memory are the same memory —
    /// an integrated or software adapter, which is every Apple Silicon Mac.
    ///
    /// It decides one thing, and that one thing matters: whether the frames
    /// held on the card are *inside* this process's total or beside it. Report
    /// them the wrong way round and a cache doing exactly its job reads as
    /// gigabytes nobody can account for.
    pub unified_memory: bool,
    /// Shared with every [`Self::clone_handle`] of this context, because they
    /// are handles on the *same* device and queue: the realiser keeps one of
    /// its own, and a count that missed what went through it would be counting
    /// part of a frame. A context opened fresh (a new device) starts a new
    /// count, which is what keeps one renderer's number its own.
    ///
    /// An atomic rather than a `Cell` because a submission may be made from
    /// whichever thread the render is running on; relaxed throughout, since it
    /// is a counter read between frames and never a happens-before edge.
    submits: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Raised, once and for ever, when this device is lost — a driver reset, a
    /// hung dispatch the watchdog killed, a card taken away by a hot-unplug or
    /// a laptop switching GPUs. Read it with [`Self::device_lost`].
    ///
    /// **In plain terms.** A graphics device can die under a program that has
    /// done nothing wrong. Everything on the card goes with it: every texture,
    /// every compiled shader, every cached frame. Nothing that used the old
    /// device will ever work again, so the only cure is to build a new one and
    /// start over. This flag is how the rest of the engine hears that, because
    /// the driver tells us through a callback on a thread of its choosing, at a
    /// moment of its choosing — which is no use to a render loop. The callback
    /// raises this; the loop looks at it between frames and rebuilds.
    ///
    /// Shared with every [`Self::clone_handle`], because they are handles on the
    /// same device and it is the *device* that was lost. An `Arc` rather than a
    /// static because a process may hold more than one device (the Viewer's and
    /// the exporter's), and one of them dying says nothing about the other.
    lost: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Work handed to this device since its queue was last seen empty, by a
    /// tag, so a lost device can be blamed on what was running. Shared with
    /// every handle, as `lost` is.
    in_flight: InFlight,
    /// The batches handed to the card within a frame by [`Self::flush_paced`]
    /// and not yet waited for, oldest first. Shared with every handle, as
    /// `in_flight` is: a nested comp is drawn through a handle of its own, and
    /// it is the one card that falls behind.
    batches_in_flight: pacing::Behind,
    /// Tags noted on this handle whose work is not submitted yet. They join
    /// `in_flight` at [`Self::submit`], so another handle seeing the queue
    /// empty before then can't clear them.
    noted: std::cell::RefCell<Vec<u64>>,
    /// The last command buffer this handle submitted, for [`Self::end_frame`]
    /// to name the frame it closes by.
    last_submission: std::cell::RefCell<Option<wgpu::SubmissionIndex>>,
    /// The frames submitted to this device and not yet waited for, oldest
    /// first, each by its last submission. Never longer than
    /// [`FRAMES_IN_FLIGHT`]: see [`Self::end_frame`]. Shared with every
    /// handle, as `in_flight` is: a nested comp and the frame after this one
    /// are each drawn through a handle of their own, and it is the one card
    /// that falls behind.
    frames_in_flight: pacing::Behind,
    /// Every submission to this device not yet waited for, shared with every
    /// handle: see [`pacing::SUBMITS_IN_FLIGHT`].
    submitted: pacing::Behind,
    /// Frames that can never fit the budget, shared with every handle.
    over_budget: std::sync::Arc<frame_budget::Gate>,
    pipeline_cache: Option<pipeline_cache::Kept>,
}

type InFlight = std::sync::Arc<std::sync::Mutex<Vec<u64>>>;

/// How many frames a device is left with before it waits for the
/// oldest ([`GpuContext::end_frame`]). Two keeps the card fed while the CPU
/// records the next frame, and holds at most two frames of intermediates more
/// than the one being made.
const FRAMES_IN_FLIGHT: usize = 2;

/// The multisample counts the composite is willing to use, highest first.
/// Nothing outside this list is ever asked for.
pub const SAMPLE_COUNTS: [u32; 3] = [8, 4, 2];

/// The highest count at or below `requested` that `adapter` will give
/// [`WORKING_FORMAT`], or 1 if it will give none.
///
/// This is the whole of the capability check the anti-aliasing note demands: a
/// count is asked for, never assumed. Asking for 8 on a card that does 4 gets
/// 4 — the render succeeds, softer than it might have been on better hardware
/// and never an error (docs/impl/anti-aliasing.md §2, docs/15-DESIGN.md: no
/// red-alert states).
#[must_use]
pub fn supported_sample_count(adapter: &wgpu::Adapter, requested: u32) -> u32 {
    // No device in hand, so only the counts every device must accept count.
    sample_count_from(
        usable_sample_flags(
            adapter.get_texture_format_features(WORKING_FORMAT).flags,
            wgpu::Features::empty(),
        ),
        requested,
    )
}

/// The counts an adapter reports that a device with `enabled` features will
/// actually accept.
///
/// An adapter answers for the *hardware*: `get_texture_format_features` lists
/// every count the card can do, including 2×, 8× and 16×. A device only accepts
/// those if it was opened with `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`;
/// without it, WebGPU guarantees 1 and 4 and nothing else, and asking for more
/// is a validation error at `create_texture` — which is how an 8× project
/// setting turned into a black frame on a card that advertises 8×.
#[must_use]
fn usable_sample_flags(
    adapter_flags: wgpu::TextureFormatFeatureFlags,
    enabled: wgpu::Features,
) -> wgpu::TextureFormatFeatureFlags {
    if enabled.contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
        return adapter_flags;
    }
    let mut flags = adapter_flags;
    flags.remove(
        wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X2
            | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X8
            | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X16,
    );
    flags
}

/// What the adapter said about multisampling, published the first time any
/// context opens one.
///
/// A process-wide fact, and legitimately so: the backend is pinned on all three
/// platforms and the adapter is chosen deterministically (see
/// [`GpuContext::headless`]), so every context in a process opens the same card
/// and gets the same answer. It exists for callers that want to *report* the
/// capability — the Settings row saying what is actually being drawn — without
/// taking the renderer's lock behind a user interface query. Rendering itself
/// never reads it: a render has a context in hand and asks that.
static ADAPTER_SAMPLE_FLAGS: std::sync::OnceLock<wgpu::TextureFormatFeatureFlags> =
    std::sync::OnceLock::new();

/// The count this machine will give for `requested`, without needing a context.
///
/// `None` before any adapter has been opened — which is the honest answer, not
/// a default: nothing has asked the card yet. Callers show the project's own
/// setting until there is something truer to show.
#[must_use]
pub fn adapter_sample_count(requested: u32) -> Option<u32> {
    ADAPTER_SAMPLE_FLAGS
        .get()
        .map(|&flags| sample_count_from(flags, requested))
}

/// Whether the first adapter opened will filter a thirty-two-bit float
/// texture — the one capability the project's colour depth depends on.
///
/// Published for [`adapter_colour_depth`] in the same shape and for the same
/// reason as [`ADAPTER_SAMPLE_FLAGS`]: a Settings row wants to say what is
/// being used without taking the renderer's lock.
static ADAPTER_FLOAT32_FILTERABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The colour depth in bits this machine will work at for `requested`, without
/// needing a context (docs/06 §3.4).
///
/// `None` before any adapter has been opened, exactly as
/// [`adapter_sample_count`] answers — nothing has asked the card yet, and the
/// project's own setting is what a panel shows until something truer exists.
#[must_use]
pub fn adapter_colour_depth(requested: u32) -> Option<u32> {
    ADAPTER_FLOAT32_FILTERABLE.get().map(|&filterable| {
        if requested == 32 && !filterable {
            16
        } else {
            requested
        }
    })
}

/// How much memory the card has, in bytes, published the first time a context
/// opens an adapter — the Linux half of [`video_memory_bytes`].
///
/// Same "first context wins" shape as [`ADAPTER_SAMPLE_FLAGS`] and for the same
/// reason: the adapter is only in hand inside [`GpuContext::headless`], and
/// Vulkan's memory heaps can only be read through one. macOS needs no such
/// stash — Metal answers from a device handle anyone can ask for — and Windows
/// answers from DXGI in the bridge, without any adapter at all.
#[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
static ADAPTER_VIDEO_MEMORY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// The graphics card's memory in bytes, or **0 where it cannot be asked** —
/// the ceiling the VRAM cache budget is set against.
///
/// Windows is not here: the bridge reads the first DXGI adapter's dedicated
/// video memory directly, which works before any renderer exists. The other two
/// answer through the graphics API they already link:
///
/// * **macOS** — Metal's `recommendedMaxWorkingSetSize`, which is what Apple
///   says an application may hold on the card before the system starts pushing
///   back. On Apple Silicon that is a share of the unified memory, not a
///   separate pool, which is exactly the ceiling wanted.
/// * **Linux** — the largest **device-local** Vulkan memory heap. Largest
///   rather than the sum, because a discrete card commonly reports a second,
///   small device-local heap (the host-visible BAR window) that is a *view of
///   the same memory*; adding it would count some of the card twice. Erring low
///   is the safe direction for a budget, which is the same choice
///   `system_memory_bytes` makes on Linux.
///
/// Both are behind the zero-copy Viewer features that pull `metal` and `ash`
/// (on by default in the shipped build). A build without them answers 0, as
/// does any other platform: 0 means "not known here", and the frontend falls
/// back to its own documented ceiling rather than pretending.
#[must_use]
pub fn video_memory_bytes() -> u64 {
    #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
    {
        metal::Device::system_default()
            .map(|device| device.recommended_max_working_set_size())
            .unwrap_or(0)
    }
    #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
    {
        ADAPTER_VIDEO_MEMORY.get().copied().unwrap_or(0)
    }
    #[cfg(not(any(
        all(target_os = "macos", feature = "shared-texture-macos"),
        all(target_os = "linux", feature = "shared-texture-linux")
    )))]
    {
        0
    }
}

/// Where the device's own reports are written: its errors and its loss. The
/// bridge sets it, so they reach the diagnostics file a bug report is asked
/// for; the console [`note!`] writes to does not exist in a windowed build.
static DIAGNOSTICS: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

/// How many uncaptured errors a session writes to the diagnostics file. The
/// first ones say what went wrong; a fault that repeats every frame would
/// otherwise fill the file with the same line.
const ERRORS_RECORDED: u32 = 20;
static ERRORS_SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn diagnostics_to(record: fn(&str)) {
    let _ = DIAGNOSTICS.set(record);
}

fn report(error: &str) {
    let said = format!("lumit-gpu: uncaptured wgpu error: {error}");
    note!("{said}");
    let seen = ERRORS_SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if seen < ERRORS_RECORDED {
        diagnose(&said);
    } else if seen == ERRORS_RECORDED {
        diagnose("lumit-gpu: further wgpu errors this session are not recorded");
    }
}

fn diagnose(line: &str) {
    if let Some(record) = DIAGNOSTICS.get() {
        record(line);
    }
}

/// An error and every cause under it, on one line: wgpu's own `Display` says
/// only "Validation Error", and the reason is in the sources.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut said = error.to_string();
    let mut next = error.source();
    while let Some(cause) = next {
        said.push_str(": ");
        said.push_str(&cause.to_string());
        next = cause.source();
    }
    said
}

/// Which adapter was picked, as one line, published the first time a context
/// opens one.
///
/// The same "first context wins" shape as [`ADAPTER_SAMPLE_FLAGS`], and
/// legitimate for the same reason: the backend is pinned and the adapter is
/// chosen deterministically, so every context in a process opens the same card.
/// It exists so the bridge can write the line into the diagnostics file a bug
/// report is written from, which this crate can't reach and shouldn't: a
/// graphics context has no business knowing where Lumit keeps its files.
static ADAPTER_SUMMARY: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The adapter the first context opened, in the words of the
/// `lumit-gpu: adapter selected:` line, or `None` before any context exists.
#[must_use]
pub fn adapter_summary() -> Option<&'static str> {
    ADAPTER_SUMMARY.get().map(String::as_str)
}

/// The PCI vendor and device ids of the adapter the first context opened,
/// published beside [`ADAPTER_SUMMARY`].
///
/// A laptop with an integrated card and a discrete one lists the integrated
/// card first, and the renderer asks for the discrete one. Whoever measures
/// the card's memory from outside (DXGI, on Windows) needs to know which of
/// the two the renderer is on, or it measures the wrong one.
static ADAPTER_IDS: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();

/// The `(vendor, device)` ids of the adapter the first context opened, or
/// `None` before any context exists.
#[must_use]
pub fn adapter_ids() -> Option<(u32, u32)> {
    ADAPTER_IDS.get().copied()
}

/// Which card the first context opened, as the kernel names it (see [`drm`]).
/// Published once beside [`ADAPTER_SUMMARY`] and for the same reason: the
/// adapter is only in hand inside [`GpuContext::headless`], and the Linux
/// Viewer hand-off needs the answer every time it makes a texture.
static ADAPTER_DRM_DEVICE: std::sync::OnceLock<drm::DrmDevice> = std::sync::OnceLock::new();

/// The device nodes of the card the renderer is on, or
/// [`drm::DrmDevice::UNKNOWN`] where that can't be asked: before any context
/// has opened, off Linux, or on a driver that doesn't report them. Unknown is
/// never a reason to refuse anything, it means the comparison isn't made.
#[must_use]
pub fn adapter_drm_device() -> drm::DrmDevice {
    ADAPTER_DRM_DEVICE
        .get()
        .copied()
        .unwrap_or(drm::DrmDevice::UNKNOWN)
}

/// [`supported_sample_count`] against an already-fetched flag set — the shared
/// rule, so the adapter-side check and [`GpuContext::sample_count`] cannot
/// drift apart.
#[must_use]
fn sample_count_from(flags: wgpu::TextureFormatFeatureFlags, requested: u32) -> u32 {
    if requested <= 1 {
        return 1;
    }
    SAMPLE_COUNTS
        .into_iter()
        .find(|&n| n <= requested && flags.sample_count_supported(n))
        .unwrap_or(1)
}

/// A borrowed command encoder from [`GpuContext::encoder`].
///
/// Derefs to the encoder, so a pass records into it exactly as it recorded into
/// its own. What differs is what happens when it drops: inside a frame batch,
/// nothing — the commands stay in the frame's buffer for one submission at the
/// end. Outside one, the encoder is finished and submitted, which is the
/// standalone behaviour every pass had before batching.
pub struct EncoderGuard<'a> {
    ctx: &'a GpuContext,
    owned: Option<wgpu::CommandEncoder>,
    /// Set when it borrows the frame's. Always `Some(..)` inside, because
    /// [`GpuContext::encoder`] fills the slot before handing the borrow over.
    batched: Option<std::cell::RefMut<'a, Option<wgpu::CommandEncoder>>>,
}

/// The environment variable that turns "no GPU adapter" from a skip into a
/// failure. Set it on any machine that is *supposed* to have one.
pub const REQUIRE_ADAPTER_ENV: &str = "LUMIT_REQUIRE_GPU";

/// What a GPU test does when [`GpuContext::headless`] finds no adapter
/// (docs/16-ROADMAP.md standing rules: verification beats assertion).
///
/// Every kernel test in the workspace is written to skip itself on a machine
/// with no graphics adapter, which is what lets the suite run on a laptop with
/// nothing installed — and is also how a CI job with no adapter went green
/// while proving nothing at all about the shaders. Mesa's software Vulkan
/// driver (`mesa-vulkan-drivers`, the `lvp` ICD) is enough to make every one of
/// them run, so a job that installs it and then silently skips is reporting a
/// broken *runner*, not a passing suite.
///
/// So: with `LUMIT_REQUIRE_GPU` set to anything but `0`, a missing adapter is a
/// panic — the CI jobs that should have one set it, and a developer's machine
/// leaves it unset and keeps the friendly skip.
///
/// Call it at the skip site and return (the shared fixture answers `None`
/// for the same reason):
/// ```ignore
/// let Some(ctx) = lumit_gpu::test_support::lease() else {
///     lumit_gpu::no_adapter();
///     return;
/// };
/// ```
pub fn no_adapter() {
    let set = std::env::var(REQUIRE_ADAPTER_ENV).ok();
    assert!(
        !adapter_is_required(set.as_deref()),
        "no GPU adapter, but {REQUIRE_ADAPTER_ENV} is set — this machine is \
         supposed to have one (install mesa-vulkan-drivers for the lavapipe \
         software rasteriser, or unset the variable to skip)"
    );
    note!("skipping: no GPU adapter");
}

/// Whether [`REQUIRE_ADAPTER_ENV`]'s value demands an adapter. Unset, empty and
/// `0` all mean "skip politely"; anything else means "this machine has one, and
/// not finding it is the bug". Split out from [`no_adapter`] so the rule can be
/// tested without a process-global environment variable in a parallel suite.
#[must_use]
fn adapter_is_required(value: Option<&str>) -> bool {
    matches!(value, Some(v) if !v.is_empty() && v != "0")
}

const BATCHES_IN_FLIGHT: usize = 2;

/// The two colour crossings (linearise, display) as render pipelines.
/// One working format's linearise pipelines: the plain pass, and the one with
/// a baked colour artefact bound (docs/impl/ocio.md §5.2). They are built and
/// kept together because a project working at one depth wants both.
struct LinearisePair {
    plain: wgpu::RenderPipeline,
    ocio: wgpu::RenderPipeline,
    decode: wgpu::RenderPipeline,
}

pub struct ColourEngine {
    /// The linearise pair — plain and with a colour artefact bound — built per
    /// **working format** on first use and kept.
    ///
    /// These are the only two colour passes whose target follows the project's
    /// colour depth (docs/06 §3.4); every display pass below writes into a
    /// display format, which the depth setting has nothing to do with. wgpu
    /// bakes the target format into a pipeline, so a project working at
    /// thirty-two bits needs its own pair — the same reason the composite keeps
    /// a pipeline set per multisample count, and the same lazy map.
    linearise: std::sync::Mutex<
        std::collections::HashMap<wgpu::TextureFormat, std::sync::Arc<LinearisePair>>,
    >,
    premultiplied: std::sync::Mutex<
        std::collections::HashMap<
            (wgpu::TextureFormat, &'static str),
            std::sync::Arc<wgpu::RenderPipeline>,
        >,
    >,
    /// What [`Self::linearise`] is built from, kept so a format nobody has
    /// asked for yet can still be built later.
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    ocio_pipeline_layout: wgpu::PipelineLayout,
    display: wgpu::RenderPipeline,
    /// The display pass again, targeting BGRA — for the shared-texture Viewer,
    /// whose consumer (ANGLE inside Flutter) matches share-handle surfaces
    /// against its own B8G8R8A8 configs. Same shader, same hardware sRGB
    /// encode; only the channel order of the render target differs.
    display_bgra: wgpu::RenderPipeline,
    /// The display pass again, targeting [`DEEP_DISPLAY_FORMAT`] — the export's
    /// sixteen-bit route. Its shader does the sRGB encode by hand because no
    /// sixteen-bit sRGB format exists for the hardware to do it (see
    /// `colour.wgsl`); everything else about the pass is the same.
    display16: wgpu::RenderPipeline,
    /// The four passes again with a baked colour artefact bound
    /// (docs/impl/ocio.md §5.2). Separate pipelines rather than a branch,
    /// because the render TARGET differs: an artefact's output is already
    /// display-encoded, so these write through a plain `Unorm` view where the
    /// built-in ones write through `UnormSrgb` and let the hardware encode.
    display_ocio: wgpu::RenderPipeline,
    display_bgra_ocio: wgpu::RenderPipeline,
    display16_ocio: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    ocio_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    linear_sampler: wgpu::Sampler,
    /// The view uniform, as **two buffers made once** rather than one made per
    /// pass. A pass-sized allocation looks harmless and is not: a frame batches
    /// its passes into a single command buffer, so nothing frees until
    /// that submission retires, and a long session's worth of them exhausts the
    /// device — which is how it showed up, as `request_device` failing with
    /// "not enough memory" partway through a test run on a software adapter.
    ///
    /// Two, not one, because a single frame mixes views: `linearise` is always
    /// neutral while `display` carries the Viewer's, and with the passes in one
    /// submission a shared buffer would hand both whichever value was written
    /// last. Two is enough because only ever *one* view is non-neutral — the
    /// renderer's own — so [`Self::view_buf`] is rewritten (never reallocated)
    /// and every non-neutral pass in a frame wants the same value anyway.
    neutral_buf: wgpu::Buffer,
    view_buf: wgpu::Buffer,
    packer: std::sync::OnceLock<frame_pack::FramePacker>,
    yuv_packer: std::sync::OnceLock<yuv_pack::YuvPacker>,
}

/// The two viewer-only controls that live inside the display transform
/// (docs/06-RENDER-PIPELINE.md §3.3, docs/07-UI-SPEC.md §2.2).
///
/// **Preview only.** Every export path passes [`DisplayParams::NEUTRAL`], which
/// the shader short-circuits on, so an export is bit-identical to one taken
/// before these existed — the promise preview resolution and the region of
/// interest already make.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayParams {
    /// Scene-linear gain, `2^stops`. 1.0 is neutral.
    pub gain: f32,
    /// The fixed highlight rolloff. Not measured and not adapted: the picture
    /// at a frame never depends on which frame was shown before it, so a
    /// revisited frame is the frame it was.
    pub tone_map: bool,
}

/// One RGB table as an `Rgba32Float` texture, alpha padded and unread.
fn upload_rgb_f32(
    ctx: &GpuContext,
    label: &str,
    dimension: wgpu::TextureDimension,
    size: wgpu::Extent3d,
    data: &[[f32; 3]],
) -> wgpu::Texture {
    let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let count =
        (size.width as usize) * (size.height as usize) * (size.depth_or_array_layers as usize);
    let mut rgba = vec![0f32; count * 4];
    for (i, c) in data.iter().take(count).enumerate() {
        rgba[i * 4] = c[0];
        rgba[i * 4 + 1] = c[1];
        rgba[i * 4 + 2] = c[2];
        rgba[i * 4 + 3] = 1.0;
    }
    ctx.queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(&rgba),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 16),
            rows_per_image: Some(size.height),
        },
        size,
    );
    tex
}

fn view_uniform(ctx: &GpuContext, label: &str, view: DisplayParams) -> wgpu::Buffer {
    wgpu::util::DeviceExt::create_buffer_init(
        &ctx.device,
        &wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::bytes_of(&view.raw()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        },
    )
}

/// `ViewParams` in `colour.wgsl`, laid out for the card.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewParamsRaw {
    gain: f32,
    tone_map: u32,
    _pad: [f32; 2],
}

/// The engine's default working format (docs/06-RENDER-PIPELINE.md §3): what a
/// context works in until a project says otherwise, and what every test that
/// does not care about depth gets.
///
/// The live answer is [`GpuContext::working`], which follows the project's
/// colour depth. This is the sixteen-bit case, and it is the default for the
/// reason `ColourDepth::Sixteen` is: it is what the effect catalogue was
/// written against.
pub const WORKING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// What every effect pass's output texture is made with. One set, so a
/// texture handed back to [`GpuContext::pool`] fits whatever asks next.
pub(crate) const WORK_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING
    .union(wgpu::TextureUsages::STORAGE_BINDING)
    .union(wgpu::TextureUsages::COPY_SRC)
    .union(wgpu::TextureUsages::COPY_DST)
    .union(wgpu::TextureUsages::RENDER_ATTACHMENT);

/// The working format for a project colour depth in bits (8, 16 or 32).
///
/// Eight is `Rgba8Unorm` and **not** the sRGB variant: the compositor blends in
/// linear light, and an sRGB target would have the hardware encode on every
/// write and decode on every read of an intermediate. Anything above white is
/// clipped at eight bits, which is the trade that setting is.
/// What one texture of this size and format occupies, for the ledger.
///
/// Worked out in `u64` and checked, because the width and height reach here
/// from a composition's own numbers and the product of two believable ones is
/// not always believable. A format this engine does not use answers with the
/// widest it does, which errs toward refusing early — the safe direction for a
/// budget.
///
/// Ignores mip levels and alignment padding: every texture the engine makes is
/// a single mip, and a driver's row padding is a few per cent that would only
/// ever make the true figure larger than the one recorded. A ledger that reads
/// slightly low grants a frame it should not; one that reads slightly high
/// refuses early. This rounds the safe way by counting the widest format when
/// it is unsure, and is otherwise exact.
#[must_use]
pub fn texture_bytes(format: wgpu::TextureFormat, width: u32, height: u32) -> u64 {
    let per_texel: u64 = match format {
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => 4,
        wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba16Unorm => 8,
        wgpu::TextureFormat::Rgba32Float => 16,
        wgpu::TextureFormat::R8Unorm => 1,
        wgpu::TextureFormat::R16Float => 2,
        wgpu::TextureFormat::R32Float
        | wgpu::TextureFormat::Rg16Float
        | wgpu::TextureFormat::Depth32Float => 4,
        wgpu::TextureFormat::Rg32Float => 8,
        // Not one of ours: count it as the widest we use, so an unfamiliar
        // format makes the budget cautious rather than blind.
        _ => 16,
    };
    lumit_ingress::checked_raster_bytes(u64::from(width), u64::from(height), 1, per_texel)
        // A size whose product does not fit a u64 is not a texture any card
        // will make; reporting the largest number there is refuses it at the
        // ledger rather than at the driver.
        .unwrap_or(u64::MAX)
}

#[must_use]
pub fn working_format_for(bits: u32) -> wgpu::TextureFormat {
    match bits {
        8 => wgpu::TextureFormat::Rgba8Unorm,
        32 => wgpu::TextureFormat::Rgba32Float,
        _ => WORKING_FORMAT,
    }
}
/// Source/display byte format: sRGB-encoded, hardware-converted at the edges.
pub const SRGB_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub const DEEP_DISPLAY_FORMAT: wgpu::TextureFormat = WORKING_FORMAT;

/// The same pixel format with the hardware's sRGB encode taken off it.
///
/// **The double-encode trap** (docs/impl/ocio.md §5.2). The built-in display
/// pass writes linear values into an `Rgba8UnormSrgb` target and lets the
/// hardware do the encode — that is the whole trick this file opens with. A
/// baked view's output is *already* display-encoded, so the OCIO variants must
/// write through a plain `Unorm` view of the same texture or the hardware
/// encodes a second time and the picture washes out pale. It is the kind of
/// bug that reads as a subtle grading mistake rather than as a bug, which is
/// why it is a named function and a pinned test rather than a comment.
///
/// The texture itself keeps its sRGB format, so everything downstream — the
/// read-back, the pool, the share handle, the Viewer's own decode — sees what
/// it always saw. Only the write goes through the other view.
#[must_use]
pub fn unencoded(format: wgpu::TextureFormat) -> wgpu::TextureFormat {
    match format {
        wgpu::TextureFormat::Rgba8UnormSrgb => wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb => wgpu::TextureFormat::Bgra8Unorm,
        other => other,
    }
}

/// How a baked artefact's tables arrive from `lumit-colour`, as plain numbers.
///
/// This crate depends on no other Lumit crate and this keeps it that way: the
/// renderer converts an `Artefact` into one of these, and the shape mirrors
/// `Artefact` closely enough that the conversion is obvious and nothing can be
/// silently reinterpreted on the way.
#[derive(Debug, Clone, PartialEq)]
pub enum OcioTables {
    /// The factorised form, in the fixed `curve → matrix → curve` shape. Each
    /// curve is `CURVE_SAMPLES` samples indexed over 0–1 in *signed shaper*
    /// space; either may be absent.
    Curves {
        pre: Option<Vec<[f32; 3]>>,
        /// Row-major 3×4, exactly `lumit_colour::matrix::Matrix34`.
        matrix: [f32; 12],
        post: Option<Vec<[f32; 3]>>,
        shaper: OcioShaper,
    },
    /// The shaper-and-cube form: `size³` samples, red fastest.
    Cube {
        size: u32,
        data: Vec<[f32; 3]>,
        shaper: OcioShaper,
    },
}

/// `lumit_colour::bake::Shaper`, repeated here for the same reason [`OcioTables`] is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OcioShaper {
    Lg2 {
        min_log2: f32,
        max_log2: f32,
        offset: f32,
    },
    Uniform {
        min: f32,
        max: f32,
    },
}

/// A baked colour artefact as the graphics card holds it: the tables, plus the
/// numbers that say how to read them, plus the bind group that ties them to a
/// pass.
///
/// Both textures always exist, because a shader's bindings must all be filled;
/// the one the mode does not use is a single texel. Immutable once built and
/// cheap to keep, so the renderer caches one per artefact and every pass in
/// every frame binds the same one.
pub struct OcioArtefact {
    bind: wgpu::BindGroup,
    /// Kept alive for the bind group, and bound again by the OCIO effects'
    /// kernel, which reads the same three things at its own bindings.
    curve: wgpu::Texture,
    cube: wgpu::Texture,
    params: wgpu::Buffer,
}

/// A read-back in flight: the copy is already on the graphics card's queue and
/// the buffer is being mapped, with nobody waiting. Started by
/// [`ColourEngine::start_readback8`]; drained by [`Self::poll`], which never
/// blocks. Dropping one abandons the read-back harmlessly.
pub struct PendingReadback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    /// The buffer's row stride, which alignment may have padded past `width * 4`.
    padded: u32,
    done: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    taken: bool,
    /// The submission the copy went in, so a wait need not wait for the
    /// work queued after it.
    submitted: wgpu::SubmissionIndex,
    charge: Option<lumit_budget::Reservation>,
}

pub struct PendingWide {
    read: PendingReadback,
    bytes_per_px: u32,
}

/// A read-back buffer kept for the next read-back of the same size, with
/// the ledger's charge for it ([`PendingReadback::into_spare`]).
pub struct SpareReadback {
    buffer: wgpu::Buffer,
    charge: lumit_budget::Reservation,
}

pub struct MappedReadback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded: u32,
}

/// The device and every engine compiled on it, which is the slow part of a
/// renderer and has nothing to do with the project being drawn.
///
/// A renderer that is finished with hands its set to the next one rather than
/// dropping it. The render worker does that when one project replaces another,
/// and the tests share one set between them (`test_support`).
pub struct SharedGpu {
    pub ctx: GpuContext,
    pub colour: ColourEngine,
    pub compositor: Compositor,
    pub fx: fx::FxEngine,
    pub scope: scope::ScopeEngine,
}

#[cfg(test)]
mod counter_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

pub mod card;
mod colour;
mod colour_readback;
mod colour_upload;
mod command_batch;
pub mod compiling;
pub mod composite;
mod deep_source;
pub mod device;
pub mod drm;
pub mod frame_budget;
mod frame_pack;
pub mod fx;
mod gpu_context;
pub mod lent;
pub mod mesh;
mod own_shader;
mod pace;
mod pacing;
mod pending_readback;
pub mod pipeline_cache;
pub mod readback;
pub mod scope;
#[cfg(all(windows, feature = "shared-texture"))]
pub mod shared;
#[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
pub mod shared_linux;
#[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
pub mod shared_metal;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod test_support;
#[cfg(target_os = "macos")]
mod unwritten;
#[cfg(all(windows, feature = "vulkan-video"))]
pub mod video;
mod work_pool;
pub mod yuv;
pub mod yuv_pack;
use composite::Compositor;
