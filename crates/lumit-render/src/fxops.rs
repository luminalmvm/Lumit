//! The one place a resolved effect stack becomes GPU passes.
//!
//! In plain terms: `lumit_core::fx::resolved::resolve_stack` turns a layer's effect
//! list into plain numbers, and this module walks that list calling the
//! matching `FxEngine` kernel for each entry. The preview, the export
//! renderer, and adjustment-layer staging all call through here, so an
//! effect wired up once runs identically in all three — and there is no match
//! over effects at all any more: the parameters come out of the stack's arena,
//! and the kernel out of `gpufx`'s table, looked up by the effect's own name.

use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxData, AuxKind, AuxSlot};
use framed::{frame_of, framed_in, lines_in, places_moved, slides, spread_room};

mod combine;
mod framed;
pub mod layer_input;
mod named;
mod nested;
mod op_clock;
mod recurring;
pub(crate) use recurring::bytes_of;
mod repeats;

type Tex = wgpu::Texture;

/// A parsed-and-uploaded `.cube` LUT ready to bind (docs/08 §3.11,
/// docs/impl/lut.md): the 3D cube texture, its per-axis size `N`, and the input
/// domain the file declared. Held by [`LutCache`] and cloned into a `run_ops`
/// `tables` slot; `wgpu::Texture` is an `Arc` handle, so the clone is cheap and
/// shares the one upload.
#[derive(Clone)]
pub struct LoadedLut {
    pub texture: Tex,
    pub size: u32,
    /// Where the cube came from and when that file last changed — the same
    /// two things [`LutCache`] keys on, carried so the per-effect cache
    /// can name a `lut` op by its file without reading the cube back.
    pub path: String,
    pub mtime: Option<std::time::SystemTime>,
    /// `DOMAIN_MIN` / `DOMAIN_MAX` from the file (default `0..1`), carried to
    /// the kernel so the GPU remaps exactly as the CPU oracle does.
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
}

#[derive(Clone)]
pub struct LoadedOcio {
    pub artefact: std::sync::Arc<lumit_gpu::OcioArtefact>,
    /// What the table was made from - the config's content hash and the
    /// edge's names, or the file's path, stamp and direction - folded to the
    /// one number the effect cache and the frame key take.
    pub identity: u64,
}

/// One slot of the parallel colour-table list beside a stack
/// (docs/impl/effect-registry.md §2.5a): a `lut` op's cube, or an OCIO op's
/// baked table. One list and one counter for both, because `build.rs`
/// enumerates them with one predicate - [`TABLE_EFFECTS`] - in stack order.
#[derive(Clone)]
pub enum ColourTable {
    Cube(LoadedLut),
    Ocio(LoadedOcio),
}

/// The effects that count along the colour-table list, by match name: the
/// predicate `build.rs` fills a slot per, and the effects whose `GpuEffect`
/// declares [`AuxKind::Lut`]. `table_effects_are_the_lut_aux_declarers` holds
/// the two together.
pub const TABLE_EFFECTS: [&str; 5] = [
    "lut",
    "ocio_colour_space",
    "ocio_display",
    "ocio_look",
    "ocio_file",
];

/// How many distinct `.cube` files stay uploaded at once. A comp references a
/// handful at most (docs/impl/lut.md §4); past that the least recently used one
/// is dropped, which releases its GPU texture. Small on purpose: an unbounded
/// cache turned every path a session ever touched into a permanent upload.
const LUT_CACHE_MAX: usize = 8;

#[must_use]
pub fn cube_of(path: &str) -> Option<lumit_core::lut::Lut3d> {
    let text = std::fs::read(path).ok()?;
    match lumit_core::lut::parse_cube(&lumit_core::text_file::text_of(&text)).ok()? {
        lumit_core::lut::Lut::Cube3d(cube) => Some(cube),
        lumit_core::lut::Lut::Cube1d(_) => None,
    }
}

