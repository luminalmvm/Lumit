//! Working out what to decode before decoding it.
//!
//! # In plain terms
//!
//! Compositing a frame needs pixels, and pixels come from video files, which are
//! slow to read. So the pipeline never decodes speculatively: it first walks the
//! comp at the wanted moment and writes down exactly which layer needs which
//! frame of which file, at what width — the **decode plan** ([`CompJob`] per
//! layer). Nested comps are walked too (at their own mapped times), matte
//! sources and effect layer-inputs are included even though they are usually
//! hidden, and a temporal effect like echo asks for its neighbour frames here
//! rather than surprising the decoder later.
//!
//! Planning is pure and cheap — it opens no files and touches no GPU. That
//! matters twice over: the plan doubles as the honest statement of what a frame
//! depends on, and it can be re-run freely while a value is being dragged to
//! notice that *nothing about the decode changed*, so the already-decoded pixels
//! can be reused.
//!
//! [`Quality`] is the other half: how wide to decode. Full resolution is rarely
//! wanted for a preview, and a source decoded at viewport size is several times
//! cheaper than one decoded at 4K and thrown away.

use crate::decode::{CompJob, Cut};
use crate::overlap::under_incoming;
use crate::source::SourceProbes;
use lumit_core::group::retime::Moment;
use lumit_core::model::{Composition, Document, EffectInstance, LayerKind};
use media_source::media_source;
use moments::{moment_offset, rebuild_offsets};
use uuid::Uuid;
mod ahead;
pub(crate) mod cells;
mod collect;
pub(crate) mod comp_clips;
mod graph;
mod inputs;
use graph::{collect_placed_graph, nested_graph_jobs};
mod graph_time;
mod media_requirements;
mod media_source;
pub(crate) mod moments;
mod outside;
pub(crate) mod puppet_reference;
mod synthesis_key;

/// While the user is actively scrubbing or dragging, footage decodes at most
/// this wide so a frame comes back fast (the specified resolution reloads the
/// moment they stop). Chosen to keep even 4K sources instant to draft.
pub const DRAFT_MAX_WIDTH: u32 = 640;
const NEAR_ENOUGH: f32 = 1.25;

thread_local! {
    static DRAFT_SCALE: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn draft_scale() -> Option<f32> {
    DRAFT_SCALE.get()
}

thread_local! {
    static OUTPUT_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

pub(crate) fn output_scale() -> f32 {
    OUTPUT_SCALE.get()
}

#[must_use]
pub(crate) fn shown_at(scale: f32) -> impl Drop {
    struct Restore(f32, std::marker::PhantomData<std::rc::Rc<()>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OUTPUT_SCALE.set(self.0);
        }
    }
    let scale = if scale.is_finite() {
        scale.clamp(f32::EPSILON, 1.0)
    } else {
        1.0
    };
    Restore(OUTPUT_SCALE.replace(scale), std::marker::PhantomData)
}

#[must_use]
pub fn drag_preview(scale: f32) -> impl Drop {
    struct Restore(Option<f32>, std::marker::PhantomData<std::rc::Rc<()>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DRAFT_SCALE.set(self.0);
        }
    }
    let scale = if scale.is_finite() {
        scale.clamp(f32::EPSILON, 1.0)
    } else {
        1.0
    };
    Restore(DRAFT_SCALE.replace(Some(scale)), std::marker::PhantomData)
}

/// A decode width that also fits the largest picture. `target` is what the
/// quality policy asked for (`None` for native); the answer is the same
/// unless the source at that width would still be wider or taller than
/// [`lumit_core::largest_picture::side`], in which case it is the widest that
/// fits, aspect kept. Applied after the policy, and to the native path too, so
/// no footage is ever asked for at a size the card cannot hold: a 9 000-pixel
/// photograph uploaded at its own size is a validation error on every pass
/// that touches it, and the layer comes out blank. Shrunk to fit, it is a
/// picture.
#[must_use]
pub fn fit_texture(target: Option<u32>, natural_w: u32, natural_h: u32) -> Option<u32> {
    let most = lumit_core::largest_picture::side();
    let side = natural_w.max(natural_h);
    if side <= most {
        return target;
    }
    let widest = (u64::from(natural_w) * u64::from(most) / u64::from(side)) as u32;
    if target.is_none_or(|t| t > widest) {
        lumit_core::largest_picture::note_cut();
    }
    Some(target.map_or(widest, |t| t.min(widest)).max(16))
}

