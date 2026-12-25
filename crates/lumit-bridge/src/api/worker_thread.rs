use std::sync::mpsc::Receiver;

use crate::api::composition::{BridgePlaybackMode, BridgeShuttleAudio};
use flutter_rust_bridge::frb;
use lumit_render::headless::HeadlessRenderer;

// The quality policy is v0's, shared rather than copied: two implementations of
// "what does a scale of 0.5 mean for the decode" would drift, and the two
// frontends would then decode at different sizes for the same on-screen scale.
use crate::render::quality_for;
use cut::{set_prefix, viewed};
use dropper::cut_patch;
#[cfg(not(target_arch = "wasm32"))]
use dropper::sample_layer_alone;
#[cfg(target_arch = "wasm32")]
use dropper::soloed;
use frame_watch::{profile_of, watched};
#[cfg(not(target_arch = "wasm32"))]
use scope::trace_scope;
use uuid::Uuid;
use views::{close_view, ground_of, set_view, viewed_kept, viewed_through, Viewed};
#[cfg(target_arch = "wasm32")]
use web::{sample_pixels, trace_scope};

mod ahead;
mod cache_bar;
use cache_bar::*;
mod idle;
use idle::*;
mod playback_clock;
use playback_clock::*;
mod lifecycle;
use lifecycle::*;
mod requests;
use requests::*;
mod cache_transfers;
use cache_transfers::{
    card_backed_up, collect_disk_loads, drain_demotions, line_up_frame, Unparked,
};
mod cut;
mod dropper;
mod frame_watch;
mod item;
mod over_budget;
#[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
mod paced;
mod panics;
mod playback_picture;
mod playback_schedule;
use playback_schedule::{play_one_frame, start_playback};
pub(crate) mod preview;
use preview::{
    publish_preview, render_comp_with_preview, render_edit_preview, RenderCompRequestWithPreview,
};
mod presentation;
use lumit_render::profile::viewer as frame_trace;
use presentation::{prepare_frame, publish_frame};
#[cfg(any(windows, target_os = "macos"))]
mod resolve;
mod scope;
mod scrub;
mod sharpen;
mod shuttle;
mod staged;
pub(super) mod viewer_engines;
mod views;
#[cfg(target_arch = "wasm32")]
mod web;

// Each frame type is only constructed by its own platform's `publish_frame`, so
// importing both unconditionally would warn on one of them in every build.
// Windows and macOS share the handle-shaped frame: an opaque integer naming a
// surface (an NT handle there, an `IOSurfaceID` here) plus its size, which is
// why they share this import, the `publish_zero_copy` body and the Dart
// `RenderedSharedTexture` case.
#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
use crate::api::state::BridgeSharedFrameInfo;
#[cfg(all(
    target_os = "linux",
    feature = "shared-texture-linux",
    not(feature = "desktop-vulkan")
))]
use crate::api::state::{BridgeDrmNode, BridgeSharedFrameInfoLinux};

use crate::api::{
    composition::CompositionReference,
    layer::LayerReference,
    project::ProjectReference,
    state::{WorkerResponse, WorkerResponseStream},
    BridgeError,
};

