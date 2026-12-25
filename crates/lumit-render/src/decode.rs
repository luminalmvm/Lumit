use frame_cache::FrameCacheKey;
use source::DecodedSource;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub struct FramePixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    /// How wide `rgba`'s samples are: eight-bit sRGB for nearly everything,
    /// scene-linear float for a float source such as OpenEXR.
    pub format: lumit_media::decode::PixelFormat,
    pub frame: usize,
    pub item: Uuid,
}

pub struct Request {
    pub generation: u64,
    pub item: Uuid,
    pub source: lumit_media::sequence::MediaSource,
    pub frame: usize,
    pub target_width: Option<u32>,
    /// The file is missing (docs/07 §3.3): answer with the test-bar slate at
    /// this size instead of decoding, the same bars a comp shows for it.
    pub slate: Option<(u32, u32)>,
    /// Read these four named channels of the file instead of the picture it
    /// opens as (docs/08 §3.97). See [`CompJob::channels`]; `None` on every
    /// ordinary request, which is nearly all of them.
    pub channels: Option<[Option<String>; 4]>,
}

pub struct CompJob {
    pub layer: Uuid,
    pub(crate) needs_host: bool,
    /// The time of the walk of its comp that asked for this. A comp shown at
    /// two times in a frame wants its layers at both (`crate::placed`). Not
    /// in [`Self::source_key`], which names the pixels and not who asked.
    pub at: f64,
    pub item: Uuid,
    pub source: lumit_media::sequence::MediaSource,
    pub source_frame: usize,
    pub target_width: Option<u32>,
    /// The source's native pixel size, independent of the decode width.
    /// Transforms act in comp pixels, so this — not the decoded size —
    /// sizes the layer (auto res must not scale geometry with zoom).
    pub natural_w: u32,
    pub natural_h: u32,
    /// Frame interpolation: `Some((ceil_frame, weight))` pairs
    /// `source_frame` with `ceil_frame` at `weight` (the Blend and Flow
    /// retiming policies).
    pub blend: Option<(usize, f32)>,
    /// Set when `blend`'s pair is combined by optical-flow synthesis rather
    /// than a plain crossfade (the Flow policy), carrying the parameters the
    /// synthesis runs with.
    ///
    /// `None` covers both "the policy is not Flow" and "it is, but the
    /// engagement gate declined" — flow that cannot help renders as Nearest,
    /// and the plan is where that is decided so the decode, the render and the
    /// cache key all see one answer.
    pub flow: Option<lumit_core::retime::FlowParams>,
    /// Neighbour source frames a temporal effect stack needs (echo, flow
    /// motion blur, datamosh): `(offset, source_frame)`, one per non-zero
    /// offset in the stack's temporal window. Empty for a plain layer, so
    /// a single-frame stack decodes exactly one frame.
    pub temporal: Vec<(i32, usize)>,
    /// One entry per flow-consuming effect in the stack (Flow motion blur,
    /// docs/08 §3.2, wants `1`; Datamosh, §3.12, wants `-1`), sorted and
    /// deduplicated: the decode worker measures the dense motion from this frame
    /// to the neighbour at each offset (already fetched via `temporal`) and
    /// stamps them onto [`CompLayerPixels::flow_fields`]. Empty for a stack that
    /// consumes no flow. See [`lumit_core::fx::temporal::stack_flow_wants`] - a list
    /// rather than the one slot it used to be. Beside each offset, how its
    /// consumers want the field handed over.
    pub flow_neighbours: Vec<(i32, lumit_core::fx::temporal::FlowWant)>,
    /// The file could not be found (docs/07 §3.3): the worker synthesises the
    /// test-bar slate at the layer's size instead of decoding, so a comp with
    /// missing footage shows unmistakably-absent bars rather than silent
    /// black — and never fails the whole frame.
    pub slate: bool,
    /// Which of the file's own channels become red, green, blue and alpha, when
    /// this layer carries an enabled Extract channels effect (docs/08 §3.97).
    ///
    /// Set here rather than read in the effect stack because it changes *which
    /// numbers are decoded*, not what happens to them afterwards — the same
    /// shape [`Self::flow`] has, and for the same reason: by the time a stack
    /// runs, the decode has already happened. `None` on every ordinary layer,
    /// which decodes the picture the file opens as.
    pub channels: Option<[Option<String>; 4]>,
    /// The sub-frame moments an accumulation motion blur above this layer
    /// wants its footage at (docs/08 §3.26), one per shutter sample. Empty for
    /// a layer no such adjustment covers, so a plain layer decodes exactly one
    /// frame. Each is the frame pair the moment falls between, picked the way
    /// the Blend policy picks: a moment that lands on a real frame is that
    /// frame alone, and one between two is a crossfade of both, or a flow
    /// synthesis of both when [`Self::shutter_flow`] says so.
    ///
    /// Also the whole frames a temporal effect on a Precomp or adjustment
    /// layer above builds this clip again at, one real frame each, so that
    /// effect's neighbours show the footage a frame away.
    pub shutter: Vec<ShutterSample>,
    /// The layer's own Flow settings when its Retime uses Flow, so its
    /// in-between moments are synthesised the way its retime is. `None`
    /// otherwise, and the moments crossfade: flow can tear on footage it
    /// cannot measure, and it runs only where the user switched it on.
    pub shutter_flow: Option<lumit_core::retime::FlowParams>,
    /// A Sequence layer at the other times it is asked for, where the clip
    /// live then is not this job's file, and what this clip is fading over.
    /// Empty for every other layer.
    pub cuts: Vec<Cut>,
}

