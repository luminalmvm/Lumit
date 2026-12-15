//! Naming a finished frame, so it need never be rendered twice.
//!
//! # In plain terms
//!
//! Rendering a comp frame is the most expensive thing the application does, and
//! scrubbing back and forth over the same few frames should not pay for it every
//! time. The trick is to give each finished frame an honest **name**: a hash of
//! everything that went into it — every layer's transform, effects, masks, blend
//! and switches, which file each footage layer reads and which frame of it, plus
//! the resolution tier. Two frames with the same name are guaranteed to be the
//! same picture, so one can stand in for the other (docs/06 §5.2; cache entries
//! are keyed by content, never by timeline position).
//!
//! Naming by content is what makes editing feel light. Renaming a layer, moving
//! the work area or selecting something changes the document but not the
//! picture, so every cached frame survives. Nudging one layer's position
//! invalidates only the frames that layer appears in. A cruder scheme — "throw
//! everything away whenever the document changes" — re-renders the whole comp
//! after every keystroke, which is exactly the behaviour this replaces.
//!
//! A frame is only nameable once all its footage is probed: until then the
//! pipeline does not know which source frame a layer will show, so it renders
//! live and banks nothing ([`frame_key`] answers `None`).

use crate::plan::Quality;
use crate::source::{SourceProbe, SourceProbes};
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

/// A frame's cache-bar tier (docs/06 §5.6): green plays now, blue promotes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CacheTier {
    None,
    Ram,
    Disk,
}

/// One display-ready comp frame in the RAM tier (sRGB bytes as shown and as
/// exported — the same pixels).
pub struct CachedCompFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl lumit_cache::ByteSized for CachedCompFrame {
    fn byte_size(&self) -> usize {
        self.rgba.len() + 16
    }
}

pub struct Stamper<'a> {
    doc: &'a Document,
    probes: &'a dyn SourceProbes,
    quality: Quality,
}

impl<'a> Stamper<'a> {
    #[must_use]
    pub fn new(doc: &'a Document, probes: &'a dyn SourceProbes, quality: Quality) -> Self {
        Self {
            doc,
            probes,
            quality,
        }
    }
}

impl Stamper<'_> {
    /// The file's stamp when it has been saved over since it was brought in,
    /// so the frames made from the old one, on disk too, are never shown for
    /// it. Nothing for a file still as it was, so every name from before this
    /// still stands. In a run of stills it is the frame's own file, and only a
    /// file written after the run was brought in counts.
    fn saved_over(&self, item: Uuid, media: &lumit_core::model::MediaRef, frame: usize) -> String {
        let secs = |t: std::time::SystemTime| {
            t.duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        };
        let fingerprint = media.fingerprint.as_ref();
        let run = match self.doc.item(item) {
            Some(lumit_core::model::ProjectItem::Footage(f)) if std::ptr::eq(&f.media, media) => {
                f.sequence_fps()
            }
            _ => None,
        };
        let stamp = match run {
            Some(fps) => lumit_media::sequence::MediaSource {
                path: (&media.absolute_path).into(),
                sequence_fps: Some(fps),
                ..Default::default()
            }
            .frame_stamp(frame)
            .filter(|(_, at)| fingerprint.is_none_or(|fp| secs(*at) > fp.mtime_secs)),
            None => lumit_media::sequence::MediaSource::file(&media.absolute_path)
                .stamped()
                .stamp
                .filter(|(size, at)| {
                    fingerprint.is_none_or(|fp| *size != fp.size || secs(*at) != fp.mtime_secs)
                }),
        };
        stamp.map(|s| format!("#s{s:?}")).unwrap_or_default()
    }
}