/// The parsed-and-uploaded `.cube` files a render can bind, keyed by **path and
/// last-modified time** and bounded to [`LUT_CACHE_MAX`] entries, most recently
/// used first (docs/impl/lut.md §4).
///
/// **Why the mtime is part of the key.** Grading is iterative: export a cube
/// from the grading tool, look at it in Lumit, adjust, export again over the
/// same path. Keyed by path alone, the second export never appeared — Lumit
/// kept showing the first grade until the application was restarted, with
/// nothing on screen to say so. A file whose mtime has moved is a
/// different entry, so it is parsed and uploaded again.
///
/// A path the filesystem will not stat (it vanished, or the platform has no
/// mtime for it) keys as `None`, which still matches itself: such a file is
/// cached by path exactly as before rather than being re-read every frame.
#[derive(Default)]
pub struct LutCache {
    /// Most recently used first. A `Vec` rather than a map because the bound is
    /// eight: a linear scan of eight strings is faster than hashing one, and
    /// the ordering the LRU needs is the `Vec`'s own.
    entries: Vec<(String, Option<std::time::SystemTime>, LoadedLut)>,
    /// The OCIO effects' tables, keyed and bounded the same way. The key is
    /// the request plus what it was resolved against - the config's content
    /// hash, or the file's stamp - so an edited config or file is a miss.
    ocio: Vec<(OcioKey, LoadedOcio)>,
}

#[derive(Clone, PartialEq, Eq)]
struct OcioKey {
    request: crate::colour::OcioRequest,
    config: u64,
    stamp: Option<std::time::SystemTime>,
}