/// A Sequence layer at another time, across an edit point: the clip live then
/// as a job of its own, one whole frame of it. Or at this time, inside a fade
/// or a dissolve: the clip under this one.
pub enum Cut {
    Under(f64, Option<CompJob>),
    /// A neighbour of the layer's own temporal stack, by [`CompJob::temporal`]'s
    /// offset. Joins the decoded neighbours when it is the same size.
    Neighbour(i32, CompJob),
    /// The layer at a moment a temporal effect above builds it again at, by
    /// [`CompJob::shutter`]'s offset. `None` in a gap, where it shows nothing.
    /// Offset zero is the frame's own moment, filed as a gap when the job is
    /// there only for a clip the layer shows at another.
    Moment(f64, Option<CompJob>),
}

/// One sub-frame moment a covered clip is decoded at for accumulation motion
/// blur: which moment (the offset, in comp frames, the adjustment's shutter
/// maths produced, and looks it up by again) and which source frames show it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShutterSample {
    pub offset: f64,
    pub source_frame: usize,
    pub blend: Option<(usize, f32)>,
}

#[derive(Clone)]
pub enum FlowFieldData {
    /// Per-pixel `u` and `v` in its own pixels and the confidence in 0..1
    /// (FX-19), packed as its texture holds them and shared, not copied, on the
    /// way there. At the layer's decoded size for a consumer that wants it
    /// there, otherwise at the size it was measured at.
    Measured(Arc<lumit_flow::chain::Leg>),
    From(Arc<Vec<u8>>),
}

pub struct CompLayerPixels {
    pub layer: Uuid,
    pub at: f64,
    /// This layer for other walks of its comp in this frame, each at its own
    /// [`Self::at`]. Empty unless a comp is shown at two times (`crate::placed`).
    pub elsewhere: Vec<CompLayerPixels>,
    pub width: u32,
    pub height: u32,
    /// The decoded frame, held behind a handle so the build can share it
    /// rather than copy it: an ordinary layer's draw carries this same
    /// allocation, which at 8K is 133 MB a layer a frame.
    pub(crate) source: DecodedSource,
    /// How wide `rgba`'s samples are, and those of every neighbour in
    /// `temporal` beside it — they come from the one decoder, so they agree.
    /// Float here is a source (OpenEXR) that kept its range and precision.
    pub format: lumit_media::decode::PixelFormat,
    pub natural_w: u32,
    pub natural_h: u32,
    /// Decoded neighbour frames for a temporal effect, shared with the frame
    /// cache (see [`CompJob::temporal`]): `(offset, rgba)`, same size as `rgba`.
    pub temporal: Vec<(i32, Arc<Vec<u8>>)>,
    /// Dense forward flow (per-pixel `(u, v)` motion in pixels, plus a per-pixel
    /// `conf`idence in 0..1, row-major, same `width × height` as `rgba`) from
    /// this frame to each neighbour [`CompJob::flow_neighbours`] asked for,
    /// keyed by that offset. An offset whose neighbour did not decode is simply
    /// absent, which is its consumer's passthrough. Motion blur (docs/08
    /// §3.2, offset `1`) smears along its field, scaling the streak by `conf`
    /// (FX-19); Datamosh (§3.12, offset `-1`) warps the previous frame
    /// along the `(u, v)` and ignores `conf`. **Both at once is one field each,
    /// not one field shared**: they are opposite measurements.
    pub flow_fields: Vec<(i32, FlowFieldData)>,
    /// This clip at each sub-frame moment an accumulation motion blur above
    /// it asked for (see [`CompJob::shutter`]), keyed by offset: a whole
    /// layer-pixels of its own, the same size as `rgba` and named apart from
    /// it, so the builder can stand it in for this entry when it builds that
    /// sample's below-stack without copying a frame. A moment that failed to
    /// decode is simply absent, and that sample falls back to the frame-time
    /// pixels. Boxed so a layer with no shutter costs a pointer, not a struct.
    /// `None` is a Sequence layer in a gap at that moment ([`Cut::Moment`]).
    pub shutter: Vec<(f64, Option<Box<CompLayerPixels>>)>,
    /// The content name of this decode: a hash of the [`CompJob`]
    /// identity [`crate::plan::same_decode`] compares — item, path, source
    /// frame, decode width, slate, blend partner, flow settings, temporal
    /// window. Two jobs that decode the same pixels get the same name, which is
    /// what lets the per-effect cache recognise a layer's source across
    /// renders without hashing its bytes.
    pub source_key: u128,
    /// The **source frame** these pixels are, which is what a Roto brush's
    /// matte is indexed by. The stamper works it out again for the
    /// frame key; the draw builder cannot, because the document holds no frame
    /// rate for a media item and this is the one place the plan's answer is
    /// already in hand.
    pub source_frame: i64,
    /// The second source frame and its weight when the picture is a Blend or
    /// Flow in-between of `source_frame` and it, so a plane read for the layer
    /// is mixed by the same fraction. `None` for every other layer.
    pub blend: Option<(i64, f32)>,
}