impl lumit_eval::SourceStamper for Stamper<'_> {
    fn source_fps(&self, item: Uuid) -> Option<f64> {
        self.probes.probe(item).video().map(|(fps, ..)| fps)
    }

    /// The camera the picture is actually drawn with — the solve link followed,
    /// through the same store [`crate::build`] and [`crate::headless`]
    /// read. Without this a linked camera's frames would be named by the
    /// transform the document happens to hold, which is not the transform they
    /// were drawn with, and a solve landing would hand back every frame made
    /// before it. `None` with no camera layer, which the key reads as the
    /// default camera.
    fn camera(
        &self,
        doc: &std::sync::Arc<Document>,
        comp: &lumit_core::model::Composition,
        t: f64,
    ) -> Option<lumit_core::model::CameraPose> {
        crate::track::linked_pose(doc, comp, t).map(|l| l.pose)
    }

    fn solves(&self) -> Option<&dyn lumit_core::track::CameraSolveStore> {
        Some(&crate::track::Store)
    }

    /// What the comp's mix sounds like, for a driver reading *This comp*
    /// (docs/impl/audio-nodes.md §3). The fingerprint is taken off the same
    /// job list [`crate::audio_tap::DocumentAudio`] sums, so the term in the
    /// name and the sound the driver reads cannot come apart.
    fn mix_fingerprint(&self, doc: &std::sync::Arc<Document>, comp: &Composition) -> Option<u64> {
        Some(crate::audio_tap::mix_fingerprint(doc, comp))
    }

    /// Which synthesis pack a layer on the model engine is painted by
    /// (docs/impl/addons.md §7). Asked once per frame named, so the answer is
    /// worked out once and remembered until the addons folder changes: a walk
    /// of that folder here, or the manifest copy the reading used to make,
    /// would be a directory read and twenty allocations inside the render loop.
    fn synthesis_identity(&self) -> Option<[u8; 32]> {
        lumit_ml::synthesis::installed_identity()
    }

    /// Which pack a layer's planes-tier analysis is read by, and what that
    /// instance's analysis actually holds (docs/impl/addons.md §7). The pack is
    /// remembered the same way and for the same reason as the synthesis pack's:
    /// the frame key asks this on every frame it names.
    ///
    /// The run's own name is folded in because an analysis landing moves
    /// nothing else in a frame's name: the document is untouched and the
    /// installed pack is the one it always was, so every frame banked before
    /// the run would be served back with no depth in it, forever (§13). That
    /// is also why this answers rather than declining when no pack is
    /// installed: the first run to land has to rename the frames it changes,
    /// and dropping it has to name them back.
    fn planes_identity(
        &self,
        task: lumit_core::planes::PlaneTask,
        instance: Uuid,
    ) -> Option<[u8; 32]> {
        let mut out =
            lumit_ml::store::installed_identity(crate::planes::ml_task(task)).unwrap_or_default();
        let run = crate::planes::content(instance).unwrap_or(0);
        for (slot, byte) in out.iter_mut().zip(run.to_le_bytes()) {
            *slot ^= byte;
        }
        Some(out)
    }

    /// What a Roto brush's run holds at this frame, and for a prompted brush
    /// which pack cuts its base frame (docs/impl/addons.md §7). The planes
    /// tier's answer in every respect, one tier along.
    ///
    /// The frame's own stored chain hash rather than the whole run's content,
    /// because that is what this tier already files a matte under: a
    /// re-propagation after a correction renames exactly the frames whose
    /// matte moved, and leaves the ones it copied where they were.
    fn roto_identity(&self, instance: Uuid, frame: i64, segments: bool) -> Option<[u8; 32]> {
        let mut out = if segments {
            lumit_ml::segment::installed_identity().unwrap_or_default()
        } else {
            [0; 32]
        };
        let run = crate::roto::stored_chain(instance, frame).unwrap_or_default();
        for (slot, byte) in out.iter_mut().zip(run) {
            *slot ^= byte;
        }
        Some(out)
    }

    /// The library's LUT a row is read from when its own file is missing, so
    /// the frame is named by the file it was drawn with.
    fn file_on_this_machine(&self, path: &str) -> Option<String> {
        crate::library_luts::found(path)
    }

    /// What a library font's files hold, for a Text layer drawn with one, so
    /// the frames drawn before it arrived or after it left are not served.
    fn font_identity(&self, family: &str) -> Option<[u8; 32]> {
        lumit_text::fonts::library_identity(family)
    }

    fn stamp(&self, item: Uuid, lt: f64, native: bool) -> Option<(String, u64)> {
        self.stamp_with(item, lt, native, None)
    }

    /// The footage layer's own stamp, which knows the layer and so whether it
    /// decodes at shown size, as the plan's footage job asks.
    fn stamp_layer(
        &self,
        item: Uuid,
        lt: f64,
        native: bool,
        layer: &lumit_core::model::Layer,
    ) -> Option<(String, u64)> {
        let shown = (!native && self.quality.shown_size)
            .then(|| lumit_core::shown_size::largest_scale(self.doc, layer))
            .flatten();
        self.stamp_with(item, lt, native, shown)
    }
}

