//! Rendering single comp frames without a window — what a frontend that draws
//! its own pixels (Flutter, over `lumit-bridge`) holds and drives.
//!
//! # In plain terms
//!
//! A [`HeadlessRenderer`] owns the expensive things that must survive between
//! frames: the GPU context (whose adapter is acquired once), the compiled
//! shaders, the open video decoders, and the probe results. Hold one per
//! session and ask it for frames.
//!
//! It offers two ways to render, and the difference matters:
//!
//! - [`HeadlessRenderer::render_preview`] is the **interactive** path. It plans
//!   the decode, reuses the pixels it decoded last time whenever the plan has
//!   not changed, builds a draw list and composites. Dragging an effect value
//!   changes what is *done* with the pixels, never *which* pixels are wanted,
//!   so a drag re-composites and decodes nothing at all. It also honours the
//!   preview resolution, so footage is decoded at the size it will be shown
//!   rather than at full size and thrown away. This is the path a Viewer wants.
//! - [`HeadlessRenderer::render_rgba`] is the **export** framing of the same
//!   walk: full decode quality, comp resolution.
//!
//! There is ONE comp walk: `build_comp_draws` + `Realiser::realise`.
//! The export encode loop drives it too, on its own renderer, so preview ==
//! export == the written file by construction — gated by the bit-identity
//! matrix in this file's tests.

pub mod engines;
#[cfg(not(target_arch = "wasm32"))]
mod prepare_graphics;
mod prepare_sources;
mod preview_frame;
#[cfg(all(test, feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod replay;

use crate::decode::{CompFrame, CompJob, DecodePool};
use crate::mix::jobs::AudioJob;
use crate::plan::{plan_comp_frame_held, Quality};
use crate::source::{SourceProbe, SourceProbes};
use lumit_core::model::{Composition, Document, FootageItem, LayerKind, ProjectItem};
// The one preview-size rounding, shared with the compositor's scaled render
// target so the composite and the final blit can never disagree about what
// "half size" is (it moved into lumit-gpu when the composite itself started
// running at the preview scale; the rounding is unchanged).
use lumit_gpu::composite::scaled_size;
use lumit_media::audio::SoundSource;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

mod budget;
mod cache_transfers;
mod copies;
mod crop;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod encoder;
mod export_reads;
mod faults;
mod group_retime;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod prepare_pipelines;
mod preview_codec;
mod reuse;
mod routes;
mod shed;
#[cfg(target_arch = "wasm32")]
mod web;

/// The persistent GPU engines a render needs, held between calls so shaders
/// compile once. Taken out for the duration of one render and put back
/// afterwards, so a failed frame never discards the compiled pipelines.
struct Parts {
    colour: lumit_gpu::ColourEngine,
    compositor: Arc<lumit_gpu::composite::Compositor>,
    /// One effect engine per **working format** (docs/06 §3.4), built on first
    /// use and kept.
    ///
    /// The colour engine and the compositor cache their own pipelines per
    /// format, because each holds a handful. This one cannot: it builds every
    /// kernel in the catalogue up front, and its compute bind-group layouts
    /// name the storage format a kernel writes into — so a project working at
    /// another depth wants the whole engine again rather than a pipeline of it.
    /// The Lens flare's own lazily-built set rides inside, which is where it
    /// wants to be for the same reason.
    ///
    /// The cost is one build per depth a session actually uses: a pause the
    /// first time somebody switches, then nothing. A project that never
    /// changes depth builds exactly what it always did.
    fx: Arc<lumit_gpu::engines::EffectEngines>,
    lut_cache: std::cell::RefCell<crate::fxops::LutCache>,
    /// The per-effect intermediate cache, VRAM only. Lives here
    /// rather than beside `frame_textures` because its entries are textures
    /// the effect engine made, and they go with it.
    fx_cache: std::cell::RefCell<crate::fxops::FxCache>,
    /// The flow backend a composite measurement runs on (docs/08 §3.2).
    /// Here for the caches' reason — the solver's plan and its dozen compiled
    /// shaders are worth keeping between frames — and empty until the first
    /// adjustment or Precomp layer actually asks for motion.
    flow: std::cell::RefCell<crate::realise::CompositeFlow>,
}

impl Parts {
    /// Every effect engine built so far.
    ///
    /// The flare's bake settings and counters are a fact about the *session*,
    /// not about one depth: a project switched from sixteen bits to
    /// thirty-two must not find its bakes silently un-deferred, and the
    /// counters the tests read must add up across whatever was built. So the
    /// settings go to all of them and the counters sum.
    fn fx_all(&self) -> impl Iterator<Item = &lumit_gpu::fx::FxEngine> {
        self.fx.initialised()
    }
}

/// One footage item's probe result, cached so a scrub does not re-probe. Slate
/// sizing is deliberately *not* stored here — the missing/failed slate is sized
/// to the comp being rendered at call time, since the same item can appear in
/// comps of different dimensions.
#[derive(Clone)]
pub(crate) enum Probe {
    Ok {
        fps: f64,
        frames: usize,
        width: u32,
        height: u32,
    },
    /// A readable file with no video stream (audio-only). Not an error, so it
    /// must never draw the missing-footage slate — the layer simply
    /// contributes no picture, exactly as `item_infos` (export) and
    /// `collect_comp_jobs` (the live preview) already treat it.
    NoVideo,
    /// Not on disk, or present-but-unreadable: render the colour-bars slate,
    /// exactly as export's `item_infos` carries a `Missing` item (docs/07 §3.3).
    Slate,
}