#[frb(ignore)]
pub struct WorkerState {
    /// The session's renderer, owned outright by this thread — no lock, because
    /// nothing else touches it. Every `publish_frame` variant reads it.
    pub renderer: HeadlessRenderer,
    pub project: ProjectReference,
    /// Playback, when it is running. `None` means the worker is idle and blocks
    /// waiting for something to do.
    playback: Option<Playback>,
    /// Whether this thread is running at its playing priority
    /// ([`playback_priority`]).
    prioritised: bool,
    /// The document as the Viewer's views look at it, kept between frames
    /// ([`viewed_kept`]).
    viewed: Vec<Viewed>,
    /// The newest Scopes trace of each lane asked for while playing, kept for
    /// the moment after the next picture.
    scope_waiting: Vec<RenderScopeRequest>,
    /// The leg last played: its composition, first frame and last. The same
    /// again is a loop ([`Playback::loops_to`]).
    last_leg: Option<(Uuid, u64, u64)>,
    /// Frames the disk tier's queue had no room for, to be offered again
    /// ([`drain_demotions`]).
    unparked: std::collections::VecDeque<Unparked>,
    /// When the picture after the last one shown was due, in every-frame
    /// playback. The next run starts on it, so a loop turns on the beat
    /// instead of cutting its last frame short.
    present_due: Option<web_time::Instant>,
    /// The decode-ahead thread (docs/impl/playback-scheduler.md §5): playback
    /// posts the source decodes coming frames will need, and files the results
    /// into the renderer's cache, so decode runs alongside compositing rather
    /// than before it.
    prefetcher: lumit_render::prefetch::Prefetcher,
    /// Which Viewer view the worker is serving (docs/impl/multi-viewer.md
    /// §2.1). Latched by every request that says what a view is showing, and
    /// read by the publish paths, the look and the shared-texture pool, so a
    /// drag preview does not have to name a view the request before it named.
    ///
    /// An atomic because the two profiler sinks are closures installed on the
    /// renderer once and fed from *inside* a render, long before control gets
    /// back to anywhere that could read this thread's own state — the same
    /// reason they take a clone of the reply stream.
    view_id: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// Where the user is looking — the view, comp, frame and scale last shown
    /// — the idle cache-fill's anchor (docs/06 §5.5).
    last_shown: Option<(u32, CompositionReference, u64, f32)>,
    #[cfg(any(windows, target_os = "macos"))]
    resolve_scales: std::collections::HashMap<Uuid, f32>,
    /// The same for every other view, so a picture made before a model was
    /// read or a lens baked is made again in each of them.
    beside_shown: Vec<(u32, CompositionReference, u64, f32)>,
    /// The angle viewer, drawn beside the program while it plays.
    angles: Option<item::AnglesLatch>,
    /// How each Viewer view is looking at the picture — exposure, tone map,
    /// transparency, region, OCIO view. Session state the renderer holds, kept
    /// here as well so it can be put back on a renderer built to replace one
    /// whose device was lost. Without the copy, coming back from a
    /// device reset would quietly *reset the view too*: full exposure, the
    /// built-in transform, the region of interest gone.
    ///
    /// Per view rather than one, because two views exist so they can be looked
    /// at differently. The renderer still holds exactly one, which is what
    /// [`Self::applied_look`] is for.
    looks: std::collections::HashMap<u32, ViewerLook>,
    /// The look the renderer is actually set to, and whose it is. The four
    /// setters are skipped when the view about to render is already the one
    /// the renderer is looking through, so a two-up of one comp does not pay
    /// two look switches a frame for nothing.
    applied_look: (u32, ViewerLook),
    /// Where the Viewer is cutting a layer's effect stack short — the "at
    /// effect" chip, off when `None`.
    ///
    /// Held here rather than carried by every request for the same reason
    /// [`Self::last_shown`] is: it says what the Viewer is *showing*, not what
    /// one render asked for, so playback, the idle fill and every drag preview
    /// see the same picture the scrub did without nine call sites each growing
    /// a parameter. Set by the render request that carries it — the chip
    /// toggling is a render — and cleared by the first request that does not.
    prefix: Option<crate::api::state::prefix::BridgePrefixPoint>,
    /// Each Viewer view's 3D view: a camera placement that stands in for the
    /// named comp's active camera while set. Held here for the reason the
    /// prefix is: it says what the Viewer is looking through, and every render,
    /// playback and drag preview looks through the same. Keyed by view like
    /// [`Self::looks`], so a two-up can show the active camera beside Top.
    camera_views: std::collections::HashMap<u32, ViewLatch>,
    /// A 3D viewport's ground, by view. Put on the renderer with that view's
    /// look.
    grounds: std::collections::HashMap<u32, lumit_render::realise::ViewGround>,
    /// The disk tier (docs/06 §5.4) and its IO thread. Owned here because this
    /// is the thread that has both halves of every hand-off: the renderer whose
    /// evictions fall to disk, and the frame keys to file them under.
    disk: lumit_render::diskio::DiskIo,
    /// Disk frames asked for and not yet arrived: the position each was asked
    /// for (a frame off disk carries only its name, and putting it back on the
    /// card records where it sits), and when it was asked — every-frame
    /// playback gives a young ask a bounded moment to land before compositing
    /// the frame anyway ([`crate::playback::wait_for_disk`]).
    disk_wanted: std::collections::HashMap<u128, DiskWant>,
    /// The frame-name memo ([`crate::names::NameCache`]): a name is a hash of
    /// the whole composition at that frame, and the bar, the look-ahead and
    /// the fill all ask for the same ones — each is computed once per edit.
    names: crate::names::NameCache,
    /// The disk budget last applied, the clear count last honoured, and the
    /// location epoch last opened — all arriving as atomics from the settings
    /// ops (see [`crate::framecache::disk`]).
    applied_disk_budget: u64,
    /// The room on the drive last sent down, and when the drive was last asked
    /// ([`crate::framecache::disk::room`]).
    applied_disk_room: u64,
    disk_room_asked: web_time::Instant,
    seen_disk_clears: u64,
    seen_disk_location: (u64, Option<std::path::PathBuf>),
    card_cache: crate::framecache::vram::CardCache,
    seen_vram_clears: u64,
    /// Frames too big for the memory budget, said once ([`over_budget::tell`]).
    refusals: over_budget::Refusals,
    /// `(used, entries)` last published for the VRAM meter, so an unchanged
    /// cache publishes nothing.
    published_vram: (u64, u64),
    /// What the cache bar's published strip was computed from, so an unchanged
    /// world is not hashed again: what the bar asked for, the document revision,
    /// and each tier's own change counter.
    published_bar: Option<BarFingerprint>,
    /// The strip as last published, and how far the refinement pass has got
    /// through it — see [`publish_cache_bar`]. Kept between turns so a long
    /// composition converges to per-frame truth instead of staying sampled.
    bar_strip: Vec<u8>,
    bar_refined_to: u64,
    bar_anchor: u64,
    /// True when a frame was painted straight into the strip since the last
    /// publish ([`mark_banked`]) — what tells the publish to nudge the
    /// frontend even though the sweep itself wrote nothing new.
    bar_dirty: bool,
    /// When the strip was last published — see [`BAR_MIN_INTERVAL`].
    bar_published_at: web_time::Instant,
    /// True when the idle fill has nothing left to do (everything near the
    /// playhead is held, or the budget is full). Cleared whenever the anchor,
    /// the document or the budget moves.
    fill_exhausted: bool,
    /// True when every frame held on the card is on disk as well, so the idle
    /// backup has nothing to copy ([`idle_backup`]). Cleared whenever a frame
    /// is banked or the disk tier is re-opened, since either can make work.
    backup_exhausted: bool,
    ahead_done: bool,
    ahead_turn: bool,
    /// When to ask again whether the graphics card is back, while a rebuild
    /// has left the renderer on a CPU rasteriser; `None` on a card, or when
    /// the session began on the rasteriser ([`return_to_hardware`]).
    hardware_check: Option<web_time::Instant>,
    /// When the last request arrived — the fill waits out a ~200 ms lull
    /// after it (docs/06 §5.5), so a scrub in progress is never contended.
    last_request: web_time::Instant,
    /// The flare-bake generation this worker has already reacted to.
    /// When the renderer's moves past it, a bake has been queued or has landed
    /// — and a landing is the moment the picture on screen stops being the
    /// right one, because the frame showing was drawn with the lens before it.
    bakes_seen: u64,
    /// The one soloed-layer render the dropper is reading, against the
    /// `(comp, frame, layer, generation)` it was made for — see
    /// [`sample_layer_alone`]. One entry, because the dropper only ever reads
    /// one layer at a time and a pointer drag asks for the same one on every
    /// move.
    layer_sample: Option<LayerSample>,
    /// A frame the user asked for while the render-time column was measuring,
    /// that a tier served instead of a composite — so it has no numbers yet.
    /// The idle turn composites it once more, measured, and discards the
    /// picture (serve the hit, measure afterwards). One slot: only the
    /// frame being looked at is worth the numbers.
    pending_measure: Option<(Uuid, u64, lumit_render::plan::Quality)>,
    sharpen: Option<sharpen::Sharpen>,
    /// The last picture each view showed of each comp, newest last, so going
    /// back to a comp shows it at once while its frame is made ([`stand_in`]).
    // ponytail: capped at 8 and held outside the cache's budget, about 270 MB
    // of the card at 4K; count them against it if that ever matters.
    stand_ins: Vec<(u32, Uuid, lumit_render::headless::PreparedFrame)>,
    /// The still frame last shown, by view, comp and frame: the picture on
    /// screen, a drag's preview included, so a trace of that frame reads it
    /// rather than the document behind it ([`trace_scope`]). Cleared when
    /// playback starts, which shows frames another way.
    presented: Option<(u32, Uuid, u64, lumit_render::headless::PreparedFrame)>,
    /// Turned over by each request as it is sent ([`WorkerSender`]).
    epochs: std::sync::Arc<WorkerEpochs>,
}