impl Stamper<'_> {
    fn stamp_with(
        &self,
        item: Uuid,
        lt: f64,
        native: bool,
        shown: Option<f32>,
    ) -> Option<(String, u64)> {
        // A 3D model is never probed, so it is named by its file as it is on
        // disk now, or a model saved over would keep its old frames.
        if let Some(lumit_core::model::ProjectItem::Footage(f)) = self.doc.item(item) {
            let path = f.media.on_disk();
            if lumit_scene::is_model(path) {
                let stamp = lumit_media::sequence::MediaSource::file(path)
                    .stamped()
                    .stamp;
                let chosen = lumit_scene::blender::choices();
                // The moment names the frame only if the file has takes to show.
                let frame = match crate::model::known_still(self.doc, item) {
                    true => 0,
                    false => lt.to_bits(),
                };
                return Some((format!("model#{path}#{stamp:?}#{chosen}"), frame));
            }
        }
        // The same proxy resolution point the decode planner goes through
        // (`crate::source::effective_media`), and for the reason the key
        // exists at all: the name of a frame has to say which file its pixels
        // came out of, or a proxy frame and a full-resolution frame of the same
        // moment share a name and one is served for the other. The path is in
        // the stamp already — so folding the choice in is nothing more than
        // asking the same question the plan asked.
        let (media, probe) = crate::source::effective_media(self.doc, self.probes, item)?;
        // The item's colour space (docs/impl/ocio.md §5.5). It goes in
        // *this* item's stamp rather than in the comp's own name, so
        // reassigning one item retires that item's frames and leaves every
        // other frame of the comp exactly where it was.
        //
        // A source layer goes in beside it: two layers of one document are two
        // pictures out of the same file. Only for the item's own media, as in
        // the plan, since a proxy has no layers to pick from.
        let (space, source_layer, read_as) = match self.doc.item(item) {
            Some(lumit_core::model::ProjectItem::Footage(f)) => (
                f.colour_space.as_deref().unwrap_or(""),
                f.source_layer.filter(|_| std::ptr::eq(&f.media, media)),
                // How the file is read changes its frames and its pixels, so
                // it names them too. Nothing is added while the file is read
                // as it is, and every name from before this existed stands.
                if f.interpretation.is_default() {
                    String::new()
                } else {
                    format!("#i{:?}", f.interpretation)
                },
            ),
            _ => ("", None, String::new()),
        };
        let source_layer = source_layer.map(|n| format!("#l{n}")).unwrap_or_default();
        // Missing media renders the slate (docs/07 §3.3), which is perfectly
        // cacheable: it is a pure function of the size. Key it on the state
        // and the path so relinking retires those frames — returning None
        // here would instead make every frame of the comp unkeyable, so a
        // project with one lost file would cache nothing at all.
        if probe.slates() {
            return Some((format!("missing#{}", media.relative_path), 0));
        }
        // Audio-only contributes no picture but is fully known, so it is a
        // stable stamp rather than an unkeyable unknown.
        if probe == SourceProbe::AudioOnly {
            return Some((format!("audio#{}", media.relative_path), 0));
        }
        let (fps, width, _height, frames) = probe.video()?;
        let source_frame = ((lt * fps).round().max(0.0) as usize).min(frames.saturating_sub(1));
        // Key at the SPECIFIED resolution: draft frames are never cached, so
        // the content-hash key always represents the settled resolution.
        let settled = Quality {
            draft: false,
            ..self.quality
        };
        // A layer that needs flow decodes at its own width whatever the preview
        // tier says, so its name must say so too — the plan and this
        // stamp must never disagree about the width the pixels have.
        let target = if native {
            None
        } else {
            settled.target_width_shown(width, shown)
        };
        let on_disk = self.saved_over(item, media, source_frame);
        Some((
            format!(
                "{}#w{}#c{space}{source_layer}{read_as}{on_disk}",
                media.absolute_path,
                target.unwrap_or(0)
            ),
            source_frame as u64,
        ))
    }
}

/// The content-hash name of `comp`'s frame at integer `frame`, or `None` while
/// some footage is still unprobed (rendered live, never banked).
#[must_use]
pub fn frame_key(
    doc: &std::sync::Arc<Document>,
    comp: &Composition,
    frame: usize,
    quality: Quality,
    probes: &dyn SourceProbes,
) -> Option<u128> {
    let t = frame as f64 / comp.frame_rate.fps().max(1.0);
    frame_key_at(doc, comp, t, quality, probes)
}