impl LutCache {
    /// An OCIO effect's table, baked and uploaded on a miss. `None` for a
    /// config edge the loaded config cannot make (no config, an unusable one,
    /// a name it does not have, a view that will not invert) and for a file
    /// that will not read - the effect's labelled passthrough, never a fault.
    pub fn get_or_bake(
        &mut self,
        ctx: &GpuContext,
        engine: &lumit_gpu::ColourEngine,
        request: &crate::colour::OcioRequest,
        config: Option<&std::sync::Arc<crate::colour::Loaded>>,
    ) -> Option<LoadedOcio> {
        use crate::colour::OcioRequest;
        let key = OcioKey {
            request: request.clone(),
            config: match request {
                OcioRequest::Config(_) => config.filter(|l| l.usable())?.hash,
                OcioRequest::File { .. } => 0,
            },
            stamp: match request {
                OcioRequest::File { path, .. } => {
                    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
                }
                OcioRequest::Config(_) => None,
            },
        };
        if let Some(i) = self.ocio.iter().position(|(k, _)| *k == key) {
            let hit = self.ocio.remove(i);
            let table = hit.1.clone();
            self.ocio.insert(0, hit);
            return Some(table);
        }
        self.ocio.retain(|(k, _)| k.request != key.request);
        let artefact = match request {
            OcioRequest::Config(edge) => config?.artefact(edge)?,
            OcioRequest::File { path, inverse } => {
                std::sync::Arc::new(crate::colour::file_artefact(path, *inverse)?)
            }
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(format!("{:?}", key.request).as_bytes());
        hasher.update(&key.config.to_le_bytes());
        let stamp = key
            .stamp
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        hasher.update(&stamp.to_le_bytes());
        let mut identity = [0u8; 8];
        identity.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
        let loaded = LoadedOcio {
            artefact: std::sync::Arc::new(
                engine.upload_ocio(ctx, &crate::colour::tables(&artefact)),
            ),
            identity: u64::from_le_bytes(identity),
        };
        self.ocio.insert(0, (key, loaded.clone()));
        self.ocio.truncate(LUT_CACHE_MAX);
        Some(loaded)
    }

    #[must_use]
    pub fn ocio_len(&self) -> usize {
        self.ocio.len()
    }

    /// The cube at `path`, parsed and uploaded on a miss. `None` for anything
    /// that is not a usable 3D cube — an unreadable file, a parse error, or a
    /// 1D LUT — which leaves the effect a labelled passthrough rather than a
    /// render failure (docs/08 §3.11, the never-crash rule).
    pub fn get_or_load(&mut self, ctx: &GpuContext, path: &str) -> Option<LoadedLut> {
        let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
        if let Some(i) = self
            .entries
            .iter()
            .position(|(p, t, _)| p == path && *t == mtime)
        {
            let hit = self.entries.remove(i);
            let lut = hit.2.clone();
            self.entries.insert(0, hit);
            return Some(lut);
        }
        // A stale entry for this path (the file was edited) is replaced, not
        // kept alongside: the old grade is exactly what nobody wants back.
        self.entries.retain(|(p, _, _)| p != path);
        let l = cube_of(path)?;
        let loaded = LoadedLut {
            texture: lumit_gpu::fx::common::upload_lut_3d(ctx, l.size as u32, &l.data),
            size: l.size as u32,
            path: path.to_owned(),
            mtime,
            domain_min: l.domain_min,
            domain_max: l.domain_max,
        };
        self.entries
            .insert(0, (path.to_owned(), mtime, loaded.clone()));
        self.entries.truncate(LUT_CACHE_MAX);
        Some(loaded)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// One effect's finished output, held on the card. Costed as the
/// `Rgba16Float` work texture it is — eight bytes a pixel — so the budget is
/// a true count of video memory.
pub struct CachedTex(pub Tex);

impl lumit_cache::ByteSized for CachedTex {
    fn byte_size(&self) -> usize {
        intermediate_bytes(self.0.width(), self.0.height())
    }
}

/// What one intermediate holds on the card. The store's own measure reads it
/// and so does the walk's holding bound ([`run_ops_with_roto`]), so the two
/// cannot drift into disagreeing about what a picture costs.
#[must_use]
fn intermediate_bytes(w: u32, h: u32) -> usize {
    (w as usize) * (h as usize) * 8
}

/// How much video memory the per-effect cache holds by default: a few dozen
/// 1080p intermediates, which is a handful of layers' worth of stacks around
/// the playhead. Settable through [`FxCache::set_budget`].
pub const FX_CACHE_DEFAULT_BUDGET: usize = 256 * 1024 * 1024;

/// How many uploaded planes are held at once. A handful covers every layer on
/// screen at one moment, which is what the memo is for; a scrub past that many
/// starts again rather than holding a shot's worth of textures.
const PLANE_TEXTURES: usize = 8;

/// The **per-effect intermediate cache** (docs/06 §5.1): every
/// effect's output, kept on the card under the content name of *everything
/// that went into it* — the layer's source, the raster, and each op up to and
/// including this one. Editing the last effect of a stack then re-runs only
/// that effect, because the picture the one before it produced is still held
/// under a name nothing in the edit changed.
///
/// The same store holds **nested frames**: a non-collapsed Precomp's
/// finished linear texture, under its own frame key mixed with the raster it
/// was made at ([`nested_texture_key`]). One store, one budget, one set of
/// clear hooks; the two kinds of entry cannot collide because each name
/// begins with its own tag.
///
/// VRAM only, and deliberately so: an intermediate is worth keeping for the
/// seconds between two edits of the same stack, not across sessions. It sits
/// in [`crate::realise::Realiser`] beside the LUT cache and is consulted by
/// [`run_ops`]; entries are only *added* on committed, non-playback renders
/// ([`Self::keep_outputs`]), so a drag's provisional pictures and a playback
/// run's hundreds of frames never churn it — they still read from it.
pub struct FxCache {
    lru: lumit_cache::ByteLru<u128, CachedTex>,
    keep: bool,
    slice: lumit_cache::ByteLru<u128, CachedTex>,
    seen: std::collections::VecDeque<u128>,
    repeats: bool,
    again: bool,
    /// Nested frames the decode planner was told are held for the frame being
    /// rendered ([`Self::pin_nested`]). A plan that skipped a nested
    /// comp's decodes on the strength of a lookup must find the texture still
    /// here when the realiser asks, whatever this frame's own inserts evict
    /// in between — so the planner's lookup takes a handle, and the handle
    /// lives until the next frame's plan drops it.
    pins: std::collections::HashMap<u128, Tex>,
    carried: std::collections::HashMap<u128, Tex>,
    ahead: std::collections::HashMap<u128, Tex>,
    ahead_meta: nested::AheadMeta,
    in_frame: Option<nested::InFrame>,
    recurring: recurring::Recurring,
    /// The planes tier's uploaded textures, by (effect instance, source
    /// frame, run) (docs/impl/addons.md §6.1).
    ///
    /// Here rather than in the planes store, which is process-wide and knows
    /// nothing of a device, and here rather than beside the LUT cache, which
    /// would be a second borrowed field threaded through every constructor of
    /// a realiser for the same lifetime this one already has. A depth plane
    /// does not move while it is being watched, so without this the whole
    /// plane is re-uploaded per frame per layer - which is the fault the Roto
    /// brush's own upload still carries a note about.
    ///
    /// Small and short: the few planes on screen at once, dropped with the
    /// cache.
    planes: std::collections::HashMap<(uuid::Uuid, i64, u64), Tex>,
    runs: u64,
    hits: u64,
    nested_made: u64,
    nested_served: u64,
}

impl Default for FxCache {
    fn default() -> Self {
        Self::new(FX_CACHE_DEFAULT_BUDGET)
    }
}

impl FxCache {
    #[must_use]
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            lru: lumit_cache::ByteLru::new(budget_bytes - budget_bytes / 4),
            keep: false,
            slice: lumit_cache::ByteLru::new(budget_bytes / 4),
            seen: std::collections::VecDeque::new(),
            repeats: false,
            again: false,
            pins: std::collections::HashMap::new(),
            carried: std::collections::HashMap::new(),
            ahead: std::collections::HashMap::new(),
            ahead_meta: nested::AheadMeta::default(),
            in_frame: None,
            recurring: recurring::Recurring::default(),
            planes: std::collections::HashMap::new(),
            runs: 0,
            hits: 0,
            nested_made: 0,
            nested_served: 0,
        }
    }

    /// Account this store's contents against the governor's ledger from now on
    /// (docs/13 §3). Called once, as the renderer builds it, with the ledger
    /// its [`GpuContext`] carries.
    ///
    /// **Video memory**, not host memory: what is held here is a texture on the
    /// card. It is the one store in the renderer whose bytes are the card's,
    /// which is exactly why it is worth saying so — a frame's own textures die
    /// with the frame, and these are kept so a *later* frame can read them.
    pub fn account_against(&mut self, ledger: std::sync::Arc<lumit_budget::Ledger>) {
        self.slice
            .account_against(std::sync::Arc::clone(&ledger), lumit_budget::Tier::Vram);
        self.ahead_meta.ledger = Some(ledger.clone());
        self.lru.account_against(ledger, lumit_budget::Tier::Vram);
    }

    /// One planes-tier plane's uploaded texture, made once and then handed
    /// back, by the (instance, source frame, run) it was made for.
    ///
    /// `make` runs only on a miss, so the upload is paid once however many
    /// frames are drawn through the same plane. The **run** is in the name as
    /// well as the frame because a second Analyse of the same instance is
    /// genuinely different bytes under the same instance and frame, and
    /// without it the viewer would be handed the first analysis's texture
    /// until a scrub pushed it out. The map is emptied whenever it grows past
    /// a handful of entries: a scrub walks frames, and every plane it passes
    /// would otherwise be held for the life of the cache.
    pub fn plane(
        &mut self,
        instance: uuid::Uuid,
        frame: i64,
        content: u64,
        make: impl FnOnce() -> Tex,
    ) -> Tex {
        if let Some(held) = self.planes.get(&(instance, frame, content)) {
            return held.clone();
        }
        if self.planes.len() >= PLANE_TEXTURES {
            self.planes.clear();
        }
        let made = make();
        self.planes.insert((instance, frame, content), made.clone());
        made
    }

    /// Whether the renders that follow may *add* to the cache. Lookups always
    /// happen; this gates inserts to committed, non-playback frames.
    pub fn keep_outputs(&mut self, keep: bool) {
        self.keep = keep;
        if keep {
            self.recurring.clear();
        }
    }

    pub fn set_budget(&mut self, bytes: usize) {
        self.lru.set_budget(bytes - bytes / 4);
        self.slice.set_budget(bytes / 4);
    }

    pub(crate) fn enabled(&self) -> bool {
        self.lru.budget_bytes() > 0
    }

    pub fn clear(&mut self) {
        self.lru.clear();
        self.slice.clear();
        self.seen.clear();
        self.pins.clear();
        self.carried.clear();
        self.ahead.clear();
        self.ahead_meta.empty();
        self.recurring.clear();
        // The planes as well: a user who asked for an empty cache meant all of
        // it, and these are textures on the card like any other.
        self.planes.clear();
    }

    /// **The second rung of the ladder** (docs/13 §4), for the card this store
    /// sits on: give the cold half of the intermediates back when the governor
    /// says the card is under pressure, and answer whether anything went.
    ///
    /// Cold rather than all: an intermediate around the playhead is what makes
    /// the next edit feel instant, and throwing the lot away to buy one frame
    /// of headroom trades a lasting cost for a moment's. The store's own
    /// eviction order decides which — the same cost-aware score that runs when
    /// the budget is exceeded (docs/06 §5.3), reached by asking it to fit a
    /// smaller budget for a moment.
    ///
    /// A pin is never dropped: the decode planner skipped work on the strength
    /// of one, and the frame being rendered needs it to still be here.
    pub fn trim_under_pressure(&mut self) -> bool {
        if !self
            .lru
            .pressure()
            .is_some_and(lumit_budget::Pressure::should_trim)
        {
            return false;
        }
        // What was kept for the next frame goes first: it saves one frame's
        // work, and a pin still holds whatever this frame's plan counted on.
        let carried = !self.carried.is_empty() || !self.ahead.is_empty();
        self.carried.clear();
        self.ahead.clear();
        self.ahead_meta.empty();
        let sliced = self.slice.evict_cold_half();
        let recurring = self.recurring.clear();
        self.lru.evict_cold_half() || carried || sliced || recurring
    }

    /// `(used_bytes, budget_bytes, entries)`.
    #[must_use]
    pub fn stats(&self) -> (usize, usize, usize) {
        (
            self.lru.used_bytes() + self.slice.used_bytes(),
            self.lru.budget_bytes() + self.slice.budget_bytes(),
            self.lru.len() + self.slice.len(),
        )
    }

    /// `(kernels run, ops served from the cache)` since construction.
    #[must_use]
    pub fn counts(&self) -> (u64, u64) {
        (self.runs, self.hits)
    }

    /// `(nested frames realised, nested frames served held)` since
    /// construction.
    #[must_use]
    pub fn nested_counts(&self) -> (u64, u64) {
        (self.nested_made, self.nested_served)
    }
}

/// The name a nested comp's finished texture is filed under: its
/// frame key, and the two things that decide the texture's shape which the
/// key does not — the exact render scale the realiser allocates at (the key
/// holds the 1% tier, and two scales in one tier can differ by a pixel) and
/// the sample count the device resolved to.
#[must_use]
pub fn nested_texture_key(frame_key: u128, render_scale: f32, samples: u32) -> u128 {
    let mut h = blake3::Hasher::new();
    h.update(b"nested/1/");
    h.update(&frame_key.to_le_bytes());
    h.update(&render_scale.to_bits().to_le_bytes());
    h.update(&samples.to_le_bytes());
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

#[derive(Clone)]
pub enum LayerInput {
    Part(Tex, layer_input::Part),
    /// Nothing to read: the effect degrades to its labelled no-op.
    Absent,
    /// The effect's **own input** at its point in the stack. There is no
    /// texture to carry here because only `run_ops` knows it — it is the
    /// picture the chain is holding when the op comes round, which on an
    /// adjustment layer is the composite of everything below.
    ThisLayer,
    /// What an effect above made, named by its instance. Only the matte list
    /// carries one, and `run_ops` keeps that effect's output to hand over.
    EffectOutput(uuid::Uuid),
    /// The key a Correction above made, named by its instance. Only the matte
    /// list carries one.
    EffectKey(uuid::Uuid),
    Texture(Tex),
    Named(Tex, u128),
    /// Distance in metres rather than a picture: a 3D precomp's Scene depth
    /// or a Depth wire. With the precomp's 3D layers when rays are to meet
    /// them.
    Depth(
        Tex,
        Option<std::sync::Arc<lumit_gpu::fx::lens_blur_rays::SceneLayers>>,
    ),
    /// One op's whole list of layers, for an effect with more than one layer
    /// row. Each entry has the layer's own size beside it, px at composition
    /// size, where it is another layer's picture.
    Several(Vec<(LayerInput, Option<[f32; 2]>)>),
    /// A list that can only be made once the op's points stream exists
    /// ([`crate::draw::LayerInputDraw::Late`]). [`Side::late`] makes it when
    /// the op comes round.
    Late,
}

impl LayerInput {
    /// The texture this slot names, given the texture the chain currently
    /// holds. `None` for [`LayerInput::Absent`] — the passthrough. A list
    /// names no one texture, so it answers `None` too.
    #[must_use]
    pub fn texture<'a>(&'a self, current: &'a Tex) -> Option<&'a Tex> {
        match self {
            LayerInput::Absent
            | LayerInput::Several(_)
            | LayerInput::Late
            | LayerInput::EffectOutput(_)
            | LayerInput::EffectKey(_) => None,
            LayerInput::ThisLayer => Some(current),
            LayerInput::Texture(t)
            | LayerInput::Named(t, _)
            | LayerInput::Depth(t, _)
            | LayerInput::Part(t, _) => Some(t),
        }
    }

    /// Whether this slot brings in another layer's picture, which nothing in
    /// the op's own parameters names.
    fn binds_a_picture(&self) -> bool {
        match self {
            // An effect's output above is in the chain's own name already.
            LayerInput::Absent
            | LayerInput::ThisLayer
            | LayerInput::Named(..)
            | LayerInput::EffectOutput(_)
            | LayerInput::EffectKey(_) => false,
            // A late list is pictures nothing names yet.
            LayerInput::Texture(_)
            | LayerInput::Depth(..)
            | LayerInput::Part(..)
            | LayerInput::Late => true,
            LayerInput::Several(list) => list.iter().any(|(l, _)| l.binds_a_picture()),
        }
    }
}

#[derive(Clone)]
pub struct LayerPicture {
    pub part: Option<layer_input::Part>,
    pub tex: Tex,
    /// The layer's own width and height, px at composition size. `None` for
    /// the effect's own input and for a picture nobody measured, which are
    /// the size of the frame.
    pub size: Option<[f32; 2]>,
    /// Metres rather than a picture.
    pub depth: bool,
    pub scene: Option<std::sync::Arc<lumit_gpu::fx::lens_blur_rays::SceneLayers>>,
    pub name: Option<u128>,
}

/// The pictures a **background analysis** baked, carried into the op walk
/// beside the numbers in the bag.
///
/// One list per tier, each 1:1 and in stack order with the ops of that tier,
/// each with its own counter inside [`run_ops`] because each is enumerated by
/// its own predicate. `None` in a slot is the effect's documented passthrough -
/// outside the analysed span there is nothing, and holding a neighbour's answer
/// would be a wrong one.
#[derive(Default, Clone, Copy)]
pub struct Side<'a> {
    pub(crate) auxiliary: Option<&'a crate::realise::auxiliary_cache::Picture<'a>>,
    /// One slot per `roto_brush` op, holding the matte its propagation filed
    /// for this layer's source frame.
    pub roto: &'a [Option<Tex>],
    /// One slot per planes-tier op (docs/impl/addons.md §6.1), holding the
    /// plane its analysis filed for this layer's source frame.
    pub planes: &'a [Option<Tex>],
    /// Makes a [`LayerInput::Late`] list from its layer-input slot and how many
    /// points the op's stream holds. `None` leaves such a slot absent.
    pub late: Option<&'a dyn Fn(usize, usize) -> LayerInput>,
    pub neighbour: Option<lumit_gpu::fx::temporal::Fetching<'a>>,
    pub names: &'a [Option<u128>],
    pub from: usize,
    pub most: Option<[u32; 2]>,
}

impl Side<'static> {
    pub const NONE: Side<'static> = Side {
        auxiliary: None,
        roto: &[],
        planes: &[],
        late: None,
        neighbour: None,
        most: None,
        names: &[],
        from: 0,
    };
}