/// How coarsely to decode this preview — the quality axis of both the decode
/// plan and the frame-cache key. Keeping the two in one type is deliberate: if
/// they could disagree, a frame decoded at one width could be served from a
/// cache entry filed under another.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Quality {
    /// Scrub/drag draft: cap the decode width hard for instant feedback. Never
    /// raises the width the settings below ask for, only lowers it.
    pub draft: bool,
    pub auto_res: bool,
    pub display_scale: f32,
    /// Manual preview-resolution divisor: 1 = Full, 2 = Half, 3 = Third,
    /// 4 = Quarter (docs/01-GLOSSARY.md §5).
    pub divisor: u32,
    /// Decode footage at shown size (Settings → Performance): a plain 2D
    /// footage layer decodes no larger than the largest scale it is shown at
    /// ([`lumit_core::shown_size`]). Preview only; export never sets it.
    pub shown_size: bool,
}

impl Default for Quality {
    fn default() -> Self {
        Self {
            draft: false,
            auto_res: false,
            display_scale: 1.0,
            divisor: 1,
            shown_size: false,
        }
    }
}

impl Quality {
    /// The display scale as the cache sees it: rounded down to the same 1% step
    /// [`Self::tag`] keys by.
    ///
    /// **Both of them must use this, or footage stops being nameable.** The tag
    /// declares that two scales inside the same 1% are the same quality, and a
    /// solid obeys that, because the tag is all a solid's name folds in. Footage
    /// also folds in the width it is decoded at — and that came from the raw
    /// scale, so 0.4235 and 0.4240 decoded to 813 and 814 pixels and gave the
    /// same frame two different names.
    ///
    /// The cache bar is where that showed. It asks by a scale it has rounded to
    /// a thousandth, which is nearly never the exact float the render used, so
    /// the bar named every frame differently from the way it was banked and drew
    /// an empty stripe over a composition that was fully cached and playing. A
    /// composition of solids was unaffected, which is what made it look like a
    /// fault in footage.
    ///
    /// Rounding here rather than at each caller keeps the decode and the name in
    /// step by construction: the width in the name is the width the pixels were
    /// decoded at, whoever asked. It also stops a window resize from re-decoding
    /// for a scale change too small to see.
    ///
    /// The scale is taken to the nearest thousandth **first**, because that is
    /// the form the cache bar asks in (`scale_q`, docs/06 §5.6) while a scrub
    /// asks with the raw float. Flooring the raw float straight to a 1% step
    /// put about one scale in twenty on a different step from its own
    /// thousandth — 0.4296 floors to 42%, its thousandth 0.430 to 43% — so the
    /// bar named those frames differently from the way they were banked and
    /// drew them empty. Integer arithmetic throughout, so naming a scale and
    /// naming its thousandth give the same answer by construction.
    #[must_use]
    pub fn keyed_scale(self) -> f32 {
        let thousandths = (self.display_scale.clamp(0.05, 1.0) * 1000.0).round() as u32;
        (thousandths / 10) as f32 / 100.0
    }

    /// One decode-width policy for requests AND cache keys — if these ever
    /// disagreed, a cached frame could present at the wrong resolution. `None`
    /// means "decode at native width".
    #[must_use]
    pub fn target_width(self, natural_w: u32) -> Option<u32> {
        let specified = if self.auto_res {
            let w = (natural_w as f32 * self.keyed_scale()).round() as u32;
            (w < natural_w).then_some(w.max(16))
        } else {
            (self.divisor > 1).then(|| natural_w / self.divisor)
        };
        if self.draft {
            let w = specified.unwrap_or(natural_w).min(DRAFT_MAX_WIDTH);
            return (w < natural_w).then_some(w.max(16));
        }
        specified
    }