/// [`frame_key`] at a comp time rather than an integer frame — the form a
/// nested comp is named in, since a Precomp layer's time is its layer time,
/// which need not land on the nested comp's own frame grid.
#[must_use]
pub fn frame_key_at(
    doc: &std::sync::Arc<Document>,
    comp: &Composition,
    t: f64,
    quality: Quality,
    probes: &dyn SourceProbes,
) -> Option<u128> {
    let stamper = Stamper::new(doc, probes, quality);
    lumit_eval::comp_frame_key(
        doc,
        comp,
        t,
        lumit_eval::Quality {
            divisor: quality.tag(),
        },
        &stamper,
    )
    .map(|k| match doc.colour_depth {
        lumit_core::model::ColourDepth::Sixteen => k.0,
        depth => folded(b"depth/", k.0, &depth.bits().to_le_bytes()),
    })
}

pub(crate) fn folded(tag: &[u8], key: u128, extra: &[u8]) -> u128 {
    let mut h = blake3::Hasher::new();
    h.update(tag);
    h.update(&key.to_le_bytes());
    h.update(extra);
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

#[derive(PartialEq, Eq, Hash)]
pub(crate) struct InputPlan {
    pub picture: u128,
    pub path: Vec<Uuid>,
    pub time: u64,
    pub frame: u64,
    pub scale: u32,
    pub rebuild: bool,
    pub own_moment: bool,
}

type Plan = std::sync::Arc<Vec<crate::draw::CompLayerDraw>>;

#[derive(Default)]
pub struct InputPlans(std::cell::RefCell<std::collections::HashMap<InputPlan, Plan>>);

impl InputPlans {
    pub(crate) fn prepare(&self, key: InputPlan, build: impl FnOnce() -> Plan) -> Plan {
        if let Some(known) = self.0.borrow().get(&key) {
            return known.clone();
        }
        let draws = build();
        self.0.borrow_mut().insert(key, draws.clone());
        draws
    }
}

/// Names a nested comp's frame for the draw builder and the decode planner
/// (docs/06 §5.2): the key [`frame_key_at`] gives that comp at that
/// layer time, the same whichever parent asks for it. `None` when the frame
/// must not be cached — some footage unprobed, or a draft render, whose
/// decode is narrower than the settled name would claim.
///
/// `doc` is the document the comp is read from: the project, or for a copy of
/// a graphics template the document its values make. The name is made from
/// it, so two copies with two values are two names.
pub trait NestedKeyer {
    fn input_plans(&self, _doc: &std::sync::Arc<Document>) -> Option<&InputPlans> {
        None
    }

    fn next_group(&self, _parent: &Composition, _own_moment: bool) -> Option<u64> {
        Some(0)
    }

    fn draw_key(
        &self,
        doc: &std::sync::Arc<Document>,
        nested: &Composition,
        lt: f64,
        inputs: Option<&lumit_core::model::EffectInstance>,
        _placement: (u64, f64, f32),
    ) -> Option<u128> {
        self.nested_key_with(doc, nested, lt, inputs)
    }

    fn stores_pictures(&self) -> bool {
        true
    }

    fn nested_key(
        &self,
        doc: &std::sync::Arc<Document>,
        nested: &Composition,
        lt: f64,
    ) -> Option<u128>;

    /// The same name, with a placed node graph's own Input values folded in
    /// (docs/impl/node-graph-comp.md §5.3): a graph placed twice with two sets
    /// of values is two pictures, so it must be two names.
    ///
    /// The default answers `nested_key` when the layer carries no instance and
    /// `None` when it does, which is the safe direction: a keyer that cannot
    /// fold the instance says the frame is unnameable rather than naming two
    /// pictures alike.
    fn nested_key_with(
        &self,
        doc: &std::sync::Arc<Document>,
        nested: &Composition,
        lt: f64,
        inputs: Option<&lumit_core::model::EffectInstance>,
    ) -> Option<u128> {
        match inputs {
            None => self.nested_key(doc, nested, lt),
            Some(_) => None,
        }
    }
}

/// The renderer's [`NestedKeyer`]: the probes a render already gathered, and
/// the quality it renders at.
pub struct NestedKeys<'a> {
    plans: InputPlans,
    colour: u64,
    document: &'a std::sync::Arc<Document>,
    probes: &'a dyn SourceProbes,
    quality: Quality,
    stores_pictures: bool,
    has_footage: std::cell::OnceCell<bool>,
    group: std::cell::Cell<u64>,
    uses: std::cell::RefCell<std::collections::HashMap<u128, usize>>,
    names: std::cell::RefCell<std::collections::HashMap<(Uuid, u64), Option<u128>>>,
}