/// A reusable, window-free renderer that turns `(Document, comp, frame)` into an
/// RGBA8 buffer through the export compositor. Hold one per frontend session.
///
/// The GPU adapter is acquired in [`HeadlessRenderer::new`]; a machine with no
/// adapter fails there, and the caller (the bridge) never constructs a second —
/// it returns its calm "no frame" state instead of retrying every call.
pub struct HeadlessRenderer {
    gpu: lumit_gpu::GpuContext,
    /// `Some` except for the instant a render borrows the engines. A render that
    /// unwinds (never expected — engine crates forbid panics) leaves this `None`,
    /// and further calls answer a calm error rather than crashing.
    parts: Option<Parts>,
    exact_playback_render: bool,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pipeline_preparation: Option<prepare_pipelines::Preparation>,
    /// The GPU scope pass, v1. Held directly rather than in [`Parts`]
    /// because a scope trace runs *from a finished frame*, not during a
    /// composite, so it is never lent to the `Renderer` — it borrows `&self.gpu`
    /// on its own. Compiled once with the other engines.
    scope: lumit_gpu::scope::ScopeEngine,
    /// Media metadata shared by frame naming and decode planning.
    probes: RefCell<Probes>,
    probe_ahead: Option<ProbeAhead>,
    #[cfg(not(target_arch = "wasm32"))]
    graphics_ahead: Option<prepare_graphics::GraphicsAhead>,
    pool: DecodePool,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    video_sources: crate::vulkan_sources::VideoSources,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    vulkan_viewers: HashMap<u32, crate::vulkan_viewer::Viewer>,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    viewer_readers: crate::vulkan_viewer::Readers,
    /// The last interactive frame's decoded per-layer pixels, kept with the
    /// plan that produced them — what makes a live value drag cost no decoding
    /// at all. Replaced whenever a render genuinely needs different pixels.
    retained: Option<Retained>,
    /// The VRAM final-frame cache (docs/06 §5.1's top tier, "cache on the
    /// card"): finished display textures keyed by their **content hash**
    /// ([`crate::cache::frame_key`]) and channel order. This is what makes a
    /// revisited frame free on the zero-copy Viewer, which keeps no CPU bytes to
    /// cache.
    ///
    /// Content-keyed, not keyed by position (docs/06 §5.2). That is what
    /// lets an edit which cannot change a pixel — a rename, a work-area nudge,
    /// an opacity keyframe on a hidden layer — keep every held frame, and what
    /// makes an undo instantly valid again: the restored document asks for the
    /// names it asked for before, and they are still here. A provisional drag
    /// render still passes `cacheable: false`, because its values were never
    /// committed and its pixels must not be filed under a name the document does
    /// not describe.
    frame_textures: lumit_cache::ByteLru<FrameTextureKey, FrameTexture>,
    preview_slots: Option<usize>,
    preview_codec: Option<preview_codec::Codec>,
    demotions: Vec<Demotion>,
    /// Read-backs the card refused (see [`Self::poll_demotions`]): the frames
    /// that left VRAM and reached no lower tier. A count, because a test that
    /// asserts every evicted frame is held somewhere has to be able to tell a
    /// dropped demotion from a leak.
    demotions_failed: u64,
    /// Evictions that never became a read-back: already held below, the
    /// in-flight ceiling reached, or no engines to encode with. Dropped by
    /// design — a miss costs a render — and counted for the same reason as
    /// the refusals above.
    demotions_dropped: u64,
    upload_pool: Vec<cache_transfers::SpareTexture>,
    frame_texture_hits: u64,
    reach_seen: Option<crate::realise::Reach>,
    reach_by_frame: HashMap<u128, crate::realise::Reach>,
    /// The named frames that were cut to the largest picture, so a frame
    /// served from a cache still says so.
    cut_frames: std::collections::HashSet<u128>,
    warm: Option<crate::shader_cache::Warm>,
    frame_texture_version: u64,
    /// Where "this frame is such-and-such far along" reports go, when the owner
    /// has asked for them ([`Self::watch_frames`]). `None` — the default — is a
    /// renderer that reports nothing, which is what playback wants: a frame due
    /// in 16 ms has no use for a progress bar and no time to describe itself.
    progress: Option<crate::profile::ProgressSink>,
    pending_profile: Option<crate::profile::clock::Pending>,
    profile: Option<crate::profile::ProfileSink>,
    /// Whether the *next* frame is watched, and whether it is measured. Set per
    /// render by the owner, because the same renderer serves both a scrub (a
    /// frame worth describing) and playback (a frame that must not be slowed).
    watching: bool,
    measuring: Option<u32>,
    /// The Viewer's own exposure and tone map — a way of *looking* at
    /// the composite, never part of it.
    ///
    /// **This is how "it can never reach an export" is kept true.** It defaults
    /// to neutral and only [`Self::set_display_view`] moves it, and an export
    /// builds its own renderer (`export::run`) which nobody calls that on. So
    /// the promise is a property of the code's shape rather than a rule anyone
    /// has to remember — and `an_export_ignores_the_viewer_view` pins it.
    view: lumit_gpu::DisplayParams,
    /// The project's OCIO config, loaded and baked (docs/impl/ocio.md §3.2).
    /// Derived state, rebuilt from the file, never stored in the document.
    colour: crate::colour::ColourState,
    /// Which of the config's displays and views the picture is shown through.
    /// Session state, like [`Self::view`] beside it, and `None` — the built-in
    /// transform — for every export and for a project with no config.
    colour_view: Option<(String, String)>,
    /// The colour space an *export* is delivering into, when it named one of
    /// the config's. Set only by the export path, and set
    /// instead of `colour_view`: a delivered file is written in the space the
    /// dialogue asked for, not in whatever the Viewer happens to be showing.
    colour_output: Option<String>,
    /// Whether the fronted comp's own background colour is left out of the
    /// composite, so pixels nothing covers stay transparent and the Viewer's
    /// transparency grid shows through them. The Viewer sets it to
    /// follow its grid button; like [`Self::view`] it is a way of *looking*,
    /// and the export renderer — which nobody calls this on — always draws
    /// the backdrop.
    transparent_background: bool,
    /// A 3D viewport's ground colour, linear, or `None` for no ground. Like
    /// the backdrop above it is a way of looking, which the export renderer
    /// is never given.
    ground: Option<crate::realise::ViewGround>,
    spare_readback: Option<lumit_gpu::SpareReadback>,
    /// The Viewer's region of interest as comp fractions, or `None`
    /// for the whole frame. Preview-only: the export renderer is never given
    /// one, the same construction that keeps the preview scale out of files.
    region: Option<[f32; 4]>,
    #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
    shared_dmabuf: Vec<(u32, lumit_gpu::shared_linux::SharedDmabuf)>,
    #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
    shared_iosurface: Vec<(u32, lumit_gpu::shared_metal::SharedIoSurface)>,
}