    /// [`Self::target_width`] for a layer shown at `shown` of its own size
    /// ([`lumit_core::shown_size::ShownSize::scale`]). The plan and the frame's
    /// name both come here, so the width in the name is the width decoded.
    #[must_use]
    pub fn target_width_shown(self, natural_w: u32, shown: Option<f32>) -> Option<u32> {
        let base = self.target_width(natural_w);
        if let Some(larger) = shown.filter(|&s| s > NEAR_ENOUGH && !self.draft) {
            let parts = (natural_w as f32 / (base? as f32 * larger)) as u32;
            return (parts > 1).then(|| natural_w / parts);
        }
        let Some(shown) = shown.filter(|_| self.shown_size) else {
            return base;
        };
        let from = base.unwrap_or(natural_w);
        let w = ((from as f32 * shown).ceil() as u32).max(16);
        if w >= natural_w {
            return base;
        }
        Some(w.min(from))
    }

    /// The number the frame-cache key folds in, so each resolution tier keys
    /// separately (docs/06 §5.2 quality axis). Auto folds the live zoom in the
    /// same way, at 1% granularity.
    #[must_use]
    pub fn tag(self) -> u32 {
        if self.auto_res {
            1000 + (self.keyed_scale() * 100.0).round() as u32
        } else {
            self.divisor
        }
    }
}

/// The nested-frame question a plan asks ([`PlanContext::held`]):
/// "is this comp's frame at this layer time already a finished texture?"
///
/// The instance is a placed node graph's own Input values
/// (docs/impl/node-graph-comp.md §5.3), which are part of the frame's name, so
/// what the builder names and what the planner skips agree. `None` everywhere
/// else, which is every layer over a layer comp.
///
/// The document is the one the comp is read from, which for a copy of a
/// graphics template is the one its values make.
pub type HeldNested<'a> = &'a dyn Fn(
    &std::sync::Arc<Document>,
    &Composition,
    f64,
    Option<&lumit_core::model::EffectInstance>,
    &[f32],
) -> bool;

#[derive(Default)]
pub(crate) struct PlannedShaders {
    sources: std::cell::Cell<[Option<&'static str>; 2]>,
    pub(crate) shapes: std::cell::RefCell<Vec<crate::build::kept_raster::ShapeArt<'static>>>,
}

impl PlannedShaders {
    pub(crate) fn get(&self) -> [Option<&'static str>; 2] {
        self.sources.get()
    }