impl<'a> NestedKeys<'a> {
    const OWN_MOMENT: u64 = 0;

    fn can_name(&self) -> bool {
        !self.quality.draft && !crate::nearest::active() && !crate::build::outlines_only()
    }

    fn original(&self, doc: &std::sync::Arc<Document>, nested: &Composition) -> bool {
        std::sync::Arc::ptr_eq(doc, self.document)
            && doc
                .comp(nested.id)
                .is_some_and(|own| std::ptr::eq(own, nested))
    }

    pub(crate) fn take_uses(&self) -> std::collections::HashMap<u128, usize> {
        self.plans.0.borrow_mut().clear();
        self.uses.take()
    }

    pub(crate) fn new(
        document: &'a std::sync::Arc<Document>,
        probes: &'a dyn SourceProbes,
        quality: Quality,
        stores_pictures: bool,
        colour: u64,
    ) -> Self {
        Self {
            plans: InputPlans::default(),
            colour,
            document,
            probes,
            quality,
            stores_pictures,
            has_footage: Default::default(),
            group: Default::default(),
            uses: Default::default(),
            names: Default::default(),
        }
    }
}

impl NestedKeyer for NestedKeys<'_> {
    fn input_plans(&self, doc: &std::sync::Arc<Document>) -> Option<&InputPlans> {
        std::sync::Arc::ptr_eq(doc, self.document).then_some(&self.plans)
    }

    fn next_group(&self, parent: &Composition, own_moment: bool) -> Option<u64> {
        if own_moment {
            return Some(Self::OWN_MOMENT);
        }
        if self.stores_pictures {
            return Some(1);
        }
        let mut sources = std::collections::HashSet::new();
        if !parent.layers.iter().any(|layer| match &layer.kind {
            lumit_core::model::LayerKind::Precomp { comp } => !sources.insert(*comp),
            lumit_core::model::LayerKind::Sequence { .. } => true,
            _ => false,
        }) {
            return None;
        }
        let group = self.group.get();
        self.group.set(group + 1);
        Some(group + 1)
    }

    fn draw_key(
        &self,
        doc: &std::sync::Arc<Document>,
        nested: &Composition,
        lt: f64,
        inputs: Option<&lumit_core::model::EffectInstance>,
        (group, frame, gain): (u64, f64, f32),
    ) -> Option<u128> {
        if self.stores_pictures && group != Self::OWN_MOMENT {
            return self.nested_key_with(doc, nested, lt, inputs);
        }
        let local = !self.stores_pictures
            && inputs.is_none()
            && self.can_name()
            && self.original(doc, nested)
            && !*self.has_footage.get_or_init(|| {
                doc.items
                    .iter()
                    .any(|item| matches!(item, lumit_core::model::ProjectItem::Footage(_)))
            });
        let mut h = blake3::Hasher::new();
        h.update(b"sibling/");
        h.update(&group.to_le_bytes());
        h.update(nested.id.as_bytes());
        h.update(&lt.to_le_bytes());
        h.update(&frame.to_le_bytes());
        h.update(&gain.to_le_bytes());
        if !local {
            h.update(&self.nested_key_with(doc, nested, lt, inputs)?.to_le_bytes());
        }
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&h.finalize().as_bytes()[..16]);
        let key = u128::from_le_bytes(bytes);
        *self.uses.borrow_mut().entry(key).or_default() += 1;
        Some(key)
    }

    fn stores_pictures(&self) -> bool {
        self.stores_pictures
    }

    fn nested_key(
        &self,
        doc: &std::sync::Arc<Document>,
        nested: &Composition,
        lt: f64,
    ) -> Option<u128> {
        if !self.can_name() {
            return None;
        }
        // Named the way this thread shows models, as the frame around it is.
        let compute = || {
            let key = frame_key_at(doc, nested, lt, self.quality, self.probes)?;
            Some(crate::model::named_as_shown(match self.colour {
                0 => key,
                colour => folded(b"colour/", key, &colour.to_le_bytes()),
            }))
        };
        if !self.original(doc, nested) {
            return compute();
        }
        let address = (nested.id, lt.to_bits());
        if let Some(&known) = self.names.borrow().get(&address) {
            return known;
        }
        let name = compute();
        self.names.borrow_mut().insert(address, name);
        name
    }

    fn nested_key_with(
        &self,
        doc: &std::sync::Arc<Document>,
        nested: &Composition,
        lt: f64,
        inputs: Option<&lumit_core::model::EffectInstance>,
    ) -> Option<u128> {
        let base = self.nested_key(doc, nested, lt)?;
        let Some(inst) = inputs else {
            return Some(base);
        };
        let stamper = Stamper::new(doc, self.probes, self.quality);
        let extra = lumit_eval::instance_key(
            doc,
            nested,
            inst,
            lt,
            lumit_eval::Quality {
                divisor: self.quality.tag(),
            },
            &stamper,
        )?;
        // Both halves through the same hash the names themselves are made
        // with, so the pair cannot collide the way a mix of two 128-bit
        // numbers can.
        let mut h = blake3::Hasher::new();
        h.update(b"placed-graph/");
        h.update(&base.to_le_bytes());
        h.update(&extra.to_le_bytes());
        let mut k = [0u8; 16];
        k.copy_from_slice(&h.finalize().as_bytes()[..16]);
        Some(u128::from_le_bytes(k))
    }
}