/// How many differently-sized Viewer targets to keep alive **per view**.
///
/// Enough that the sizes actually in play — the outgoing comp, the incoming
/// one, and a resolution tier either side — all stay resident, so switching
/// between them re-uses handles instead of minting them. Small enough that a
/// slow drag through many sizes does not accumulate.
#[cfg(any(
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos")
))]
const SHARED_TARGET_POOL: usize = 4;

/// The video memory the whole pool may hold across every view.
///
/// A count of entries is the wrong bound once there is more than one view:
/// four 1080p entries are 66 MiB and four 4K entries are 265 MiB, and a 2x2 of
/// 4K comps with one spare size each would hold half a gigabyte of graphics
/// memory doing nothing but keeping handles alive. So the pool is bounded by
/// bytes, and the per-view count above only stops one view accumulating sizes.
///
/// **A view's current size is exempt.** A view evicted out of the size it is
/// drawing at would mint a new handle every frame, which is the registration
/// churn the pool exists to prevent — so the ceiling governs the spares and
/// never the picture on screen.
#[cfg(any(
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos")
))]
const SHARED_TARGET_BYTES: u64 = 256 * 1024 * 1024;

/// What one pooled target costs in video memory.
///
/// Two textures' worth: the shared resource itself plus the second,
/// platform-shareable copy of it that the frontend actually samples.
#[cfg(any(
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos")
))]
fn shared_target_bytes(w: u32, h: u32) -> u64 {
    u64::from(w) * u64::from(h) * 4 * 2
}

/// Which entries of a shared-target pool to let go of, given the pool in
/// least-recently-used-first order as `(view, width, height)`.
///
/// Two rules, in order. One view may hold at most [`SHARED_TARGET_POOL`]
/// sizes, so a drag through many sizes cannot accumulate. Then the pool as a
/// whole is brought under [`SHARED_TARGET_BYTES`] by dropping the oldest entry
/// at a time — but never an entry that is the **last one its view has**, since
/// that is the size that view is drawing at.
///
/// Pure, and separated out for exactly that reason: this is the part that is
/// easy to get wrong and it can be tested on a machine with no adapter.
#[cfg(any(
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos")
))]
fn shared_pool_evictions(entries: &[(u32, u32, u32)]) -> Vec<usize> {
    let mut dropped = vec![false; entries.len()];
    for view in entries.iter().map(|e| e.0) {
        let mine: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0 == view)
            .map(|(i, _)| i)
            .collect();
        if mine.len() > SHARED_TARGET_POOL {
            for &i in &mine[..mine.len() - SHARED_TARGET_POOL] {
                dropped[i] = true;
            }
        }
    }
    let live = |dropped: &[bool]| -> u64 {
        entries
            .iter()
            .enumerate()
            .filter(|(i, _)| !dropped[*i])
            .map(|(_, e)| shared_target_bytes(e.1, e.2))
            .sum()
    };
    while live(&dropped) > SHARED_TARGET_BYTES {
        // The oldest survivor whose view still has a newer survivor after it.
        let victim = (0..entries.len()).find(|&i| {
            !dropped[i]
                && entries[i + 1..]
                    .iter()
                    .enumerate()
                    .any(|(j, e)| e.0 == entries[i].0 && !dropped[i + 1 + j])
        });
        match victim {
            Some(i) => dropped[i] = true,
            // Every view is down to the one size it is drawing at. Holding
            // those is the point; there is nothing left that may go.
            None => break,
        }
    }
    (0..entries.len()).filter(|&i| dropped[i]).collect()
}

/// One frame's decoded per-layer pixels, kept alongside the decode plan that
/// asked for them, so the next render can tell at a glance whether it needs new
/// ones ([`crate::plan::same_decode`]). No plan is kept for a stand-in's pixels.
struct Retained {
    comp: Uuid,
    frame: u64,
    jobs: Vec<CompJob>,
    pixels: CompFrame,
}

/// A rendered frame that stayed on the GPU: the number naming the surface it
/// lives in, plus its dimensions and format. Handed across the
/// bridge so the runner can register the texture with Flutter without any pixel
/// copy. The number stays valid across frames (the same texture is re-used) and
/// only changes when the comp is resized.
///
/// Desktop Vulkan publishes a renderer mailbox token. Metal publishes an IOSurface ID.
#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
pub struct SharedFrameInfo {
    /// An opaque ID understood by the matching platform runner.
    pub handle: u64,
    pub width: u32,
    pub height: u32,
    /// Always RGBA8888 (sRGB-encoded bytes in a BGRA-ordered surface), the
    /// identical pixels every other path produces.
    pub format: &'static str,
}