pub struct CompFrame {
    pub comp: Uuid,
    pub frame: usize,
    /// The media epoch this frame was rendered under — see
    /// `AppState::media_epoch`. A render started before a probe landed drew a
    /// layer whose state was still unknown (so it drew nothing); if its
    /// result arrives afterwards it is banked under a key derived from the
    /// *new* state, filing black pixels under the slate's name. Clearing the
    /// cache when the probe lands cannot help — these frames are still in
    /// flight at that moment — so the receiver drops them by epoch instead.
    ///
    /// Deliberately not the request generation: every request bumps that,
    /// background fills included, so gating on it would let a fill supersede
    /// a display render and the Viewer would stop updating.
    pub media_epoch: u64,
    /// Top-of-stack first (document order); the renderer draws bottom-up.
    pub layers: Vec<CompLayerPixels>,
    /// Wall time this frame's layers took to decode on the worker thread — the
    /// dominant, measurable part of the true render cost. Realtime mode feeds it
    /// to the adaptive controller. Measured here (not as dispatch→display on the
    /// UI thread) so it reflects real work, not the UI's repaint-poll interval —
    /// otherwise every frame would appear to cost one repaint (~16 ms) and the
    /// resolution would walk down even on comps that play fine at Full.
    pub render_cost: std::time::Duration,
    /// The governor's grant for every raster in `layers` (docs/13 §3): the
    /// decoded frames, their temporal neighbours, the measured flow fields and
    /// each shutter moment, weighed once and held until this frame is done
    /// with. `None` on a pool nobody registered with the governor.
    ///
    /// # In plain terms
    ///
    /// This is the renderer's largest allocation that is neither a cache entry
    /// nor a frame's own texture, and it was the one nobody was counting. A
    /// comp of twenty 4K layers, each with four temporal neighbours, a measured
    /// flow field and eight shutter moments, is a decode job that reaches for
    /// tens of gigabytes of ordinary memory before anything is drawn — every
    /// piece of it a reasonable size on its own.
    ///
    /// It is made on the decode thread, sent down a channel, and dropped by
    /// whoever finished drawing it, so there is no scope that spans its life
    /// and no release anybody could be relied on to call. Which is exactly the
    /// shape a reservation is for: it goes back when the frame does, including
    /// when the frame is dropped because a newer one superseded it.
    pub held: Option<lumit_budget::Reservation>,
}

/// What a decoded comp frame's rasters weigh, all of them: the frame, its
/// temporal neighbours, the flow fields measured against them, and each
/// shutter moment with everything hanging off it.
///
/// Every term is the length of a buffer that exists, not a size worked out
/// from the dimensions — a raster that decoded short weighs what it is.
#[must_use]
fn weigh(layers: &[CompLayerPixels]) -> u64 {
    fn count(layer: &CompLayerPixels, seen: &mut std::collections::HashSet<*const ()>) -> u64 {
        let mut total = 0u64;
        for rgba in layer.source.host().into_iter().chain(layer.temporal.iter().map(|(_, t)| t)) {
            if seen.insert(Arc::as_ptr(rgba).cast()) {
                total = total.saturating_add(rgba.len() as u64);
            }
        }
        for (_, field) in &layer.flow_fields {
            let (at, bytes) = match field {
                FlowFieldData::Measured(leg) => (Arc::as_ptr(leg).cast(), leg.texels.len() * 4),
                FlowFieldData::From(rgba) => (Arc::as_ptr(rgba).cast(), rgba.len()),
            };
            if seen.insert(at) {
                total = total.saturating_add(bytes as u64);
            }
        }
        let moments = layer.shutter.iter().filter_map(|(_, m)| m.as_deref());
        for next in moments.chain(&layer.elsewhere) {
            total = total.saturating_add(count(next, seen));
        }
        total
    }
    let mut seen = std::collections::HashSet::new();
    layers.iter().fold(0u64, |sum, layer| {
        sum.saturating_add(count(layer, &mut seen))
    })
}

/// What names one decoded source frame: the item, the source frame, the decode
/// width, and which of the file's channels were read (docs/08 §3.97). The last
/// is `None` for every ordinary decode.
mod frame_cache;
mod read_ahead;

struct CachedFrame {
    width: u32,
    height: u32,
    rgba: Arc<Vec<u8>>,
    format: lumit_media::decode::PixelFormat,
    /// Decoded ahead for one render, which takes it out rather than copying
    /// it ([`DecodePool::hand_over_prefetched`]).
    once: bool,
    /// The stamp of the frame's own file in a run of stills, so a frame saved
    /// over is decoded again. A single file's rides on its source instead.
    stamp: Option<(u64, std::time::SystemTime)>,
}

impl lumit_cache::ByteSized for CachedFrame {
    fn byte_size(&self) -> usize {
        self.rgba.len() + 16
    }
}

pub const MAX_OPEN_DECODERS: usize = 12;

/// The open decoders one decoding thread keeps, one per footage item.
///
/// The render's own pool and the read-ahead thread each hold one of these, so
/// both open a file the same way: the frame index from the sidecar cache
/// ([`crate::media_index`]), then the decoder.
///
/// **It closes the one that has gone longest unused** once
/// [`MAX_OPEN_DECODERS`] are open and another is wanted. A long cut plays
/// through hundreds of files, and a decoder kept for each was a file handle,
/// a codec and (decoding on the card) a device apiece, for ever. A decoder
/// used for this frame or the one before is never closed, whatever the count:
/// a comp showing twenty files at once keeps twenty open and none is reopened
/// every frame. Closing one loses nothing but the time to open it again, since
/// a decoder opened afresh hands back the same frame.
#[derive(Default)]
pub struct OpenDecoders {
    open: HashMap<Uuid, (u64, on_card::Opened)>,
    frame: u64,
    card: Option<std::sync::Arc<lumit_budget::Ledger>>,
}