#[must_use]
pub fn comp_frame_count(comp: &Composition) -> usize {
    let dur = comp.duration.0.to_f64();
    (dur * comp.frame_rate.fps()).round().max(1.0) as usize
}

/// Work-area frame span of a comp (start, end-exclusive); full when unset.
#[must_use]
pub fn work_area_frames(comp: &Composition) -> (usize, usize) {
    let total = comp_frame_count(comp);
    let fps = comp.frame_rate.fps().max(1.0);
    match comp.work_area {
        Some((a, b)) => {
            let s = ((a.0.to_f64() * fps).round() as usize).min(total.saturating_sub(1));
            let e = ((b.0.to_f64() * fps).round() as usize).clamp(s + 1, total);
            (s, e)
        }
        None => (0, total),
    }
}

/// Frame visit order for the idle background cache fill: the playhead first,
/// then a forward-biased walk — roughly three frames ahead of the playhead for
/// every one behind — because playback and scrubbing usually head forwards, so
/// the frames most likely to be viewed next should cache first. Every work-area
/// frame appears exactly once.
#[must_use]
pub fn fill_walk_order(playhead: usize, start: usize, end: usize) -> Vec<usize> {
    let mut order = Vec::new();
    if end <= start || playhead < start || playhead >= end {
        return order;
    }
    let span = end - start;
    order.push(playhead);
    let (mut ahead, mut behind) = (1usize, 1usize);
    let mut k = 0usize;
    while order.len() < span && k < span * 2 + 8 {
        // One behind for every three ahead; when a side is exhausted the other
        // takes over so every frame is still visited.
        let want_behind = k % 4 == 3;
        let forward = playhead + ahead;
        if !want_behind && forward < end {
            order.push(forward);
            ahead += 1;
        } else if let Some(f) = playhead.checked_sub(behind).filter(|f| *f >= start) {
            order.push(f);
            behind += 1;
        } else if forward < end {
            order.push(forward);
            ahead += 1;
        }
        k += 1;
    }
    order
}