/// A rendered frame that stayed on the GPU as a DMA-BUF (the Linux zero-copy
/// Viewer path): the exported file descriptor plus the dimensions, stride,
/// offset and DRM format/modifier the GTK embedder needs to import it as an
/// `EGLImage`. The Linux sibling of [`SharedFrameInfo`]. The fd stays valid
/// across frames (the same texture is re-used) and only changes when the comp is
/// resized.
#[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
pub struct SharedFrameInfoLinux {
    pub fd: i32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub offset: u32,
    /// The DRM fourcc (`DRM_FORMAT_ABGR8888`, memory order R,G,B,A).
    pub drm_fourcc: u32,
    /// The DRM modifier (`DRM_FORMAT_MOD_LINEAR` = 0 on the linear-tiling path).
    pub modifier: u64,
    /// Which card the buffer is on, as the kernel names it: the `(major, minor)`
    /// of its render node (`/dev/dri/renderD*`). The runner compares it with
    /// the card Flutter draws with and refuses a texture from another one,
    /// which a laptop with two cards otherwise crashes on (see
    /// `lumit_gpu::drm`). `None` when the driver does not say.
    pub render_node: Option<(u32, u32)>,
    /// The same card's primary node (`/dev/dri/card*`), for a display driver
    /// that can only name its own primary node. The two kinds are different
    /// files with different numbers, so each is only compared with its own.
    pub primary_node: Option<(u32, u32)>,
}

/// The inputs one export needs beyond the document itself: the comp's audio
/// jobs, mixed exactly as playback mixes them. The exporter builds its own
/// renderer and drives the same walk the Viewer does, so nothing else
/// crosses.
pub struct ExportInputs {
    pub audio: Vec<AudioJob>,
}

/// The VRAM cache's default byte budget: 512 MiB (~60 full-res 1080p display
/// textures, proportionally more at any preview scale). Settings →
/// Performance overrides it through the bridge.
pub const DEFAULT_VRAM_CACHE_BYTES: usize = 512 * 1024 * 1024;

/// The preview scale as a small integer: thousandths of the scale the composite
/// actually ran at. Not part of any cache key any more (the content hash covers
/// quality) — it travels with a frame as *provenance*, so a consumer that thinks
/// in positions rather than hashes can still say "the finest held picture of
/// this frame" (the Scopes panel, which needs the numbers in a frame at any
/// size).
#[must_use]
pub fn preview_scale_q(quality: Quality) -> u16 {
    (composite_scale(quality) * 1000.0)
        .round()
        .clamp(0.0, 65535.0) as u16
}

/// Where a cached frame came from: the position and preview scale it was made
/// for. Deliberately NOT part of its name — two positions with identical content
/// share one entry, and this then records whichever asked for it first — but kept
/// because a hash alone cannot answer "is there any picture of frame 12?".
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FrameProvenance {
    pub comp: Uuid,
    pub frame: u64,
    pub scale_q: u16,
    /// The quality the frame was made at, which is what makes the position
    /// answerable *and* checkable: a positional consumer can recompute the
    /// content name this position has now at this quality, and so tell the
    /// picture of frame 12 from a picture frame 12 used to show.
    pub quality: Quality,
}

/// A frame's name in the VRAM cache: its content hash, plus the channel order
/// the display encode ran in (a BGRA frame cannot stand in for an RGBA one, and
/// one build uses one order, so this only ever holds one value in practice).
type FrameTextureKey = (u128, bool);

/// How many demotion read-backs may be in flight at once. Each holds a staging
/// buffer the size of one frame (four 1080p frames ≈ 32 MB). A burst of
/// evictions beyond it drops the extra frames, which costs a re-render, except
/// a shed's, which reads more back within the memory the ledger will reserve.
///
/// **This cap, rather than a cost threshold, is what bounds the ladder's
/// traffic — a deliberate deviation from docs/06 §5.3.** The spec says to demote
/// only when a frame's recompute cost exceeds the cost of reading it back, and
/// that is the right idea; the trouble is that the number available to compare is
/// not the frame's cost. A composite is *submitted* to the graphics card and the
/// call returns, so the wall-clock the renderer can measure around it is the
/// submit, not the work — a frame that takes the card 8 ms can measure under one.
/// A threshold on that would gate the ladder on noise. The read-back costs the
/// worker no waiting at all now (it is encoded and collected later), so the real
/// cost is bus traffic, and a hard ceiling on how much of it can be in flight
/// bounds that directly and honestly. The cost hint is still measured and still
/// used — for eviction *ordering*, which is comparative and where a noisy number
/// is good enough.
const MAX_DEMOTIONS_IN_FLIGHT: usize = 4;

/// How many display textures are kept for re-use after they leave the VRAM
/// cache ([`HeadlessRenderer::upload_frame_texture`]).
///
/// Four, because these textures are not counted against the VRAM budget: they
/// are memory on the card that the meter does not show. Four frames is 32 MB at
/// 1080p, which is small beside the default budget, and it is more than enough
/// for the promotions of one playback pass — a pass promotes one frame at a
/// time, and the texture of the frame before it is usually free again.
const MAX_POOLED_TEXTURES: usize = 4;

struct Demotion {
    _room: Option<lumit_budget::Reservation>,
    transfer: crate::profile::viewer::Transfer,
    key: u128,
    bgra: bool,
    cost_ms: u32,
    provenance: FrameProvenance,
    pending: preview_codec::Readback,
    /// True when the frame is still on the card and this is a *copy* for the
    /// tiers below, not a frame on its way out ([`HeadlessRenderer::start_backup`]).
    /// The frame is then marked as held below when the copy lands, so a later
    /// eviction does not read the same pixels a second time.
    backup: bool,
}

pub struct DemotedFrame {
    /// The frame's content hash: the same name every tier files it under, which
    /// is what lets a frame come back up without anyone knowing where it went.
    pub key: u128,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub bgra: bool,
    pub cost_ms: u32,
    pub provenance: FrameProvenance,
}

pub struct Promotion<'a> {
    pub key: u128,
    pub bgra: bool,
    pub width: u32,
    pub height: u32,
    pub bytes: &'a [u8],
    pub cost_ms: u32,
    pub provenance: FrameProvenance,
}