impl OpenDecoders {

    fn make_room(&mut self, pending: usize) {
        while self.open.len() > MAX_OPEN_DECODERS.saturating_sub(pending) {
            // By id where two were last used together, so which one closes
            // never depends on the map's order.
            let oldest = self.open.iter().map(|(id, (used, _))| (*used, *id)).min();
            match oldest {
                Some((used, id)) if used + 1 < self.frame => self.open.remove(&id),
                _ => break,
            };
        }
    }

}

/// The decoders, the decoded-frame cache and the flow backend one decoding
/// context owns.
///
/// # In plain terms
///
/// Opening a video file is expensive and seeking around it is worse, so the
/// pipeline keeps one open decoder per footage item and a byte-budgeted cache of
/// the frames it has already read. This is that state, bundled so it can be
/// owned by whoever is doing the decoding: the background worker thread that
/// serves the egui Viewer, or — for the Flutter frontend, whose render calls
/// already arrive on a worker — the headless renderer itself.
///
/// The decoded-frame cache is what makes a scrub cheap: revisiting a frame is a
/// map lookup rather than a seek and a decode. Note that it holds *decoded
/// source frames*, not finished comp frames — those are named and cached a level
/// up, in [`crate::cache`].
pub struct DecodePool {
    decoders: OpenDecoders,
    /// The file each item was last decoded from. An item is read from one
    /// file for nearly all of its life, but not all: it is relinked, or a
    /// stand-in for it gives way to the original. One entry an item, and an
    /// entry is replaced when its item's file is.
    sources: HashMap<Uuid, lumit_media::sequence::MediaSource>,
    frame_cache: lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    /// Flow backend, created on the first Flow-policy frame. Uses [`Self::gpu`]
    /// — the renderer's own device — when the pool was given one, so flow runs
    /// where the frames are already going rather than on a second device of its
    /// own. Falls back to a headless device, then to the CPU oracle;
    /// lumit-flow degrades by itself and never faults.
    flow_engine: flow_engine::Lazy,
    /// The synthesis model, opened on the first frame whose Flow engine row
    /// names it and never before: a model runs only where a control names it
    /// (docs/impl/addons.md §2). The refusal is kept beside the model because
    /// opening a pack costs a second and asking again every frame would pay
    /// that second every frame; the row's own sentence is read from
    /// [`synthesis_refusal`] instead. The number is the addons folder's
    /// generation when it was opened, so installing the pack is enough to get
    /// the model painting without restarting Lumit.
    synthesis: Option<(
        u64,
        Result<lumit_ml::synthesis::Synthesis, lumit_ml::error::MlError>,
    )>,
    /// Whether a model that will not paint is a failure rather than a
    /// substitution. Set on the pool an export renders through: a preview is a
    /// thing you are looking at and a file is a thing you keep, so preview
    /// stands the built-in engine in and says so on the row while an export
    /// abandons the run (docs/08 §3.1, docs/impl/addons.md §6.3).
    refuse_substitution: bool,
    hand_over: bool,
    gpu: Option<lumit_gpu::GpuContext>,
    /// Measured flow pairs, so a scrub does not remeasure and the two
    /// consumers of a layer's motion share one measurement.
    flow_cache: flow_store::FlowCache,
    /// How many comp frames this pool has actually decoded. Diagnostic, and the
    /// thing the drag fast path is *measured* by: a value drag must not move it
    /// (see the headless preview tests).
    comp_decodes: u64,
    /// The governor's ledger, once the owner has registered this pool
    /// ([`DecodePool::account_against`]). Held here as well as inside the two
    /// stores' own accounts because the frames this pool sends *out* are
    /// charged against it too, and they belong to no store at all.
    ledger: Option<std::sync::Arc<lumit_budget::Ledger>>,
}

pub const DEFAULT_DECODE_CACHE_BYTES: usize = 512 * 1024 * 1024;

/// The measured-flow cache's share of RAM.
///
/// A 1080p field pair is about 37 MB at native flow resolution, so this holds
/// roughly seven of them — a scrub window, which is what it is for. Smaller than
/// the frame cache on purpose: a missed flow entry now costs ~8 ms of GPU work,
/// where a missed frame costs a seek and a decode.
pub const DEFAULT_FLOW_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// One measured flow pair, keyed by the two source frames and the settings that
/// produced it.
///
/// **Deliberately RAM only.** docs/06 §5.4 reserved a `flow/` folder beside
/// `frames/`, and it should stay empty: measuring a 1080p pair on the GPU costs
/// about 8 ms, while reading 37 MB of stored field back off an SSD costs more
/// than that. A disk tier for flow would be a cache slower than the thing it
/// caches. RAM still pays, because it is what lets the retime policy and a
/// flow-consuming effect on the same layer share one measurement instead of
/// making it twice.
struct CachedFlow {
    fwd: Arc<lumit_flow::FlowField>,
    bwd: Arc<lumit_flow::FlowField>,
}

impl lumit_cache::ByteSized for CachedFlow {
    fn byte_size(&self) -> usize {
        let one = |f: &lumit_flow::FlowField| f.u.len() * 8 + f.valid.len() + 48;
        one(&self.fwd) + one(&self.bwd)
    }
}