thread_local! {
    /// The effect instance whose incoming points stream this thread's next
    /// walks report, and the last stream reported. Per thread, so a bake on
    /// its own renderer never reads a stream the Viewer's walk was handed.
    static WATCHED: std::cell::RefCell<Option<(uuid::Uuid, Option<lumit_core::fx::points::PointsStream>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Ask [`run_ops`] on this thread to report the points stream it hands to the
/// effect instance `instance`, or to stop reporting with `None`. The Bake
/// points job asks, since a stream that depends on a picture exists nowhere
/// but inside a walk.
pub fn watch_points(instance: Option<uuid::Uuid>) {
    WATCHED.with(|w| *w.borrow_mut() = instance.map(|id| (id, None)));
}

/// The stream handed to the watched instance since it was last taken, in
/// px@comp. `None` when no walk on this thread reached it.
#[must_use]
pub fn take_watched_points() -> Option<lumit_core::fx::points::PointsStream> {
    WATCHED.with(|w| w.borrow_mut().as_mut().and_then(|(_, seen)| seen.take()))
}

/// Run `ops` over `tex` in order, returning the final texture (the input
/// unchanged when `ops` is empty). `w`/`h` are the texture's raster size.
/// `neighbours` are the layer's decoded neighbour frames keyed by offset
/// (empty unless the stack has a temporal effect); a temporal op like Echo
/// reads them, single-frame ops ignore them. `flow_fields` are the layer's
/// dense motion fields (per-pixel `(u, v)` at this raster size) keyed by the
/// neighbour offset each was measured against — one entry per flow-consuming
/// effect in the stack (Flow motion blur reads `+1`, Datamosh `-1`; §3.2,
/// §3.12), since the two want opposite measurements and a single shared field
/// was never something both could read. An op whose offset is absent is
/// a passthrough (degrade, never fault). `tables` is the parallel LUT list (docs/08 §3.11): the
/// k-th `lut` op binds `tables[k]` - a `None` slot (unset, missing, 1D or
/// unreadable file) is a passthrough, exactly like a missing flow field.
/// `layer_inputs` is the parallel layer-input list (docs/08 §3.28,
/// docs/impl/layer-input.md): the k-th layer-input-consuming op — `light_wrap`
/// alone, since Depth of field's depth pass moved onto the matte list —
/// binds `layer_inputs[k]`, the referenced layer rendered alone at comp size,
/// [`LayerInput::ThisLayer`] for the effect's own input, or
/// [`LayerInput::Absent`] (unset, missing or cyclic) for a passthrough, exactly
/// like a missing LUT. `flare_lens` is the parallel custom-prescription list
/// (`lens_file` as content hash + text; None = use the picked library
/// lens): the k-th `lens_flare` op binds `flare_lens[k]`.
///
/// `mattes` is the parallel **Matte** list (docs/08 §2.6): one slot per
/// op whose effect declares any [`MatteRole`](lumit_core::fx::schema::MatteRole) with a
/// parameter — which is every op — exactly as `build.rs`'s `mattes_for`
/// enumerates them. What a bound slot *does* is the role's second question, and
/// the only branch in this function that cares: an effect on the generic
/// strength semantic gets the dissolve below, and an effect that claims the
/// matte inside its own maths (Gaussian blur, Glow, Depth of field, the Lens
/// flare) gets the texture handed to its kernel instead — never both, or the
/// matte would be applied twice. An absent slot (the default, and every
/// project saved before the matte list existed) runs no extra pass at all, so
/// the picture is byte-for-byte what it was.
///
/// `mask_paths` is the parallel **mask-path** list (docs/08 §1.2):
/// one flattened polyline per
/// [`ParamKind::MaskPath`](lumit_core::fx::schema::ParamKind::MaskPath) **row** of every
/// op that declares any, exactly as `build.rs`'s `mask_paths_for` enumerates
/// them — an op takes as many in a row as its schema declares (one for the three
/// line-drawing effects, two for the Matte key's garbage mattes). Its own
/// counter, not the matte's: every op takes a matte and almost none takes a
/// path, so one shared index would hand a path to whichever effect happened to
/// sit above. An empty polyline is the effect's documented no-op.
///
/// `side` is the [`Side`] carriages - the baked pictures a background analysis
/// filed, which nothing in the bag can name. Empty on every stack that carries
/// no such effect, which is nearly all of them.
///
/// `cache` is the per-effect intermediate cache and the content name
/// of `tex` — the layer's source as the draw builder named it. `None` (no
/// store, or an input nothing can name: an adjustment layer's composite, a
/// nested comp on Flow, a layer with a puppet) walks the stack as before. With
/// both, the walk starts after the longest run of ops whose outputs are held,
/// and files each output it makes when the cache is taking them.
///
/// `graphs` is the parallel **node graph carriage** (docs/impl/
/// node-graph-comp.md §2.4): one closure per enabled `node_graph` op, in stack
/// order. That effect has no kernel - what it does is another walk of the
/// engine, which only the realiser can reach - so the op calls its closure
/// where a dispatch would have been and then takes the same road any op takes,
/// the Mix seam and the matte dissolve included. An op with no closure in the
/// list passes its picture through, exactly as a missing LUT does.
#[allow(clippy::too_many_arguments)]
pub fn run_ops(
    fx: &FxEngine,
    ctx: &GpuContext,
    tex: Tex,
    w: u32,
    h: u32,
    ops: &lumit_core::fx::params::ResolvedStack,
    neighbours: &[(i32, Tex)],
    flow_fields: &[(i32, Tex)],
    tables: &[Option<ColourTable>],
    layer_inputs: &[LayerInput],
    flare_lens: &[Option<(u64, String)>],
    mattes: &[LayerInput],
    mask_paths: &[lumit_core::mask::MaskPolyline],
    points_schedules: &[lumit_core::fx::points::schedule::PointsSchedule],
    side: &Side<'_>,
    graphs: &[&dyn Fn(Tex, [u32; 4]) -> Tex],
    timings: Option<&mut crate::profile::clock::LayerClock<'_>>,
    cache: Option<(&std::cell::RefCell<FxCache>, u128)>,
) -> Tex {
    run::run_ops(
        fx,
        ctx,
        tex,
        w,
        h,
        ops,
        neighbours,
        flow_fields,
        tables,
        layer_inputs,
        flare_lens,
        mattes,
        mask_paths,
        points_schedules,
        side,
        graphs,
        timings,
        cache,
    )
}

mod run;

struct RequiredInputs {
    late_wanted: Vec<u32>,
    kept_for: Vec<uuid::Uuid>,
    own_at: Option<usize>,
    held_limit: usize,
}

fn required_inputs(
    ops: &lumit_core::fx::params::ResolvedStack,
    mattes: &[LayerInput],
    points_schedules: &[lumit_core::fx::points::schedule::PointsSchedule],
) -> RequiredInputs {
    // The carriage slots whose op has to make its points stream on the card,
    // because an op below reads it and it depends on a picture.
    let late_wanted: Vec<u32> = points_schedules
        .iter()
        .flat_map(|s| s.late.iter().map(|(_, slot)| *slot))
        .collect();
    let held_limit = if late_wanted.is_empty() {
        ops.len()
    } else {
        let mut slot = 0u32;
        let mut first = ops.len();
        for (i, op) in ops.iter().enumerate() {
            if lumit_core::fx::points::wants_carriage_of(op.def) {
                if late_wanted.contains(&slot) {
                    first = first.min(i);
                }
                slot += 1;
            }
        }
        first
    };
    // The effects whose picture a matte further down reads. A held picture
    // from past the first of them would leave its picture unmade, so the
    // cache may skip up to it and no further.
    let kept_for: Vec<uuid::Uuid> = mattes
        .iter()
        .filter_map(|m| match m {
            LayerInput::EffectOutput(id) => Some(*id),
            _ => None,
        })
        .collect();
    let held_limit = outer_style::held_limit(ops, mattes, &kept_for, held_limit);
    let own_at = crate::sim::maps::own_input_at(ops);
    let held_limit = own_at.map_or(held_limit, |at| held_limit.min(at));
    RequiredInputs {
        late_wanted,
        kept_for,
        own_at,
        held_limit,
    }
}
pub(crate) mod keys;

mod outer_style;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