impl DemotedFrame {
    #[must_use]
    pub fn promotion(&self) -> Promotion<'_> {
        Promotion {
            key: self.key,
            bgra: self.bgra,
            width: self.width,
            height: self.height,
            bytes: &self.bytes,
            cost_ms: self.cost_ms,
            provenance: self.provenance,
        }
    }
}

/// One cached display texture. Costed by its pixel footprint — display
/// textures are 4 bytes per pixel in either channel order.
#[derive(Clone)]
struct FrameTexture {
    staged: bool,
    texture: std::sync::Arc<wgpu::Texture>,
    provenance: FrameProvenance,
    /// True when this frame is known to be held below as well — because it
    /// arrived by being promoted UP the ladder
    /// ([`HeadlessRenderer::upload_frame_texture`]), or because the idle backup
    /// has since copied it down ([`HeadlessRenderer::start_backup`]). Evicting
    /// one of these needs no read-back, which is what stops a scrub over a span
    /// larger than the cache from reading the same frames off the card again
    /// and again.
    from_lower_tier: bool,
    /// What the frame cost to make, in milliseconds — kept beside the texture so
    /// a copy made for the tiers below can carry the same ranking the store
    /// evicts by. The cache keeps its own copy of this for eviction; this one is
    /// for the frames that leave by being *copied* rather than evicted, which
    /// never go through the eviction path that reports it.
    cost_ms: u32,
}

/// One source decode a prefetcher should perform ahead of the playhead:
/// exactly what the render's own decode would ask for, so filing the result
/// under [`HeadlessRenderer::preload_decoded`] makes that render a cache hit.
pub struct PrefetchWant {
    pub item: Uuid,
    pub source: lumit_media::sequence::MediaSource,
    pub frame: usize,
    pub target_width: Option<u32>,
    pub planes: Option<(u32, u32)>,
}

/// A frame composited and display-encoded but not yet shown, still on the
/// graphics card — the payload of the playback scheduler's ring buffer
/// (docs/impl/playback-scheduler.md §5). Rendering and presenting used to be
/// one call (`render_to_shared`); splitting them is what lets the worker
/// render frames AHEAD of the clock and present each one only when it is due,
/// so one slow frame spends the slack the cheap frames before it banked.
/// Holding one costs its texture's VRAM and nothing else; dropping it frees
/// that. It is only valid on the renderer that made it.
#[derive(Clone)]
pub struct PreparedFrame {
    /// A share of the cached texture, not a texture of its own. The share is
    /// what tells the pool of textures for re-use that a present still needs
    /// this one ([`HeadlessRenderer::upload_frame_texture`]).
    texture: std::sync::Arc<wgpu::Texture>,
    /// How far a node graph composition's picture reaches past the frame, for
    /// the Viewer's outline. `None` for every other frame.
    reach: Option<crate::realise::Reach>,
    cut: bool,
}

impl PreparedFrame {
    #[must_use]
    pub fn reach(&self) -> Option<crate::realise::Reach> {
        self.reach
    }

    #[must_use]
    pub fn cut(&self) -> bool {
        self.cut
    }

    /// The frame's ACTUAL pixel dimensions — the comp size times the preview
    /// scale the composite ran at, not the logical comp size. Every present
    /// path sizes its shared surface off these, so a coarser tier shares a
    /// genuinely smaller texture.
    ///
    /// Public and platform-independent on purpose: it is the one thing a
    /// present path can ask a prepared frame without owning a transport, so
    /// the field has a reader on macOS too, which has no transport yet.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.texture.width(), self.texture.height())
    }
}