    pub(crate) fn set(&self, sources: [Option<&'static str>; 2]) {
        self.sources.set(sources);
    }

    pub(crate) fn add_effects(&self, effects: &[EffectInstance]) {
        use lumit_core::fx::effects::custom_shader;
        let mut sources = self.get();
        for e in effects {
            if sources[1].is_some() {
                break;
            }
            if !e.enabled
                || e.effect.match_name != "custom_shader"
                || custom_shader::graph_of(e).is_some()
            {
                continue;
            }
            if let Some(program) = custom_shader::program_of(e) {
                let source = program.assembled.as_str();
                if sources[0] != Some(source) {
                    sources[usize::from(sources[0].is_some())] = Some(source);
                    self.set(sources);
                }
            }
        }
    }

    pub(crate) fn add_shape(
        &self,
        doc: &std::sync::Arc<Document>,
        (comp, layer, contents): (
            &Composition,
            &lumit_core::model::Layer,
            &[lumit_core::shape::modifier::ShapeEntry],
        ),
        t: f64,
        seen: (
            &crate::build::raster_scale::Seen,
            &crate::build::region::Readers,
        ),
    ) {
        let art = crate::build::kept_raster::planned_shape(doc, (comp, layer), contents, t, seen);
        self.shapes.borrow_mut().extend(art);
    }
}

pub struct PlanContext<'a> {
    pub(crate) shaders: Option<&'a PlannedShaders>,
    pub doc: &'a Document,
    /// `doc` as the renderer shares it, when it does. A copy of a graphics
    /// template is planned in the document its values make, and making one
    /// starts from this. `None` plans every copy as the template itself.
    pub shared: Option<&'a std::sync::Arc<Document>>,
    pub quality: Quality,
    pub probes: &'a dyn SourceProbes,
    /// Answers "is this nested comp's frame, at this layer time, already held
    /// as a finished texture?". When it is, the planner asks for none
    /// of that comp's decodes: the realiser will serve the texture and never
    /// look at the pixels. This is the one place planning knows a cache exists
    /// — the module header's "pure and cheap" is kept by making it a question
    /// the caller answers, and the coupling is worth it because without it a
    /// held Precomp still cost every source decode inside it, which is most of
    /// what rendering a Precomp costs. The answerer must *hold* what it says
    /// yes to until the frame is realised (`FxCache::pin_nested`), or a yes
    /// here becomes a nested comp realised from no pixels.
    pub held: Option<HeldNested<'a>>,
    pub(crate) seen_through: Option<crate::build::raster_scale::Seen>,
    pub(crate) magnified: f32,
    pub(crate) chain: &'a [f32],
    media: &'a media_requirements::MediaRequirements<'a>,
    pub(crate) between: &'a [f64],
    pub(crate) ahead: &'a [Moment],
    pub(crate) filed: Option<f64>,
    pub inputs: Option<&'a dyn Fn(f64) -> Vec<(String, lumit_core::model::EffectValue)>>,
    pub(crate) strips: u8,
}

fn moment_filed(at: &lumit_core::group::retime::Moment, t: f64, comp_dt: f64) -> f64 {
    match at.on {
        None => moment_offset(at.time, t, comp_dt),
        Some(on) => on.tag + moment_offset(at.time, on.frame, comp_dt),
    }
}

/// Recursively collect the decode jobs comp `comp` needs at comp time `t`
/// (docs/06-RENDER-PIPELINE.md: Precomp evaluation). Cycle-guarded through
/// `visited`, which must already contain `comp.id`.
///
/// The context's `probes` answers what each footage item is; an unprobed item
/// contributes no job at all and is retried once its probe lands.
///
/// `spliced` says this comp is being spliced into its parent by a collapsed
/// Precomp layer, where the occlusion cull does not apply — the same
/// flag the draw builder takes, so the two skip exactly the same layers.
///
/// `moments` are the other times of this comp a temporal effect further up
/// builds it again at ([`rebuild_offsets`]), so its footage is fetched at
/// those too. Empty for every comp nothing temporal looks into.
pub fn collect_comp_jobs(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    t: f64,
    moments: &[f64],
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
    spliced: bool,
) {
    if crate::cancel::requested() {
        return;
    }
    if let Some(graph) = &comp.graph {
        collect_placed_graph(ctx, (comp, graph), t, moments, jobs, visited);
        return;
    }
    let ctx = &PlanContext { strips: 0, ..*ctx };
    collect::walk(ctx, comp, t, moments, jobs, visited, spliced);
}

#[must_use]
pub fn plan_comp_frame(
    doc: &Document,
    comp: &Composition,
    t: f64,
    quality: Quality,
    probes: &dyn SourceProbes,
) -> Vec<CompJob> {
    planned(doc, None, comp, t, quality, probes, None, None)
}

/// [`plan_comp_frame`] for the document as the renderer shares it, with the
/// nested-frame answerer ([`PlanContext::held`]). What a frame is planned by,
/// so a copy of a graphics template is planned under its own values.
#[must_use]
pub fn plan_comp_frame_held(
    doc: &std::sync::Arc<Document>,
    comp: &Composition,
    t: f64,
    quality: Quality,
    probes: &dyn SourceProbes,
    held: Option<HeldNested<'_>>,
) -> Vec<CompJob> {
    planned(doc, Some(doc), comp, t, quality, probes, held, None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn planned(
    doc: &Document,
    shared: Option<&std::sync::Arc<Document>>,
    comp: &Composition,
    t: f64,
    quality: Quality,
    probes: &dyn SourceProbes,
    held: Option<HeldNested<'_>>,
    shaders: Option<&PlannedShaders>,
) -> Vec<CompJob> {
    let media = media_requirements::MediaRequirements::new(doc, shaders.is_some());
    let ctx = PlanContext {
        shaders,
        doc,
        shared,
        quality,
        probes,
        held,
        seen_through: None,
        magnified: 1.0,
        chain: &[],
        media: &media,
        between: &[],
        ahead: &[],
        filed: None,
        inputs: None,
        strips: 0,
    };
    let mut jobs = Vec::new();
    let mut visited = vec![comp.id];
    collect_comp_jobs(&ctx, comp, t, &[], &mut jobs, &mut visited, false);
    crate::placed::merged(jobs)
}

/// Whether two decode plans ask for exactly the same pixels — the test a live
/// value drag runs to decide it can re-composite from the frame it already has
/// instead of decoding again.
///
/// Only the identity of the wanted pixels is compared (which layer, which item,
/// which source frame, at what width, with which neighbours and blend partner),
/// never the placement or effects — those are precisely what the drag is
/// changing, and re-running them is the cheap half.
#[must_use]
pub fn same_decode(a: &[CompJob], b: &[CompJob]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.layer == y.layer
                && x.needs_host == y.needs_host
                && x.at.to_bits() == y.at.to_bits()
                && x.item == y.item
                && x.source == y.source
                && x.source_frame == y.source_frame
                && x.target_width == y.target_width
                && x.slate == y.slate
                && x.blend == y.blend
                && x.flow == y.flow
                && x.temporal == y.temporal
                && x.flow_neighbours == y.flow_neighbours
                && x.share.to_bits() == y.share.to_bits()
                && x.channels == y.channels
                && x.shutter == y.shutter
                && x.shutter_flow == y.shutter_flow
                && x.cuts
                    .iter()
                    .map(Cut::name)
                    .eq(y.cuts.iter().map(Cut::name))
        })
}

impl Cut {
    /// What this asks for, as numbers that compare and hash: which kind, the
    /// offset or the gain, and the other clip's own content name.
    pub(crate) fn name(&self) -> (u8, u64, Option<u128>) {
        match self {
            Cut::Neighbour(o, job) => (0, f64::from(*o).to_bits(), Some(job.decode_key())),
            Cut::Moment(o, job) => (1, o.to_bits(), job.as_ref().map(CompJob::decode_key)),
            Cut::Under(gain, job) => (2, gain.to_bits(), job.as_ref().map(CompJob::decode_key)),
        }
    }
}

impl CompJob {
    /// The content name of the picture this job decodes and of the neighbours
    /// and motion read beside it. Which row asked is left out, and so are the
    /// other moments ([`Self::moment`] names each), so a frame has one name
    /// whether it is the one shown or a rebuild's.
    #[must_use]
    pub fn source_key(&self) -> u128 {
        self.named(false)
    }