/// What a cached flow pair is filed under: which source, which two frames of
/// it, and the settings it was measured with, every one of which changes the
/// field. The flag says whether it is the pair as measured or the pair
/// steadied for synthesis (see [`flow_for`]).
type FlowKey = (Uuid, usize, usize, u64, bool);

fn flow_settings_key(s: &lumit_flow::FlowSettings) -> u64 {
    // Only the fields that change the *field* — the synthesis-side knobs
    // (occlusion, fallback, the guard) consume it and do not alter it, so
    // folding them in would split the cache for no reason.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    s.divisor.hash(&mut h);
    s.iterations.hash(&mut h);
    s.min_level_dim.hash(&mut h);
    s.refine_iters.hash(&mut h);
    s.flow_sigma2().to_bits().hash(&mut h);
    h.finish()
}

impl Default for DecodePool {
    fn default() -> Self {
        Self::new()
    }
}

impl DecodePool {

    /// Reserve what a decoded frame's rasters weigh, for as long as the frame
    /// lives (docs/13 §3).
    ///
    /// The rasters exist by the time this runs — they had to be decoded for
    /// their weight to be known — so a refusal is **recorded, not obeyed**: the
    /// ledger counts the denial and the pressure it reads from goes to the top,
    /// which is what makes the *next* decode trim before it starts. Obeying it
    /// would mean handing back a frame with layers missing, and changing the
    /// picture on a memory reading is the one thing the ladder never does.
    fn charge(&self, made: &CompFrame) -> Option<lumit_budget::Reservation> {
        self.ledger
            .as_ref()?
            .try_reserve(lumit_budget::Tier::Ram, weigh(&made.layers))
    }

    pub(crate) fn decode_jobs(
        &mut self,
        comp: Uuid,
        frame: usize,
        jobs: &[impl Borrow<CompJob>],
        media_epoch: u64,
        progress: &dyn Fn(usize),
    ) -> Result<CompFrame, String> {
        self.comp_decodes += 1;
        self.decoders.next_frame();
        for job in jobs {
            self.settle_job(job.borrow());
        }
        // Before a byte is decoded: a machine already at its ceiling gives up
        // the cold half of both stores first, so this frame's rasters land in
        // room that was made for them rather than on top of a cache nobody is
        // about to read.
        self.trim_under_pressure();
        let mut made = decode_comp(
            &mut self.decoders,
            &mut self.frame_cache,
            &mut self.flow_engine,
            &mut self.synthesis,
            self.refuse_substitution,
            &mut None,
            &mut self.flow_cache,
            self.gpu.as_ref(),
            comp,
            frame,
            jobs,
            media_epoch,
            progress,
        )?;
        made.held = self.charge(&made);
        Ok(made)
    }
}

fn decode(
    decoders: &mut OpenDecoders,
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    req: &Request,
    take: bool,
) -> Result<FramePixels, String> {
    if let Some((w, h)) = req.slate {
        return Ok(frame_cache::slate(cache, req, w, h));
    }
    // The extracted channels name the pixels as surely as the frame number
    // does — the same file read as `Z` is not the picture it opens as — so they
    // are part of the key rather than something the cache could get wrong.
    let cache_key = FrameCacheKey::from(req);
    let stamp = req.source.frame_stamp(req.frame);
    // A frame of a run saved over since it was read: the decoder may still
    // hold the old picture as the last one it handed out.
    if cache.peek(&cache_key).is_some_and(|hit| hit.stamp != stamp) {
        decoders.close(req.item);
    }
    if take
        && cache
            .peek(&cache_key)
            .is_some_and(|hit| hit.once && hit.stamp == stamp)
    {
        if let Some(hit) = cache.remove(&cache_key) {
            return Ok(FramePixels {
                width: hit.width,
                height: hit.height,
                rgba: hit.rgba,
                format: hit.format,
                frame: req.frame,
                item: req.item,
            });
        }
    }
    if let Some(hit) = cache.get(&cache_key).filter(|hit| hit.stamp == stamp) {
        return Ok(FramePixels {
            width: hit.width,
            height: hit.height,
            rgba: Arc::clone(&hit.rgba),
            format: hit.format,
            frame: req.frame,
            item: req.item,
        });
    }
    // Extract channels: the file's own reader, because the named channels are
    // the thing ffmpeg cannot reach (docs/impl/media-io.md §5b). Only an EXR
    // takes this path; anything else falls through and decodes as itself, which
    // is what the effect's dropdowns offering nothing already told the user.
    if let Some(slots) = &req.channels {
        if let Some(path) = lumit_media::exr::file_for(&req.source, req.frame) {
            let out = lumit_media::exr::downsample(
                lumit_media::exr::read_channels(&path, slots).map_err(|e| e.to_string())?,
                req.target_width,
            );
            let rgba = Arc::new(out.rgba);
            cache.insert(
                cache_key,
                CachedFrame {
                    width: out.width,
                    height: out.height,
                    rgba: Arc::clone(&rgba),
                    format: out.format,
                    once: false,
                    stamp,
                },
            );
            return Ok(FramePixels {
                width: out.width,
                height: out.height,
                rgba,
                format: out.format,
                frame: req.frame,
                item: req.item,
            });
        }
    }
    // One layer of a layered image file, or an Illustrator document: the
    // file's own reader again, since ffmpeg only ever opens the flattened
    // picture of the one and can't open the other.
    let stood_in = lumit_media::stand_ins();
    let (out, frame, keep) = match lumit_media::read_own(&req.source, req.frame, req.target_width) {
        Some(out) => (out.map_err(|e| e.to_string())?, req.frame, true),
        None => {
            let dec = decoders
                .open(req.item, &req.source)
                .map_err(|e| e.to_string())?;
            let frame = req.frame.min(dec.frame_count().saturating_sub(1));
            let out = dec
                .frame_or_stand_in(frame, req.target_width)
                .map_err(|e| e.to_string())?;
            (out, frame, !cfg!(target_arch = "wasm32"))
        }
    };
    // A stand-in is never kept, or the frame itself would never be asked
    // for again. The browser build's footage is kept where the page left it.
    if !keep || lumit_media::stand_ins() != stood_in {
        return Ok(FramePixels {
            width: out.width,
            height: out.height,
            rgba: Arc::new(out.rgba),
            format: out.format,
            frame,
            item: req.item,
        });
    }
    let rgba = Arc::new(out.rgba);
    cache.insert(
        cache_key,
        CachedFrame {
            width: out.width,
            height: out.height,
            rgba: Arc::clone(&rgba),
            format: out.format,
            once: false,
            stamp,
        },
    );
    Ok(FramePixels {
        width: out.width,
        height: out.height,
        rgba,
        format: out.format,
        frame,
        item: req.item,
    })
}