impl HeadlessRenderer {
    fn export_texture(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Result<wgpu::Texture, String> {
        let (shown, cw, ch) = self.preview_display_texture(doc, comp_id, frame, quality)?;
        let Some(parts) = self.parts.as_ref() else {
            return Err("headless preview: renderer is unavailable after an earlier fault".into());
        };
        if (cw, ch) == (shown.width(), shown.height()) {
            return Ok(shown);
        }
        // A coarse tier composited smaller: brought back up on the card, as
        // `render_preview` does at a scale of one.
        let full = parts.colour.display_scaled(
            &self.gpu,
            &shown,
            cw,
            ch,
            lumit_gpu::DisplayParams::NEUTRAL,
        );
        Ok(full)
    }

    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pub(crate) fn encoder_device(
        &self,
    ) -> Option<lumit_media::decode::vulkan::renderer_device::MediaDevice> {
        let queues = self.gpu.video_queues.as_ref()?;
        if queues.encode_operations == 0 {
            return None;
        }
        self.video_sources.media_device()
    }

    #[cfg(all(windows, feature = "desktop-vulkan"))]
    pub fn export_resolve_frame(
        &self,
        frame: &PreparedFrame,
    ) -> Result<crate::resolve_vulkan::Picture, String> {
        crate::resolve_vulkan::publish(&self.gpu, &self.transfer_source(&frame.texture))
    }

    // A transfer would move a texture out of the layout Flutter is sampling.
    // Only make a private snapshot when a live native publication needs one.
    fn transfer_source(&self, texture: &Arc<wgpu::Texture>) -> wgpu::Texture {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if self.viewer_readers.contains(texture) {
            if let Some(parts) = &self.parts {
                let snapshot = parts.colour.snapshot_display(&self.gpu, texture);
                self.gpu.flush();
                return snapshot;
            }
        }
        texture.as_ref().clone()
    }

    /// Read a held frame's pixels back off the card, as tight 8-bit bytes in
    /// the channel order it is held in — `(width, height, bytes)`.
    ///
    /// For the Scopes: a frame the Viewer is showing from the card is the frame
    /// they should trace, and reading it back is a copy where compositing it
    /// again was a render. This one waits for the card, which is the right
    /// trade for a trace — it is throttled to a few a second and was paying
    /// for a whole composite — and the wrong one for anything on the
    /// preview's critical path, which is what [`Self::start_backup`] and the
    /// demotions use the asynchronous read-back for. Does not touch the
    /// entry's eviction recency. `None` when the frame is not held, or the
    /// read-back fails.
    #[must_use]
    pub fn read_back_frame_texture(&self, key: u128, bgra: bool) -> Option<(u32, u32, Vec<u8>)> {
        let held = self.frame_textures.peek(&(key, bgra))?;
        let parts = self.parts.as_ref()?;
        let bytes = parts
            .colour
            .readback8(&self.gpu, &self.transfer_source(&held.texture))
            .ok()?;
        Some((held.texture.width(), held.texture.height(), bytes))
    }
}

/// The comp audio-jobs walk WITHOUT the GPU renderer — the seam audio playback
/// prepares through, so building a mix never queues behind a slow comp render.
///
/// # In plain terms
///
/// "Which layers make sound, and where do they land on the timeline?" needs no
/// graphics card to answer — only the document and a quick look at each media
/// file (does it carry an audio stream?). [`HeadlessRenderer`] used to own this
/// walk, which meant asking for audio jobs meant owning a whole GPU renderer;
/// now the walk stands alone and the renderer simply holds one of these. The
/// bridge's audio-playback path holds its own, so preparing sound never waits
/// for a picture.
///
/// It is the headless twin of `AppState::comp_audio_jobs` (docs/09 §6): every
/// audible footage layer with an audio stream, its span mapped to the comp
/// timeline, plus nested Precomp layers' contents scaled by their carrier
/// Volumes. A soloed sound silences non-soloed audio per comp, as a soloed
/// picture hides the other pictures. The has-audio probe result is cached per item, so each file is probed
/// at most once per session.
///
/// At the comp being mixed the walk leaves routing and solo to the desk
/// ([`crate::mix::graph::build_graph`]): each layer's jobs are filed under it
/// as they are, a muted layer has none, and the Bus layers and muted strips
/// are read off the comp by the desk itself. A [`Self::folded`] builder
/// still folds them into the jobs, for a reader that sums jobs without a
/// desk.
#[derive(Default)]
pub struct AudioJobsBuilder {
    /// The one layer that is heard whatever the switches say — see
    /// [`AudioJobsBuilder::layer_audio_jobs`]. `None` for every ordinary mix,
    /// which is the comp as it actually sounds.
    heard: Option<Uuid>,
    fold: bool,
    asked: Option<std::collections::HashSet<SoundSource>>,
}

mod audio_sources;

pub(crate) mod sound;

/// Which display target a composite is presented into: the Viewer's own
/// RGBA8, the shared-texture Viewer's BGRA8 (ANGLE matches share handles
/// against B8G8R8A8 configs and declines silently otherwise), or the
/// sixteen-bit target an export at that depth reads back.
///
/// Composite, colour and view are identical in all three — only the bucket the
/// finished frame lands in differs, which is what keeps preview and export the
/// same picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Present {
    Rgba8,
    Bgra8,
    Rgba16,
    /// **The one present that is not a display**: the composite as it stands,
    /// scene-linear, with no view transform and no encoding curve.
    ///
    /// For OpenEXR export (docs/06 §7.4a), whose whole point is to hold the
    /// scene rather than a picture of it. Running the display transform on the
    /// way into one would bake the Viewer's own way of looking into the file,
    /// and every value above white would go with it.
    LinearF32,
}

/// The scale the compositor should composite at for `quality`: the Viewer's
/// display scale when auto resolution asks for less than full, else 1.0.
/// Export always renders with the default quality, so it composites at 1.0
/// and the preview == export identity is untouched.
fn composite_scale(quality: Quality) -> f32 {
    if quality.auto_res {
        quality.display_scale.min(1.0)
    } else {
        1.0
    }
}

/// The on-disk path a footage item points at (absolute when known, else the
/// stored relative path) — the same resolution the bridge's decode path uses.
pub(crate) fn footage_path(f: &FootageItem) -> PathBuf {
    media_path(&f.media)
}

/// Where a media reference points on this machine: the session's absolute path,
/// falling back to the stored relative one when there is none (an unsaved
/// project has nothing to be relative to). The same rule for an item's original
/// and for its proxy.
pub(crate) fn media_path(m: &lumit_core::model::MediaRef) -> PathBuf {
    if m.absolute_path.is_empty() {
        PathBuf::from(&m.relative_path)
    } else {
        PathBuf::from(&m.absolute_path)
    }
}

pub(crate) fn footage_source(f: &FootageItem) -> lumit_media::sequence::MediaSource {
    lumit_media::sequence::MediaSource {
        path: footage_path(f),
        sequence_fps: f.sequence_fps(),
        source_layer: f.source_layer,
        render_pass: f.interpretation.render_pass.clone(),
        interpret: crate::source::interpretation(f),
        stamp: None,
    }
    .stamped()
}