/// Frames to warm ahead of the playhead during playback: the bounded forward
/// window `[playhead + 1, playhead + lookahead]`, clamped to the work-area end
/// (`end` exclusive). Playback presentation chases the audio clock, so warming
/// a little ahead of it keeps the work-area loop smooth once frames are cached
/// (docs/impl/playback-scheduler.md §5). Empty once the playhead reaches the end.
#[must_use]
pub fn playback_lookahead(playhead: usize, end: usize, lookahead: usize) -> Vec<usize> {
    let first = playhead.saturating_add(1);
    let stop = first.saturating_add(lookahead).min(end);
    (first..stop).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::model::{
        Composition, Layer, LayerKind, LinearColour, MediaRef, ProjectItem, Switches,
        TransformGroup,
    };
    use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
    use std::collections::HashMap;

    fn footage_comp() -> (std::sync::Arc<Document>, Composition, Uuid) {
        let mut doc = Document::new();
        let item = Uuid::now_v7();
        doc.items
            .push(ProjectItem::Footage(lumit_core::model::FootageItem {
                sequence: None,
                id: item,
                name: "clip.mp4".into(),
                media: MediaRef {
                    relative_path: "clip.mp4".into(),
                    absolute_path: "/media/clip.mp4".into(),
                    fingerprint: None,
                    extra: serde_json::Map::new(),
                },
                extra: serde_json::Map::new(),
                colour_space: None,
                source_layer: None,
                interpretation: Default::default(),
            }));
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: "Scene".into(),
            width: 64,
            height: 64,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(4, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![Layer {
                graph: Default::default(),
                markers: Vec::new(),
                id: Uuid::now_v7(),
                name: "clip".into(),
                kind: LayerKind::Footage { item },
                in_point: CompTime(Rational::ZERO),
                out_point: CompTime(Rational::new(4, 1).unwrap()),
                start_offset: CompTime(Rational::ZERO),
                transform: TransformGroup::default(),
                matte: None,
                parent: None,
                label: 0,
                volume_db: lumit_core::anim::Property::zero(),
                pan: lumit_core::anim::Property::zero(),
                audio_only: false,
                audio_streams: Default::default(),
                adjustment: false,
                pitch_follows_speed: false,
                audio_routes: Default::default(),
                audio_gain_db: 0.0,
                automation: Default::default(),
                duck: None,
                retime: None,
                interpolation: Default::default(),
                parked_flow: None,
                grade_versions: None,
                graph_inputs: None,
                blend: Default::default(),
                masks: Vec::new(),
                paint: Vec::new(),
                puppet: None,
                effects: Vec::new(),
                styles: Vec::new(),
                switches: Switches::default(),
                extra: serde_json::Map::new(),
            }],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        (std::sync::Arc::new(doc), comp, item)
    }

    fn probed(item: Uuid) -> HashMap<Uuid, SourceProbe> {
        let mut probes = HashMap::new();
        probes.insert(
            item,
            SourceProbe::Video {
                fps: 30.0,
                width: 64,
                height: 64,
                frames: 120,
                audio: false,
            },
        );
        probes
    }

    #[test]
    fn an_unprobed_source_makes_the_frame_unkeyable() {
        let (doc, comp, item) = footage_comp();
        let q = Quality::default();
        assert!(
            frame_key(&doc, &comp, 0, q, &crate::source::NoProbes).is_none(),
            "unprobed footage must make the frame unkeyable"
        );
        assert!(frame_key(&doc, &comp, 0, q, &probed(item)).is_some());
    }

    #[test]
    fn each_resolution_tier_names_separately() {
        let (doc, comp, item) = footage_comp();
        let probes = probed(item);
        let full = frame_key(&doc, &comp, 0, Quality::default(), &probes).unwrap();
        let half = frame_key(
            &doc,
            &comp,
            0,
            Quality {
                divisor: 2,
                ..Quality::default()
            },
            &probes,
        )
        .unwrap();
        assert_ne!(full, half);
    }

    #[test]
    fn each_colour_depth_names_separately() {
        let (doc, comp, item) = footage_comp();
        let (q, probes) = (Quality::default(), probed(item));
        let names = [8, 16, 32].map(|bits| {
            let mut doc = (*doc).clone();
            doc.colour_depth = lumit_core::model::ColourDepth::from_bits(bits);
            frame_key(&std::sync::Arc::new(doc), &comp, 0, q, &probes).unwrap()
        });
        assert_eq!(names[1], frame_key(&doc, &comp, 0, q, &probes).unwrap());
        assert_ne!(names[0], names[1]);
        assert_ne!(names[2], names[1]);
        assert_ne!(names[0], names[2]);
    }

    #[test]
    fn a_file_saved_over_names_new_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        std::fs::write(&path, b"first").unwrap();
        let (doc, comp, item) = footage_comp();
        let mut doc = (*doc).clone();
        if let Some(ProjectItem::Footage(f)) = doc.items.first_mut() {
            f.media.absolute_path = path.to_string_lossy().into_owned();
        }
        let doc = std::sync::Arc::new(doc);
        let (q, probes) = (Quality::default(), probed(item));
        let before = frame_key(&doc, &comp, 0, q, &probes).unwrap();
        // Past the half second a stamp is believed for.
        std::thread::sleep(std::time::Duration::from_millis(600));
        std::fs::write(&path, b"second take").unwrap();
        assert_ne!(frame_key(&doc, &comp, 0, q, &probes).unwrap(), before);
    }

    #[test]
    fn a_picture_free_edit_keeps_the_frames_and_a_move_retires_them() {
        let (doc, comp, item) = footage_comp();
        let (q, probes) = (Quality::default(), probed(item));
        let before = frame_key(&doc, &comp, 0, q, &probes).unwrap();

        let mut renamed = comp.clone();
        renamed.layers[0].name = "a much better name".into();
        assert_eq!(
            frame_key(&doc, &renamed, 0, q, &probes).unwrap(),
            before,
            "renaming a layer cannot change the picture, so the frame survives"
        );

        let mut moved = comp.clone();
        moved.layers[0].transform.position_x = lumit_core::anim::Property::fixed(17.0);
        assert_ne!(
            frame_key(&doc, &moved, 0, q, &probes).unwrap(),
            before,
            "moving a layer does change the picture"
        );
    }

    #[test]
    fn the_fill_walk_covers_the_work_area_once_leaning_forward() {
        let order = fill_walk_order(5, 0, 12);
        assert_eq!(order.len(), 12, "every work-area frame appears");
        let mut sorted = order.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 12, "no frame appears twice");
        assert_eq!(order[0], 5, "the playhead's own frame comes first");
        let ahead = order.iter().take(5).filter(|f| **f > 5).count();
        assert!(ahead >= 3, "the walk leans forward, got {order:?}");
        assert_eq!(fill_walk_order(0, 0, 4), vec![0, 1, 2, 3]);
        assert_eq!(fill_walk_order(0, 0, 1), vec![0]);
        assert!(fill_walk_order(5, 0, 0).is_empty());
        assert!(fill_walk_order(0, 0, 0).is_empty());
        assert!(fill_walk_order(99, 0, 12).is_empty());
    }

    /// The work area defaults to the whole comp and is otherwise read in
    /// A paint stroke is part of the layer's picture, so it must retire the
    /// frames that were named before it existed.
    ///
    /// It did not. The key hashed a layer's masks but never its paint, so a
    /// brush drag changed no name, every cached frame stayed valid, and the
    /// stroke was invisible until something else in the comp moved — which is
    /// exactly the report: "after letting go the line you drew disappears and
    /// nothing makes it reappear".
    #[test]
    fn a_paint_stroke_retires_the_frames_it_changes() {
        use lumit_core::paint::{PaintMode, PaintStroke};
        let (doc, comp, item) = footage_comp();
        let (q, probes) = (Quality::default(), probed(item));
        let before = frame_key(&doc, &comp, 0, q, &probes).unwrap();

        let stroke = |width: f64| PaintStroke {
            id: Uuid::from_u128(7),
            name: "Brush 1".into(),
            points: vec![(1.0, 2.0), (30.0, 40.0)],
            pressures: Vec::new(),
            colour: lumit_core::model::LinearColour([1.0, 0.0, 0.0, 1.0]),
            width,
            hardness: 1.0,
            shape: lumit_core::paint::BrushShape::Round,
            opacity: 100.0,
            start: lumit_core::anim::Property::zero(),
            end: lumit_core::anim::Property::fixed(100.0),
            mode: PaintMode::Paint,
            blend: lumit_core::model::BlendMode::Normal,
            clone_offset: (0.0, 0.0),
            extra: serde_json::Map::new(),
        };

        let mut painted = comp.clone();
        painted.layers[0].paint = vec![stroke(12.0)];
        let with_paint = frame_key(&doc, &painted, 0, q, &probes).unwrap();
        assert_ne!(
            with_paint, before,
            "a stroke changes the picture, so it must change the frame's name"
        );

        let mut wider = comp.clone();
        wider.layers[0].paint = vec![stroke(24.0)];
        assert_ne!(
            frame_key(&doc, &wider, 0, q, &probes).unwrap(),
            with_paint,
            "a stroke's width is part of what it draws"
        );

        // A layer with no paint must hash exactly as it always did, so adding
        // this did not throw away every frame banked before it.
        let mut unpainted = comp.clone();
        unpainted.layers[0].paint = Vec::new();
        assert_eq!(
            frame_key(&doc, &unpainted, 0, q, &probes).unwrap(),
            before,
            "an unpainted layer keeps the name it had"
        );
    }
}