/// Measure the flow between two source frames, or return the pair already
/// measured for them.
///
/// **The one door both consumers go through.** A layer can want motion for two
/// reasons at once — the retime policy inventing an in-between frame, and Fast
/// motion blur or Datamosh streaking the current one — and before this they
/// each ran DIS separately over the same footage. Whichever asks first pays;
/// the other gets the answer. It is also what makes a scrub cheap, since going
/// back over a span re-asks for pairs already measured.
///
/// Keyed by content, never by timeline position: the source, the two frames,
/// and the settings that shape the measurement.
///
/// `settled` asks for the pair with every uncertain vector replaced by its
/// confident neighbours' motion ([`lumit_flow::borrow_uncertain`]), which is
/// what synthesis warps along. Motion blur wants the pair as measured, since
/// it does that borrowing itself in its own kernel. The steadied pair is a CPU
/// pass over the field, so it is cached like the measurement: an eight-sample
/// shutter draws eight moments from one pair and pays once.
#[allow(clippy::too_many_arguments)]
fn flow_for(
    flow_engine: &mut flow_engine::Lazy,
    flow_cache: &mut flow_store::FlowCache,
    gpu: Option<&lumit_gpu::GpuContext>,
    item: Uuid,
    frame_a: usize,
    frame_b: usize,
    grays: impl FnOnce() -> (lumit_flow::Gray, lumit_flow::Gray, bool),
    set: &lumit_flow::FlowSettings,
    settled: bool,
) -> Result<(Arc<lumit_flow::FlowField>, Arc<lumit_flow::FlowField>), String> {
    let key = (item, frame_a, frame_b, flow_settings_key(set), settled);
    if let Some(hit) = flow_cache.get(&key) {
        return Ok((Arc::clone(&hit.fwd), Arc::clone(&hit.bwd)));
    }
    let (fwd, bwd) = if settled {
        // Steadied from the pair as measured, which is cached on its own so a
        // Motion blur on the same clip reads the raw measurement it wants.
        // Each field borrows against the other before either is changed.
        let (fwd, bwd) = flow_for(
            flow_engine,
            flow_cache,
            gpu,
            item,
            frame_a,
            frame_b,
            grays,
            set,
            false,
        )?;
        (
            Arc::new(lumit_flow::borrow_uncertain(&fwd, &bwd)),
            Arc::new(lumit_flow::borrow_uncertain(&bwd, &fwd)),
        )
    } else {
        let engine = flow_engine.get(gpu)?;
        let (a, b, _) = grays();
        let (fwd, bwd) = engine.flow_pair_with(&a, &b, set);
        (Arc::new(fwd), Arc::new(bwd))
    };
    flow_cache.insert(
        key,
        CachedFlow {
            fwd: Arc::clone(&fwd),
            bwd: Arc::clone(&bwd),
        },
    );
    Ok((fwd, bwd))
}

/// Why the frame in front of you was painted by the built-in engine when the
/// layer asked for a model (docs/impl/addons.md §6.3, §9).
///
/// Preview substitutes rather than refusing, because a shot you cannot look at
/// is worse than one drawn with the other engine, but it never substitutes
/// quietly: this is what the Flow group's engine row reads its description
/// line from, and an export with a missing pack refuses to start rather than
/// writing the substitution to a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SynthesisRefusal {
    RuntimeMissing,
    PackMissing,
    Failed(String),
    /// The source is scene-linear float, whose values go above one, and the
    /// model was trained on nought to one. Clamping an EXR to paint a frame
    /// would be a quiet lie about the picture, so the built-in engine, which
    /// carries float end to end, paints this one.
    FloatSource,
}

/// The last refusal any decode pool met, the layer it was drawn for, and the
/// addons-folder generation it was true of.
///
/// Process-wide because the reader is the bridge and the writer is whichever
/// decode thread drew last. The layer is kept beside it because one of the
/// refusals is not about the machine at all: a scene-linear source is a fact
/// about one layer's footage, and the layer next to it on ordinary rushes is
/// painted by the model all the same. The lock is taken to read or write one
/// small value and never held across anything else.
static SYNTHESIS_REFUSAL: std::sync::OnceLock<
    std::sync::Mutex<Option<(u64, Uuid, SynthesisRefusal)>>,