/// Which source frames of each footage item an export of `comp_id` by `spec`
/// reads: the frame under each one it writes, with whatever a frame blend,
/// a temporal effect, motion blur or an edit point beside it reads as well.
/// What tells a machine without the originals which parts of them to ask
/// for.
///
/// It runs the plan the export itself runs, once for every frame it writes,
/// so the two cannot want different frames. Gives up, with what it has, once
/// `stop` is set. Any thread but the UI's: a long comp is a long walk.
#[must_use]
pub fn source_frames_used(
    doc: &Arc<Document>,
    comp_id: Uuid,
    spec: &crate::export::ExportSpec,
    stop: &std::sync::atomic::AtomicBool,
) -> HashMap<Uuid, std::collections::BTreeSet<usize>> {
    let mut used: HashMap<Uuid, std::collections::BTreeSet<usize>> = HashMap::new();
    let overridden = crate::export::apply_render_overrides(doc, &spec.render_options());
    let doc = overridden.as_ref().unwrap_or(doc);
    let Some(comp) = doc.comp(comp_id) else {
        return used;
    };
    let mut probes: HashMap<Uuid, (lumit_media::sequence::MediaSource, Probe)> = HashMap::new();
    for id in lumit_core::model::comp_footage_items(doc, comp) {
        if let Some(ProjectItem::Footage(f)) = doc.item(id) {
            let src = footage_source(f);
            let probe = probe_item(&src);
            probes.insert(id, (src, probe));
        }
    }
    // The originals as probed above, and no proxies, which is what this walk
    // has always planned against.
    struct Originals<'a>(&'a HashMap<Uuid, (lumit_media::sequence::MediaSource, Probe)>);
    impl SourceProbes for Originals<'_> {
        fn probe(&self, item: Uuid) -> SourceProbe {
            seen(self.0.get(&item).map(|(_, p)| p))
        }
    }
    fn note(job: &CompJob, used: &mut HashMap<Uuid, std::collections::BTreeSet<usize>>) {
        for cut in &job.cuts {
            match cut {
                crate::decode::Cut::Neighbour(_, clip)
                | crate::decode::Cut::Moment(_, Some(clip))
                | crate::decode::Cut::Under(_, Some(clip)) => note(clip, used),
                crate::decode::Cut::Moment(_, None) | crate::decode::Cut::Under(_, None) => {}
            }
        }
        if job.slate {
            return;
        }
        let frames = used.entry(job.item).or_default();
        frames.insert(job.source_frame);
        frames.extend(job.blend.map(|(ceil, _)| ceil));
        frames.extend(job.temporal.iter().map(|(_, frame)| *frame));
        for sample in &job.shutter {
            frames.insert(sample.source_frame);
            frames.extend(sample.blend.map(|(ceil, _)| ceil));
        }
    }
    let fps = comp.frame_rate.fps().max(1.0);
    let (first, end) = crate::export::frame_span(comp, spec);
    for frame in first..end {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let jobs = plan_comp_frame_held(
            doc,
            comp,
            frame as f64 / fps,
            spec.render.quality,
            &Originals(&probes),
            None,
        );
        for job in &jobs {
            note(job, &mut used);
        }
    }
    // The parts asked for are parts of the file, so frames counted the way
    // the item is interpreted are turned back into the file's own.
    for (id, frames) in &mut used {
        let Some((src, _)) = probes.get(id) else {
            continue;
        };
        let it = src.interpret;
        if it.is_plain() {
            continue;
        }
        let Ok(index) = crate::media_index::load_or_build_index(src) else {
            continue;
        };
        let raw = index.entries.len();
        *frames = frames.iter().flat_map(|n| it.raw_frames(*n, raw)).collect();
    }
    used
}

/// [`Probe::Slate`] — none of them is an error, they are the states the slate
/// exists for. A readable file with no video stream (audio-only) is
/// [`Probe::NoVideo`] instead: also not an error, but the opposite treatment —
/// no slate, no picture at all, since flagging a valid audio-only source as
/// "missing" would be actively wrong. A clean video caches its exact rate and
/// frame count, warming the on-disk frame index so the decoder open reuses it.
pub(crate) fn probe_item(src: &lumit_media::sequence::MediaSource) -> Probe {
    if !lumit_media::is_file(src.on_disk()) {
        return Probe::Slate;
    }
    let Ok(probe) = crate::media_index::probe(src) else {
        return Probe::Slate;
    };
    let Some(video) = probe.video.as_ref() else {
        return Probe::NoVideo;
    };
    let Ok(index) = crate::media_index::load_or_build_index(src) else {
        return Probe::Slate;
    };
    Probe::Ok {
        fps: video.fps(),
        frames: index.frame_count(),
        width: video.width,
        height: video.height,
    }
}

/// Hand Measure the frame size of footage just probed, which the document
/// does not keep.
fn note_frame(item: Uuid, probe: &Probe) {
    if let Probe::Ok { width, height, .. } = probe {
        lumit_core::fx::drivers::measure::note_footage_frame(item, *width, *height);
    }
}

#[derive(Clone, Default)]
struct Probes {
    /// Probe results by footage id, kept beside the source they were read
    /// from, so a relink or a run of stills read at a new rate probes again.
    originals: HashMap<Uuid, (lumit_media::sequence::MediaSource, Probe)>,
    /// The same, for each item's **proxy** file, kept beside its source rather
    /// than under the id alone, so attaching a different proxy (or the one
    /// MAKE-PROXY has just written) probes again instead of answering about a
    /// file that is no longer the one referenced.
    proxies: HashMap<Uuid, (lumit_media::sequence::MediaSource, Probe)>,
}

/// A thread that probes files a little before playback reaches them
/// ([`HeadlessRenderer::cut_wants`]).
///
/// Nothing waits on it. An answer that is not back when a frame asks is
/// simply made on the spot ([`ProbeView`]), and the two are the same answer.
struct ProbeAhead {
    tx: std::sync::mpsc::SyncSender<(Uuid, lumit_media::sequence::MediaSource)>,
    rx: std::sync::mpsc::Receiver<(Uuid, lumit_media::sequence::MediaSource, Probe)>,
    /// What has been sent and not yet answered, so a file is sent once.
    /// Emptied when it grows: an item deleted while its answer was pending
    /// never comes off it, and the worst a second probe does is cost time.
    asked: std::collections::HashSet<Uuid>,
}

impl ProbeAhead {
    /// How many files may wait either side of the thread. A second of even
    /// the fastest cutting is a handful. Past it a file is left for the
    /// frame that first needs it.
    const WAITING: usize = 32;