impl WorkerState {
    /// Which Viewer view the worker is serving.
    fn view_id(&self) -> u32 {
        self.view_id.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Serve `view` from here until something says otherwise.
    fn set_view_id(&self, view: u32) {
        self.view_id
            .store(view, std::sync::atomic::Ordering::Relaxed);
    }

    /// The 3D view of the view being served, or `None` for its comp's camera.
    fn camera_view(&self) -> Option<ViewLatch> {
        self.camera_views.get(&self.view_id()).copied()
    }

    /// The view the user is working in: the playing one, else the one the
    /// last active render named, or the one being served before either has.
    /// A click in another pane mid-run does not take the run's look away.
    fn active_view(&self) -> u32 {
        if let Some(playback) = &self.playback {
            return playback.view;
        }
        self.last_shown
            .as_ref()
            .map_or_else(|| self.view_id(), |shown| shown.0)
    }

    /// Serve the active view and look its way, for the work that follows it
    /// rather than whichever view rendered last: the fill, the cache bar and
    /// the drag previews.
    fn serve_active(&mut self) -> u32 {
        let view = self.active_view();
        self.set_view_id(view);
        look_at(self, view);
        view
    }
}

/// One outstanding ask to the disk tier: where the frame sits (for the upload
/// that follows) and when it was asked (for the bounded grace).
#[frb(ignore)]
struct DiskWant {
    provenance: lumit_render::headless::FrameProvenance,
    asked: web_time::Instant,
}

/// Name one frame through the worker's memo: computed at most once per
/// document revision however many consumers ask, served as a lookup after
/// that. A file the frame shows is probed the first time a name asks about
/// it, so the first name across an edit point costs that file's probe.
#[frb(ignore)]
fn frame_name(
    state: &mut WorkerState,
    document: &std::sync::Arc<lumit_core::model::Document>,
    revision: u64,
    comp: Uuid,
    frame: u64,
    quality: lumit_render::plan::Quality,
) -> Option<u128> {
    if !crate::framecache::preview_enabled() {
        return None;
    }
    // The name folds in the look the renderer is set to
    // (`named_under_view`), and each view looks its own way, so the memo is
    // keyed by view as well (docs/impl/multi-viewer.md §2.3).
    let view = state.view_id();
    let WorkerState {
        renderer, names, ..
    } = state;
    names.get_or_compute(revision, view, comp, frame, quality.tag(), || {
        renderer.frame_key_presynced(document, comp, frame, quality)
    })
}

/// One soloed-layer render, held for the dropper (see [`sample_layer_alone`]).
#[frb(ignore)]
struct LayerSample {
    /// `(comp, frame, layer, document revision, view, whether its part ids)`,
    /// what this render is of. The revision is what retires it when an edit
    /// lands: every frame is named by its content, and a soloed render is of a
    /// document nobody else holds, so it cannot be named the same way.
    stamp: (Uuid, u64, Uuid, u64, u32, bool),
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// The Viewer's session look, as one value.
///
/// Exactly the five things [`WorkerRequest::SetViewerLook`] carries, kept
/// together for the same reason that message keeps them together: **the
/// renderer must never hold half a look**. One place to set them from means the
/// look survives a renderer being replaced under a device loss, and cannot
/// drift between the message that applies it and the rebuild that restores it.
#[frb(ignore)]
#[derive(Clone, Default, PartialEq)]
struct ViewerLook {
    stops: f64,
    tone_map: bool,
    transparent_background: bool,
    region: Option<[f32; 4]>,
    colour_view: Option<(String, String)>,
    /// A 3D viewport's ground, from [`WorkerState::grounds`] rather than the
    /// look message.
    ground: Option<lumit_render::realise::ViewGround>,
    /// How the view shows models, from its [`ViewLatch`].
    display: lumit_gpu::mesh::display::ModelDisplay,
}

/// One view's 3D view of a comp as the worker holds it: the pose it is drawn
/// through, `None` for the comp's own camera, how it shows models, and for a
/// 3D viewport the draft that leaves out motion blur and the size of the
/// picture it fills, comp pixels round the comp's middle. A canvas of
/// `(0, 0)` is the comp's own size. `matte` is the view's matte view, which a
/// view with no 3D view of its own holds a latch for too.
#[frb(ignore)]
#[derive(Clone, Copy, PartialEq)]
struct ViewLatch {
    comp: Uuid,
    pose: Option<lumit_core::model::CameraPose>,
    draft: bool,
    canvas: (u32, u32),
    display: lumit_gpu::mesh::display::ModelDisplay,
    matte: Option<lumit_core::grade::matte_view::MatteView>,
}

/// Make the renderer look the way `view` looks, if it does not already.
///
/// **The renderer holds exactly one look and there are several views**
/// (docs/impl/multi-viewer.md §2.3), so the view about to render sets its own
/// look first. Skipped when the renderer is already looking that way, which is
/// every frame of an ordinary one-view session and every frame of a two-up
/// whose views agree.
///
/// The frame's *name* already folds the look in
/// (`HeadlessRenderer::named_under_view`), so two views looking at one comp
/// differently bank separate frames and neither can be served the other's.
#[frb(ignore)]
fn look_at(state: &mut WorkerState, view: u32) {
    let mut want = state.looks.get(&view).cloned().unwrap_or_default();
    want.ground = state.grounds.get(&view).copied();
    want.display = state
        .camera_views
        .get(&view)
        .map_or_else(Default::default, |v| v.display);
    if state.applied_look.0 == view && state.applied_look.1 == want {
        return;
    }
    apply_viewer_look(&mut state.renderer, &want);
    state.applied_look = (view, want);
}

/// Put a look on a renderer. The only place these four setters are called.
#[frb(ignore)]
fn apply_viewer_look(renderer: &mut HeadlessRenderer, look: &ViewerLook) {
    renderer.set_display_view(lumit_gpu::DisplayParams::from_stops(
        look.stops,
        look.tone_map,
    ));
    renderer.set_transparent_background(look.transparent_background);
    renderer.set_region(look.region);
    renderer.set_colour_view(look.colour_view.clone());
    renderer.set_ground(look.ground);
    lumit_render::model::show_models(look.display);
}

/// The quality one **still** frame is made and named under — a scrub, a drag
/// preview, or the republish after a lens bake.
///
/// It is the scale the caller asked for, and deliberately **not** scaled by
/// the adaptive tier. The tier is playback's own instrument: it buys a
/// cheaper composite so a run keeps time, and [`playback_quality`] applies it
/// where that trade is being made. Nothing still is being paced.
///
/// The idle fill and the display path must derive this the same way or the
/// fill banks frames the scrub cannot find, so they both come here.
#[frb(ignore)]
fn still_quality(scale: f32) -> lumit_render::plan::Quality {
    quality_for(scale)
}

/// The quality one **playback** frame is made and named under: the run's scale,
/// coarsened by the adaptive tier when the run is Adaptive.
///
/// `tier` is passed rather than read so the trade is visible at the call site,
/// where the cost it explains is measured — and so the distinction from
/// [`still_quality`] can be tested without a global.
#[frb(ignore)]
fn playback_quality(
    scale: f32,
    mode: BridgePlaybackMode,
    tier: u32,
) -> lumit_render::plan::Quality {
    let effective = if matches!(mode, BridgePlaybackMode::Adaptive) {
        scale * crate::realtime::tier_scale(tier)
    } else {
        scale
    };
    quality_for(effective)
}

#[frb(ignore)]
pub enum WorkerRequest {
    #[cfg(any(windows, target_os = "macos"))]
    ResolveFrame(resolve::Request),
    RenderComp(RenderCompRequest),
    RenderCompWithPreview(RenderCompRequestWithPreview),
    RenderEditPreview(super::cut::EditPreview),
    RenderStaged(Option<u64>),
    TraceScope(RenderScopeRequest),
    /// Read the pixels under the dropper (docs/07 §6.1).
    SamplePixels(SamplePixelsRequest),
    /// Make the picture at one graph node — the Node preview panel.
    /// Start playing. The worker paces itself from here until it is stopped or
    /// runs off the end.
    Play(PlayRequest),
    /// Stop playing. Harmless when nothing is playing.
    StopPlayback,
    /// Set the whole of how the Viewer is looking, in one message: exposure
    /// and tone map plus whether the comp's background colour is left
    /// out of the composite while the transparency grid is up. A
    /// *setting*, not a picture: it changes how every frame from here on is
    /// made and display-encoded and nothing about the document. Preview only —
    /// an export builds its own renderer, which nobody sends this to. One
    /// message rather than one per control, so the renderer can never hold
    /// half a look.
    /// A Viewer view's 3D view of `comp`, or `None` for the active camera.
    /// Latched per view like the look, see [`viewed_through`].
    SetCameraView {
        comp: Uuid,
        pose: Option<crate::api::layer::BridgeCameraPose>,
        /// Whose view this is.
        view: u32,
        /// A 3D viewport's: no motion blur, its ground in this colour, and
        /// the picture as wide as its pane.
        draft: bool,
        ground: Option<[f32; 4]>,
        canvas: (u32, u32),
        display: lumit_gpu::mesh::display::ModelDisplay,
    },
    /// A Viewer view's matte view, or `None` for off. Latched per view beside
    /// its 3D view, see [`viewed_through`]. Preview only.
    SetMatteView {
        view: u32,
        matte: Option<lumit_core::grade::matte_view::MatteView>,
    },
    SetViewerLook {
        stops: f64,
        tone_map: bool,
        transparent_background: bool,
        /// The region of interest as comp fractions `[u0, v0, u1, v1]`,
        /// or `None` for the whole frame. It rides the look message
        /// rather than getting one of its own for the same reason the
        /// background flag does: the renderer must never hold half a look, and
        /// this is a way of viewing like the rest of it.
        region: Option<[f32; 4]>,
        /// The OCIO display and view the picture is shown through, or
        /// `None` for the built-in transform. Session state like the exposure
        /// beside it: it changes what every frame from here on is
        /// display-encoded through, and never the document.
        colour_view: Option<(String, String)>,
        /// Whose look this is (docs/impl/multi-viewer.md §2.3).
        view: u32,
    },
    /// A Viewer view has closed. Its pooled shared textures go with it, and
    /// so do its stored look and 3D view: a view id is minted per view and
    /// never reused, so nothing here can be wanted again.
    CloseView(u32),
    /// Draw a footage item or one layer's source on its own, for a footage
    /// view or a layer view (docs/impl/multi-viewer.md §3.6). The picture is
    /// made by compositing a scratch composition built around the item on a
    /// clone of the document, so it goes down the ordinary frame transport and
    /// nothing is committed.
    RenderItem(RenderItemRequest),
}

/// One footage-view or layer-view picture.
#[frb(ignore)]
pub struct RenderItemRequest {
    pub project: ProjectReference,
    pub of: crate::scratch::ScratchOf,
    /// Whether a layer view runs the layer's effect stack (After Effects calls
    /// this the Render tick). A footage view never has one.
    pub effects: bool,
    pub frame: u64,
    pub scale: f32,
    pub size: (u32, u32),
    pub rate: (u32, u32),
    pub frames: u64,
    pub view: u32,
}

/// Start playback of `comp` at `from`.
///
/// **Why the worker plays rather than the frontend driving it.** Playback is a
/// decision made once per frame — which frame is next, is the clock ahead of us,
/// is this mode allowed to skip — and every one of those needs the render cost
/// of the frame just finished. The frontend has none of that. It used to guess:
/// a Flutter `Ticker` polled the audio clock each vsync, worked out a frame, and
/// asked for it, with a hand-rolled in-flight counter to stop the requests
/// piling up. That is a scheduler living on the far side of an FFI boundary from
/// everything it needs to schedule against. The frontend now says "play from
/// here" and paints what arrives.
#[frb(ignore)]
pub struct PlayRequest {
    pub comp: CompositionReference,
    pub from: u64,
    /// Which Viewer view plays. Only this one's frames are published while the
    /// transport runs; the others hold the picture they were last given
    /// (docs/impl/multi-viewer.md §2.5).
    pub view: u32,
    pub mode: BridgePlaybackMode,
    pub scale: f32,
    /// Play the leg backwards, from `from` down to frame zero. The loop modes
    /// are the frontend's: it restarts a leg at the far end, and a ping-pong
    /// asks for every other leg reversed.
    pub reverse: bool,
    /// How many times the comp's rate the leg runs at: the J and L shuttle.
    /// Above 1 the leg keeps time by skipping frames, whatever `mode` says.
    pub speed: u32,
    pub shuttle_audio: BridgeShuttleAudio,
    /// How many times slower than the comp's rate the leg plays: the
    /// Viewer's playback speed. Every frame is shown, and the sound is
    /// slowed with its pitch kept.
    pub slow: u32,
    /// The frame the leg ends on: the end of the work area going forwards,
    /// its start going back. `None` runs to the end of the composition.
    /// Without it the frames past the end of a loop were composited every
    /// time round and never shown.
    pub until: Option<u64>,
    /// The document the mix is to be built from, snapshotted where play was
    /// asked for rather than read on this thread — the mix must be of the comp
    /// as it was when the button was pressed. The sound itself is started here,
    /// after the pre-roll ([`Playback::pre_roll_done`]). `None` on a reverse
    /// leg, which has no sound.
    pub audio: Option<std::sync::Arc<lumit_core::model::Document>>,
}

/// Playback in progress: what is being played, and where it has got to.
///
/// The scheduler shape (docs/impl/playback-scheduler.md §5): renders run AHEAD
/// of the clock into `ring`, a bounded queue of finished frames still on the
/// graphics card, and each is PRESENTED — one cheap GPU copy — only when it is
/// due. The slack is the point: a span of cheap or cached frames fills the
/// ring, and an expensive frame then spends the banked time instead of
/// stalling the picture. How far ahead is `capacity()`, adapted from the
/// measured p95 render cost. Dropping this struct (stop, seek, a new play)
/// drops the ring and every in-flight frame with it — the cancellation edge.
// ponytail: renders are still serial on this one worker thread, so a stop, a
// seek or a new play waits for the frame already in flight. The ceiling is that
// one frame's render — 200 ms for the reference comp at 32 animated layers, by
// the measurement recorded in docs/TODO.md's deferred worker-pool entry —
// against the 15 ms docs/impl/playback-scheduler.md §1 asks for. The trigger is
// that gap seen by hand: dragging the playhead during playback of a heavy comp
// and watching the picture finish the old frame before it follows. The upgrade
// is in-render epoch tokens, the open item under docs/TODO.md "Next -
// engine/bridge follow-ups → Playback scheduler - what remains".
/// How many banked frames count as a full pre-roll, and how long the sound is
/// ever made to wait for them (docs/impl/playback-scheduler.md §5).
const PRE_ROLL_FRAMES: usize = 3;
const PRE_ROLL_BUDGET: std::time::Duration = std::time::Duration::from_millis(150);

#[frb(ignore)]
struct Playback {
    session: u64,
    comp: CompositionReference,
    /// The view that is playing.
    view: u32,
    /// The frame to render next.
    next: u64,
    /// The last frame of the leg: playback ends after it.
    last: u64,
    /// The frame a reverse leg ends on.
    first: u64,
    /// Counting down rather than up. A reverse leg ends after frame zero.
    reverse: bool,
    rate: crate::playback::Rate,
    shuttle: shuttle::Sound,
    /// How many times slower than the comp's rate the leg plays. `fps` is
    /// already divided by it; the sound still counts the comp's seconds.
    slow: u32,
    /// True once the leg has given out its final frame, because `next` cannot
    /// step below zero to say so.
    ended: bool,
    /// True once the pre-roll has been waited out and the clock baselined.
    pre_rolled: bool,
    mode: BridgePlaybackMode,
    scale: f32,
    /// The rate the leg shows frames at, for turning a clock reading into a
    /// frame: the composition's, divided by `slow`.
    fps: f64,
    /// Where playback started, and when — the wall clock's baseline for as long
    /// as no mix is loaded to be master instead.
    from: u64,
    started: web_time::Instant,
    /// When the last frame was shown, which the end of a leg waits a frame
    /// from. `None` before the first present of a run.
    last_presented: Option<web_time::Instant>,
    /// When the next every-frame present falls due — a GRID, stepped by one
    /// comp period per present ([`crate::playback::next_present_due`]), so
    /// loop overhead never compounds into a slower rate. `None` before the
    /// first present of a run; adaptive mode paces on the clock instead.
    next_present_due: Option<web_time::Instant>,
    /// Frames rendered ahead of the clock, oldest first, waiting to be shown.
    ring: std::collections::VecDeque<(u64, playback_picture::PlaybackPicture)>,
    #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
    presenter: Option<paced::Presenter>,
    /// The document revision the ring and the sound were made from. An edit
    /// moves the store's past it, which is how the run hears about one.
    revision: u64,
    heard: u64,
    /// Recent render costs, sizing the ring (`capacity()`).
    costs: crate::playback::CostWindow,
    /// The highest frame whose source decodes have been posted to the
    /// decode-ahead thread this run (the lowest on a reverse leg). A
    /// watermark, not a set: playback frames only move one way in a run, so
    /// "post everything from here to there once" is the whole bookkeeping.
    prefetched_to: Option<u64>,
    /// How far ahead this run has asked about edit points
    /// ([`crate::playback::cut_window`]).
    cut_ahead_to: Option<u64>,
    /// Where the next lap starts, when this leg is one of a loop: it began
    /// and ends where the leg before it did. Nobody says a run loops, the
    /// frontend simply asks for the same leg again.
    loops_to: Option<u64>,
    /// How far into the next lap the tiers have been climbed for.
    turn_lined_to: Option<u64>,
    /// The mix waiting for the sound to be started, once the picture has
    /// banked enough to start with it (the pre-roll,
    /// [`Self::pre_roll_done`]). `None` once the sound has been started, or
    /// when this run never had any.
    pending_audio: Option<std::sync::Arc<lumit_core::model::Document>>,
    /// True while the sound is stopped **because the picture is not keeping the
    /// composition's rate**, as against stopped because the user asked.
    /// Every-frame playback stops the track rather than let it run over a
    /// picture that has fallen out of time with it, and this is what
    /// remembers to start it again — see [`chase_audio`].
    audio_held_for_picture: bool,
    /// How many pictures in a row have gone out when they were due, this one
    /// included. Reset by one late picture. The sound needs
    /// [`AUDIO_REALTIME_FRAMES`] of these before it starts again.
    on_time_run: u32,
    /// Until when the audio clock is not to be believed, because the sound
    /// has just been moved and the move may not have landed yet.
    audio_settles: Option<web_time::Instant>,
    /// How many frames the last [`Self::advance`] had to jump over to catch the
    /// clock. Zero while playback is keeping up.
    ///
    /// **This is the honest measure of "we cannot keep up", and the only one
    /// available.** The worker can time its own render and hand-off, but that is
    /// not the whole bill: decoding the pixels into an image, painting them, and
    /// whatever else the frontend does per frame all happen after the worker has
    /// let go, and it can never see them. Skipping is the *symptom* of all of it
    /// at once — if the clock has moved past a frame we have not drawn yet, the
    /// round trip cost more than its budget, wherever the time went.
    skipped: u64,
    /// What recent presents cost — the copy plus the waits inside
    /// [`present_ring_frame`] — beside `costs`' renders. The pace report's
    /// numbers (see [`Self::report_pace`]).
    present_costs: crate::playback::CostWindow,
    /// When the pace was last printed, so the report stays sparse.
    pace_reported: web_time::Instant,
}

pub struct RenderCompRequest {
    pub comp: CompositionReference,
    pub frame: u64,
    /// Which Viewer view asked. Latched onto [`WorkerState::view`], so the
    /// drag previews and the idle work that follow serve the same view without
    /// each growing a parameter (docs/impl/multi-viewer.md §2.1).
    pub view: u32,
    /// Whether that view is the active one. Only the active view moves the
    /// fill's anchor and the chip, so the other panes of a split Viewer can
    /// render without pulling the fill and the cache bar over to themselves.
    pub active: bool,
    /// Where to cut this layer's effect stack short, or `None` for the picture
    /// as the document has it. Latched onto [`WorkerState::prefix`],
    /// so it describes the Viewer from here until the next render says
    /// otherwise.
    pub prefix: Option<crate::api::state::prefix::BridgePrefixPoint>,
    /// Which of the two playback behaviours this render is for.
    pub mode: BridgePlaybackMode,
    /// The on-screen scale of the Viewer, 1.0 meaning "shown at comp
    /// resolution". Below 1.0 the frame is being displayed smaller than the comp,
    /// so it is decoded smaller too — see [`crate::render::quality_for`].
    pub scale: f32,
}

/// A render of one frame with part of `layer` substituted — the live-drag path.
///
/// Both overrides are optional and independent, so the one request shape serves
/// an effect drag and a transform drag rather than each growing its own worker
/// message. `None` means "leave that part of the layer as the document has it".
/// A scope trace of one frame — the Scopes panel's request.
///
/// It renders the comp to CPU pixels and bins them on the GPU, whichever
/// publish path the Viewer is on: the zero-copy paths never read pixels back, so
/// the trace cannot borrow the Viewer's frame and asks for its own. That is why
/// the panel throttles rather than tracing every frame.
#[frb(ignore)]
pub struct RenderScopeRequest {
    pub comp: CompositionReference,
    pub frame: u64,
    pub scale: f32,
    /// Which traces, each the code `lumit_render` reads: 0 waveform, 1 RGB
    /// waveform, 2 vectorscope, 3 histogram, 4 parade, 5 luma histogram, 6 CIE
    /// xy, 7 vectorscope at 2x. All of them come from the one picture.
    pub kinds: Vec<u32>,
    /// Background, trace, then the R, G and B channel tints, each `[r, g, b]`.
    pub colours: [[u8; 3]; 5],
    /// Which Viewer view the trace reads, so it reads that view's picture.
    pub view: u32,
}

/// One read of the pixels under the dropper — the magnifier's request.
///
/// **Why the worker answers it and not a plain synchronous call.** The pixels
/// only exist where the renderer does, and the renderer is owned outright by
/// this thread (no lock, by design). A sync call would either have to render on
/// Dart's UI isolate or reach across a lock at the one place docs/14 forbids
/// one. So the dropper asks the way the Scopes panel asks, and paints what comes
/// back.
#[frb(ignore)]
pub struct SamplePixelsRequest {
    pub comp: CompositionReference,
    pub frame: u64,
    pub scale: f32,
    /// Which Viewer view the pointer is in, so the read is taken through that
    /// view's own way of looking.
    pub view: u32,
    /// Where to read, as a fraction of the picture: `(0, 0)` its top-left,
    /// `(1, 1)` its bottom-right. **Not a pixel** — see [`sample_pixels`] for
    /// why the caller cannot name one.
    pub u: f64,
    pub v: f64,
    /// The window's side length in pixels, forced odd and capped at
    /// [`MAX_WINDOW`]. Bigger than the magnifier's own grid on purpose: the
    /// frontend follows the pointer inside what it already has, and asks again
    /// only when the pointer nears the edge of it.
    pub window: u32,
    /// Read this layer *alone* instead of the composite — what a depth pick
    /// does, so a hidden depth pass (which never shows in the composite) can
    /// still be read. `None` samples the composite.
    pub layer: Option<LayerReference>,
    /// Read that layer's Part id pass rather than its picture.
    pub part_ids: bool,
}

/// The largest window one read may carry: 129×129 pixels, 66 KiB.
///
/// Chosen to be worth a read — a pointer can travel sixty pixels in any
/// direction before the frontend needs another one — while staying far below
/// the size at which a pixel payload stops being a reading and becomes a frame
/// transport (a 1080p frame is 8 MiB, and 8.8 ms in the codec).
#[frb(ignore)]
pub const MAX_WINDOW: u32 = 129;

/// The way into the render worker. Each send also turns over the epochs of
/// the work it replaces, so a render the worker is part way through can see it
/// is no longer wanted and stop (`lumit_render::cancel`).
#[frb(ignore)]
pub struct WorkerSender {
    tx: std::sync::mpsc::Sender<WorkerRequest>,
    epochs: std::sync::Arc<WorkerEpochs>,
}

/// The render worker has stopped, so a request went nowhere.
#[frb(ignore)]
#[derive(Debug)]
pub struct WorkerGone;

/// What the worker's renders are checked against: `any` turns over with every
/// request, which is what stops the idle fill, and each picture lane turns
/// over with a newer picture for it, which is what stops a frame it replaces.
#[frb(ignore)]
#[derive(Default)]
struct WorkerEpochs {
    stops: std::sync::Mutex<crate::lanes::Lanes>,
    any: lumit_eval::epoch::Epoch,
    lanes: std::sync::Mutex<std::collections::HashMap<u32, PictureLane>>,
}

#[frb(ignore)]
#[derive(Default)]
struct PictureLane {
    epoch: lumit_eval::epoch::Epoch,
    settled: lumit_eval::epoch::Epoch,
    motion: Option<(MotionView, u64)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MotionView {
    project: uuid::Uuid,
    comp: uuid::Uuid,
    mode: BridgePlaybackMode,
    scale: u32,
    active: bool,
}

impl WorkerEpochs {
    fn lane(&self, view: u32) -> lumit_eval::epoch::Epoch {
        self.lanes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(view)
            .or_default()
            .epoch
            .clone()
    }