> = std::sync::OnceLock::new();

fn machine_wide(why: &SynthesisRefusal) -> bool {
    !matches!(why, SynthesisRefusal::FloatSource)
}

/// The refusal still standing, and the layer it was about.
///
/// A refusal recorded before the user installed or removed something is not an
/// answer about what is installed now, so it is dropped rather than shown: the
/// addons folder's generation is kept beside it for exactly that.
fn refusal_held() -> Option<(Uuid, SynthesisRefusal)> {
    let held = SYNTHESIS_REFUSAL
        .get_or_init(Default::default)
        .lock()
        .ok()?;
    let (at, layer, why) = held.as_ref()?;
    (*at == lumit_ml::store::generation()).then(|| (*layer, why.clone()))
}

#[must_use]
pub fn synthesis_refusal(layer: Uuid) -> Option<SynthesisRefusal> {
    let (about, why) = refusal_held()?;
    (machine_wide(&why) || about == layer).then_some(why)
}

/// The refusal every layer shares, which is the one an export pre-flight can
/// ask about before it knows which layer it is going to draw.
fn machine_refusal() -> Option<SynthesisRefusal> {
    let (_, why) = refusal_held()?;
    machine_wide(&why).then_some(why)
}

pub(crate) fn note_synthesis(layer: Uuid, what: Option<SynthesisRefusal>) {
    let Ok(mut held) = SYNTHESIS_REFUSAL.get_or_init(Default::default).lock() else {
        return;
    };
    let failing = |held: &Option<(u64, Uuid, SynthesisRefusal)>| {
        matches!(held, Some((_, _, SynthesisRefusal::Failed(_))))
    };
    let was = failing(&held);
    match what {
        Some(why) => *held = Some((lumit_ml::store::generation(), layer, why)),
        // A frame painted proves the machine can paint, so a refusal about the
        // machine is stale. It proves nothing about another layer's source, so
        // that one stays where it was.
        None => {
            if held
                .as_ref()
                .is_none_or(|(_, about, why)| *about == layer || machine_wide(why))
            {
                *held = None;
            }
        }
    }
    if failing(&held) != was {
        MODEL_TURNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

static MODEL_TURNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[must_use]
pub fn model_turns() -> u64 {
    MODEL_TURNS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn synthesis_identity() -> Option<[u8; 32]> {
    lumit_ml::synthesis::installed_identity().map(named_for)
}

fn named_for(pack: [u8; 32]) -> [u8; 32] {
    match refusal_held() {
        Some((_, SynthesisRefusal::Failed(_))) => blake3::keyed_hash(&pack, b"failing").into(),
        _ => pack,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub comp: Uuid,
    pub layer: Uuid,
    pub clip: Option<Uuid>,
}

/// Every layer and clip in `doc` whose Flow engine names a model this machine
/// cannot run (docs/impl/addons.md §6.3).
///
/// One function, two readers: the Flow group's engine row says so in preview,
/// and export start refuses before it writes a frame. Preview drawing with
/// the built-in engine and an export writing the same substitution are
/// different things: a preview is a thing you are looking at, and a file is a
/// thing you keep (docs/08 §3.1, docs/04 §10 - an export never silently
/// downgrades).
///
/// It lives here rather than in `lumit-ml` because it reads a document, and
/// `lumit-ml` knows nothing about one: it is a leaf crate under `lumit-core`,
/// not above it.
#[must_use]
pub fn addon_needs(doc: &lumit_core::model::Document) -> Vec<Need> {
    use lumit_core::model::{LayerKind, ProjectItem};
    use lumit_core::retime::{FlowEngineChoice, Interpolation};
    let wants_model = |interpolation: &Interpolation| matches!(interpolation, Interpolation::Flow(p) if p.engine == FlowEngineChoice::Rife);
    // Asked once for the whole document, off the snapshot, so a project with
    // three hundred layers does not walk the addons folder three hundred
    // times.
    if !doc.items.iter().any(|item| match item {
        ProjectItem::Composition(comp) => comp.layers.iter().any(|layer| {
            wants_model(&layer.interpolation)
                || matches!(&layer.kind, LayerKind::Sequence { clips }
                    if clips.iter().any(|clip| wants_model(&clip.interpolation)))
        }),
        _ => false,
    }) {
        return Vec::new();
    }
    // Installed is not the same as able to paint. The runtime can be there and
    // refuse to load, and the pack can be the one the last frame that asked
    // could not open, and an export that started on either of those would write
    // the built-in engine's frames under the name of a model. The row reads the
    // same three pieces of evidence, which is what "one function, two readers"
    // means (§6.3).
    if lumit_ml::synthesis::installed_identity().is_some()
        && !matches!(
            lumit_ml::runtime::status(),
            lumit_ml::runtime::RuntimeStatus::Missing
                | lumit_ml::runtime::RuntimeStatus::Failed { .. }
        )
        && machine_refusal().is_none()
    {
        return Vec::new();
    }

    let mut needs = Vec::new();
    for item in &doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        for layer in &comp.layers {
            if wants_model(&layer.interpolation) {
                needs.push(Need {
                    comp: comp.id,
                    layer: layer.id,
                    clip: None,
                });
            }
            let LayerKind::Sequence { clips } = &layer.kind else {
                continue;
            };
            for clip in clips.iter().filter(|clip| wants_model(&clip.interpolation)) {
                needs.push(Need {
                    comp: comp.id,
                    layer: layer.id,
                    clip: Some(clip.id),
                });
            }
        }
    }
    needs
}

/// A model refusal as the sentence the export queue's row shows for the run it
/// abandoned. The same channel every other export failure comes back through,
/// and the one place the reason has to be said in words rather than picked off
/// an enum, because nothing is left on screen to hang the enum on.
pub(crate) fn refusal_sentence(why: &SynthesisRefusal) -> String {
    match why {
        SynthesisRefusal::RuntimeMissing => "the model runtime is not installed".into(),
        SynthesisRefusal::PackMissing => "the RIFE pack is not installed".into(),
        SynthesisRefusal::Failed(detail) => format!("RIFE would not run here: {detail}"),
        SynthesisRefusal::FloatSource => "RIFE cannot read values above white".into(),
    }
}

fn synthesis_refusal_of(why: &lumit_ml::error::MlError) -> SynthesisRefusal {
    match why {
        lumit_ml::error::MlError::RuntimeMissing => SynthesisRefusal::RuntimeMissing,
        lumit_ml::error::MlError::PackMissing(_) => SynthesisRefusal::PackMissing,
        other => SynthesisRefusal::Failed(other.to_string()),
    }
}

/// The flow engine for this pool: on the renderer's device when one was
/// shared, otherwise a headless device of its own, otherwise the CPU oracle.
fn flow_engine_for(gpu: Option<&lumit_gpu::GpuContext>) -> lumit_flow::FlowEngine {
    match gpu {
        Some(ctx) => lumit_flow::FlowEngine::with_context(ctx).yielding(crate::cancel::requested),
        None => lumit_flow::FlowEngine::new_auto(),
    }
}

/// Translate a layer's stored [`lumit_core::retime::FlowParams`] into the
/// plain-numbers [`lumit_flow::FlowSettings`] the engine takes.
///
/// `lumit-flow` is an engine crate that knows nothing of the document, so the
/// mapping has to live somewhere that sees both — here, once, so preview,
/// export and the flow cache can never translate the same parameters into two
/// different measurements.
pub fn flow_settings(p: &lumit_core::retime::FlowParams) -> lumit_flow::FlowSettings {
    use lumit_core::retime::{FlowFallback, OcclusionMode};
    lumit_flow::FlowSettings {
        divisor: p.resolution.divisor(),
        iterations: p.detail.iterations(),
        min_level_dim: p.detail.min_level_dim(),
        smoothness: p.smoothness as f32,
        occlusion: match p.occlusion {
            OcclusionMode::VisibleOnly => lumit_flow::OcclusionMode::VisibleOnly,
            OcclusionMode::Blend => lumit_flow::OcclusionMode::Blend,
        },
        fallback: match p.fallback {
            FlowFallback::Blend => lumit_flow::Fallback::Blend,
            FlowFallback::Nearest => lumit_flow::Fallback::Nearest,
        },
        hud_guard: p.hud_guard,
        refine_iters: p.detail.refine_iters(),
    }
}

/// The in-between frame as the model paints it, or the reason it did not.
///
/// The pack is opened on the first frame that asks and kept for the life of
/// the pool: opening one costs about a second while DirectML compiles the
/// graph, and a scrub asks for a frame many times a second. A pack that
/// refused to open is kept as the refusal for the same reason, so a machine
/// with nothing installed does not try to open nothing sixty times a second.
/// Installing one moves the addons folder's generation, and the next frame
/// opens the pack that has just arrived.
pub(crate) fn synthesised(
    synthesis: &mut Option<(
        u64,
        Result<lumit_ml::synthesis::Synthesis, lumit_ml::error::MlError>,
    )>,
    a: &[u8],
    b: &[u8],
    width: usize,
    height: usize,
    phi: f32,
    float: bool,
) -> Result<Vec<u8>, SynthesisRefusal> {
    if float {
        return Err(SynthesisRefusal::FloatSource);
    }
    opened(synthesis)?
        .synthesise(a, b, width, height, phi)
        .map_err(|why| synthesis_refusal_of(&why))
}

pub(crate) fn opened(
    synthesis: &mut Option<(
        u64,
        Result<lumit_ml::synthesis::Synthesis, lumit_ml::error::MlError>,
    )>,
) -> Result<&mut lumit_ml::synthesis::Synthesis, SynthesisRefusal> {
    // A pack installed since the door was opened is a different answer, and
    // one the user has just pressed a button to get.
    let now = lumit_ml::store::generation();
    if synthesis.as_ref().is_none_or(|(at, _)| *at != now) {
        *synthesis = Some((now, lumit_ml::synthesis::Synthesis::open()));
    }
    let (_, door) = synthesis.as_mut().ok_or(SynthesisRefusal::PackMissing)?;
    door.as_mut().map_err(|why| synthesis_refusal_of(why))
}

mod card_pairs;
mod deep_pair;
mod flow_engine;
mod flow_store;
mod held;
pub(crate) mod neighbour_fields;
mod neighbour_frames;
pub(crate) mod on_card;
pub(crate) mod source;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod float_flow_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;


mod pool;
use pool::decode_comp;