    fn start() -> Self {
        let (tx, jobs) = std::sync::mpsc::sync_channel::<(Uuid, lumit_media::sequence::MediaSource)>(
            Self::WAITING,
        );
        let (done, rx) = std::sync::mpsc::sync_channel(Self::WAITING);
        // A thread that will not start leaves every job unanswered, and
        // every file is then probed when its frame asks, as before.
        let _ = std::thread::Builder::new()
            .name("lumit-probe-ahead".into())
            .spawn(move || {
                while let Ok((item, src)) = jobs.recv() {
                    let probe = probe_item(&src);
                    let _ = done.try_send((item, src, probe));
                }
            });
        Self {
            tx,
            rx,
            asked: std::collections::HashSet::new(),
        }
    }

    fn turn(&mut self, probes: &mut Probes, coming: &[&FootageItem]) {
        while let Ok((item, src, probe)) = self.rx.try_recv() {
            self.asked.remove(&item);
            note_frame(item, &probe);
            probes.originals.insert(item, (src, probe));
        }
        if self.asked.len() > 1024 {
            self.asked.clear();
        }
        for f in coming {
            let src = footage_source(f);
            let known = probes
                .originals
                .get(&f.id)
                .is_some_and(|(cached, _)| *cached == src);
            if !known && self.asked.insert(f.id) && self.tx.try_send((f.id, src)).is_err() {
                self.asked.remove(&f.id);
            }
        }
    }
}

/// The renderer's own probe cache, seen through the pipeline's one media
/// question ([`SourceProbes`]), so the decode planner and the frame-key stamper
/// read one answer about a file and cannot disagree about what it is.
///
/// **A file is probed the first time a frame asks about it.** A probe opens
/// the file and loads or builds its frame index. Probing everything a comp
/// could show before its first frame made that frame wait for every file of a
/// long cut, when it shows three of them. An answer is kept for as long as
/// the renderer lives, so each file is still probed once.
///
/// Only what the planner and the stamper ask about is probed, and neither
/// asks about a layer placed for its sound alone, so a video on an audio-only
/// layer is never opened for its picture.
pub(crate) struct ProbeView<'a> {
    doc: &'a Document,
    probes: &'a RefCell<Probes>,
}

impl SourceProbes for ProbeView<'_> {
    fn probe(&self, item: Uuid) -> SourceProbe {
        let Some(ProjectItem::Footage(f)) = self.doc.item(item) else {
            return SourceProbe::Unprobed;
        };
        let Ok(mut probes) = self.probes.try_borrow_mut() else {
            return SourceProbe::Unprobed;
        };
        // A proxy that is no longer in use is forgotten, so one attached
        // again later is probed again and not believed from last time.
        if self.doc.proxy_in_use(item).is_none() {
            probes.proxies.remove(&item);
        }
        // Checked against the source too, path and rate, so a relinked item
        // or a run of stills read at a new rate probes again rather than
        // keeping an answer about the old one.
        let src = footage_source(f);
        match probes.originals.get(&item) {
            Some((cached, probe)) if *cached == src => seen(Some(probe)),
            _ => {
                let probe = probe_item(&src);
                let answer = seen(Some(&probe));
                note_frame(item, &probe);
                probes.originals.insert(item, (src, probe));
                answer
            }
        }
    }

    fn proxy_probe(&self, item: Uuid) -> SourceProbe {
        let Some(proxy) = self.doc.proxy_in_use(item) else {
            return SourceProbe::Unprobed;
        };
        let Ok(mut probes) = self.probes.try_borrow_mut() else {
            return SourceProbe::Unprobed;
        };
        // A proxy is one file, never a numbered run: it stands in for the
        // whole of the original, however many files that was. It is a copy of
        // the same frames, so it is read the way its original is.
        let src = lumit_media::sequence::MediaSource {
            path: media_path(proxy),
            interpret: match self.doc.item(item) {
                Some(ProjectItem::Footage(f)) => crate::source::interpretation(f),
                _ => lumit_media::interpret::Interpretation::default(),
            },
            ..Default::default()
        }
        .stamped();
        match probes.proxies.get(&item) {
            Some((cached, probe)) if *cached == src => seen(Some(probe)),
            _ => {
                let probe = probe_item(&src);
                let answer = seen(Some(&probe));
                probes.proxies.insert(item, (src, probe));
                answer
            }
        }
    }
}

pub(crate) fn seen(probe: Option<&Probe>) -> SourceProbe {
    match probe {
        None => SourceProbe::Unprobed,
        Some(Probe::NoVideo) => SourceProbe::AudioOnly,
        Some(Probe::Slate) => SourceProbe::Missing,
        Some(Probe::Ok {
            fps,
            frames,
            width,
            height,
        }) => SourceProbe::Video {
            fps: *fps,
            width: *width,
            height: *height,
            frames: *frames,
            // The has-audio question is answered by `AudioJobsBuilder`,
            // which probes for it separately; the picture path never asks.
            audio: false,
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod tests;

/// The renderer every test borrows, over the one device and set of compiled
/// engines the process shares (`lumit_gpu::test_support`).
///
/// # In plain terms
///
/// Building a renderer means opening the card and compiling every shader,
/// which is most of a second and several seconds respectively — and every one
/// of a hundred-odd tests used to do it. Now the first test builds the slow
/// parts once and the rest borrow them: [`HeadlessRenderer::shared`] hands
/// out a renderer whose caches, probes and decoders are brand new (so tests
/// that assert on cache behaviour see exactly what they always saw) around
/// engines that are not. When the test drops it, the engines go back for the
/// next test.
///
/// Test-only: `cfg(test)` here, or the `test-fixtures` feature the crate's
/// own dev-dependency turns on. A test that needs a *second* renderer beside
/// this one, or its own device to lose, still calls [`HeadlessRenderer::new`].
#[cfg(any(test, feature = "test-fixtures"))]
pub mod test_support;

mod setup;

mod decode_jobs;

mod frame_textures;

mod presentation;

mod preview;

mod card_reads;
pub mod namer;