    fn supersede(&self, view: u32, request: &WorkerRequest, dragging: bool) {
        let mut lanes = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        let lane = lanes.entry(view).or_default();
        let motion = match request {
            WorkerRequest::RenderComp(r) if r.prefix.is_none() => Some((
                MotionView {
                    project: r.comp.project,
                    comp: r.comp.id,
                    mode: r.mode,
                    scale: r.scale.to_bits(),
                    active: r.active,
                },
                r.frame,
            )),
            _ => None,
        };
        // Finish one picture while the pointer moves. The queue retains only
        // the latest pending position. Changes of view settings or a refresh
        // of the current frame still invalidate the picture immediately.
        let moving = matches!((lane.motion, motion), (Some((old_view, old_frame)), Some((view, frame)))
            if old_view == view && old_frame != frame);
        if matches!(request, WorkerRequest::RenderComp(_)) && !dragging {
            lane.settled.bump();
        }
        if !moving {
            lane.epoch.bump();
        }
        lane.motion = motion;
    }
}

impl WorkerSender {
    pub(crate) fn new(tx: std::sync::mpsc::Sender<WorkerRequest>) -> Self {
        Self {
            tx,
            epochs: std::sync::Arc::default(),
        }
    }

    /// Err when the worker has stopped.
    pub(crate) fn send(&self, request: WorkerRequest) -> Result<(), WorkerGone> {
        // A worker can take the new request as soon as send wakes it. Retire
        // the old picture first, so this send cannot cancel its own render.
        if let DrainClass::PictureNewestWins(lane) = classify_request(&request) {
            self.epochs.supersede(lane, &request, sharpen::dragged());
        }
        if let WorkerRequest::RenderComp(req) = &request {
            frame_trace::queued(req.comp.id, req.view, req.frame);
        }
        self.tx.send(request).map_err(|_| WorkerGone)?;
        #[cfg(target_arch = "wasm32")]
        crate::turns::wake();
        // An interrupted idle fill can now find the queued request.
        self.epochs.any.bump();
        Ok(())
    }
}

#[frb(ignore)]
pub fn run_worker(project: ProjectReference, stream: WorkerResponseStream) {
    let (send_to_worker, receive_from_app) = std::sync::mpsc::channel::<WorkerRequest>();
    let send_to_worker = WorkerSender::new(send_to_worker);
    let epochs = send_to_worker.epochs.clone();

    {
        let Ok(state) = project.state() else {
            note!("No such project; not starting the render worker");
            return;
        };
        let Ok(mut state) = state.write() else {
            note!("Project state poisoned; not starting the render worker");
            return;
        };

        state.sender = Some(send_to_worker);
    }

    #[cfg(any(windows, target_os = "macos"))]
    resolve::start(project.clone());

    #[cfg(not(target_arch = "wasm32"))]
    viewer_engines::schedule(project, receive_from_app, stream, epochs);
    #[cfg(target_arch = "wasm32")]
    worker_loop(project, receive_from_app, stream, epochs);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod schedule_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod bar_strip_tests;