    /// [`Self::source_key`] with every moment, so it covers what
    /// [`same_decode`] compares.
    fn decode_key(&self) -> u128 {
        self.named(true)
    }

    pub(crate) fn moment(&self, s: &crate::decode::ShutterSample) -> Self {
        Self {
            layer: self.layer,
            at: self.at,
            item: self.item,
            source: self.source.clone(),
            source_frame: s.source_frame,
            needs_host: self.needs_host,
            target_width: self.target_width,
            natural_w: self.natural_w,
            natural_h: self.natural_h,
            blend: s.blend,
            flow: self.shutter_flow.clone().filter(|_| s.blend.is_some()),
            temporal: Vec::new(),
            flow_neighbours: Vec::new(),
            share: 1.0,
            slate: false,
            channels: self.channels.clone(),
            shutter: Vec::new(),
            shutter_flow: None,
            cuts: Vec::new(),
        }
    }

    fn named(&self, moments: bool) -> u128 {
        let mut h = blake3::Hasher::new();
        h.update(b"decode/1/");
        h.update(self.item.as_bytes());
        h.update(self.source.path.to_string_lossy().as_bytes());
        // A run of stills read at a different rate is a different picture at
        // the same frame number, so the rate is part of the name.
        let (num, den) = self.source.sequence_fps.unwrap_or((0, 0));
        h.update(&num.to_le_bytes());
        h.update(&den.to_le_bytes());
        // And so is a file read another way. Left out while it is read as it
        // is, so every name from before interpretation existed still stands.
        if !self.source.interpret.is_plain() {
            h.update(format!("{:?}", self.source.interpret).as_bytes());
        }
        if let Some(pass) = &self.source.render_pass {
            h.update(b"pass/");
            h.update(pass.as_bytes());
        }
        if let Some(layer) = self.source.source_layer {
            h.update(format!("layer/{layer:?}").as_bytes());
        }
        if let Some((len, at)) = self.source.stamp {
            h.update(b"stamp/");
            h.update(&len.to_le_bytes());
            let at = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            h.update(&at.as_nanos().to_le_bytes());
        }
        h.update(&self.source_frame.to_le_bytes());
        h.update(&self.target_width.unwrap_or(u32::MAX).to_le_bytes());
        h.update(&[u8::from(self.slate)]);
        if let Some((ceil, weight)) = self.blend {
            h.update(&ceil.to_le_bytes());
            h.update(&weight.to_le_bytes());
        }
        if let Some(flow) = &self.flow {
            h.update(b"flow/");
            h.update(&bincode::serialize(flow).unwrap_or_default());
            synthesis_key::feed_synthesis(&mut h, flow);
        }
        for (offset, frame) in &self.temporal {
            h.update(&offset.to_le_bytes());
            h.update(&frame.to_le_bytes());
        }
        // `i32::MIN` is not a reachable offset, so "no flow consumer" cannot
        // collide with a real one — and a stack with a single consumer keeps
        // exactly the name it had before this became a list.
        if self.flow_neighbours.is_empty() {
            h.update(&i32::MIN.to_le_bytes());
        }
        for (offset, want) in &self.flow_neighbours {
            h.update(&offset.to_le_bytes());
            h.update(want.name_tag());
        }
        if self.share != 1.0 {
            h.update(b"share/");
            h.update(&self.share.to_le_bytes());
        }
        // The extracted channels name the pixels as surely as the frame number
        // does: the same file at the same frame is a different picture read as
        // `Z` than read as RGB, and without this the cache would hand back
        // whichever was asked for first.
        if let Some(slots) = &self.channels {
            h.update(b"channels/");
            for slot in slots {
                h.update(slot.as_deref().unwrap_or("").as_bytes());
                h.update(&[0]);
            }
        }
        for s in self.shutter.iter().filter(|_| moments) {
            h.update(b"shutter/");
            h.update(&s.offset.to_le_bytes());
            h.update(&s.source_frame.to_le_bytes());
            if let Some((ceil, weight)) = s.blend {
                h.update(&ceil.to_le_bytes());
                h.update(&weight.to_le_bytes());
            }
        }
        if let Some(flow) = self.shutter_flow.as_ref().filter(|_| moments) {
            h.update(b"shutter-flow/");
            h.update(&bincode::serialize(flow).unwrap_or_default());
            synthesis_key::feed_synthesis(&mut h, flow);
        }
        // Another clip's frame is content too, and so is a gap.
        let shown = |cut: &&Cut| moments || !matches!(cut, Cut::Moment(..));
        for (kind, offset, clip) in self.cuts.iter().filter(shown).map(Cut::name) {
            h.update(b"cut/");
            h.update(&[kind, u8::from(clip.is_some())]);
            h.update(&offset.to_le_bytes());
            h.update(&clip.unwrap_or(0).to_le_bytes());
        }
        let mut k = [0u8; 16];
        k.copy_from_slice(&h.finalize().as_bytes()[..16]);
        u128::from_le_bytes(k)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod ahead_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod held_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
