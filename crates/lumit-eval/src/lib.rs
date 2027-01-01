//! The seed of **Nova**'s evaluator: pure content-hash frame keys
//! per docs/06-RENDER-PIPELINE.md §5.2.
//!
//! In plain terms: before rendering a frame, Lumit writes down everything
//! that could possibly change its pixels — sizes, evaluated property values,
//! source frames, masks, the camera — and hashes it into one 128-bit number.
//! Two frames with the same number are the same picture, so the second one
//! comes from the cache instead of rendering again. Nothing else invalidates
//! the cache: an edit changes values, values change hashes, and stale entries
//! simply stop being looked up (the After Effects Global Performance Cache
//! lesson, taken whole).
//!
//! The normative rules from the spec, enforced here and locked by tests:
//! - **No instance identity, no timeline position** in any key: layer/comp
//!   ids never feed the hash, in/out points only gate which layers appear,
//!   and `start_offset` matters only through the evaluated local time. Two
//!   identical comps hash identically; a time-shifted static layer keeps its
//!   keys.
//! - **Evaluated values, not keyframe data**: a property animated elsewhere
//!   but constant here hashes the same across the constant span.
//! - **Algorithm version** (`ALGO_VERSION`) is bumped when rendering output changes.

use std::sync::Arc;

use lumit_core::{
    expression::ExpressionContext,
    fx::effects::depth_points::stamp as points_stamp,
    model::{CameraPose, Composition, Document, LayerKind, MatteChannel},
};
use uuid::Uuid;

use algo::ALGO_VERSION;

mod effect_key;
use effect_key::feed_effect_stack;
mod layer_key;
use layer_key::{feed_layer_clocked, feed_points_rows_at};
mod layer;
use layer::{feed_layer, feed_parents};
mod source_key;
use source_key::{
    feed_depth, feed_graph_analyses, feed_interp, feed_placement, feed_planes, feed_roto,
    feed_solid, feed_source, wants_flow,
};
pub mod algo;
mod blend_tag;
mod edge_key;
pub mod epoch;
mod file_stamp;
mod graph_host_key;
mod graph_time_key;
mod kept_text;
pub mod key_memo;
mod lights;
mod material;
pub mod matte;
mod model;
pub mod moments;
mod motion_blur;
mod moved_key;
mod orient;
mod overlap_key;
mod paint_key;
pub mod pool;
mod projection;
mod puppet_key;
mod quality;
pub mod schedule;

/// A 128-bit content hash addressing one rendered comp frame (docs/06 §5.2:
/// collisions are treated as impossible; no structural comparison at lookup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameKey(pub u128);

/// The quality axis of the key: the same frame at half preview resolution is
/// a different cache entry (docs/06 §6: each tier's caches are first-class).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quality {
    /// Preview resolution divisor (1 = Full, 2 = Half, …).
    pub divisor: u32,
}

/// Supplies the content identity of footage pixels: which source, and which
/// source frame, a Footage layer shows at layer time `lt`. The evaluator
/// depends on media through this trait (docs/05-ARCHITECTURE.md: trait
/// objects defined in lumit-eval itself), so the crate stays engine-pure.
pub trait SourceStamper {
    /// (source identity, source frame index), or None while the media is
    /// still unprobed — an unknown source makes the whole frame unkeyable.
    ///
    /// `native` asks for the source at its own width regardless of the preview
    /// quality tier: a layer whose flow engages decodes natively,
    /// because full-resolution flow cannot be measured on a shrunk decode. The
    /// identity this returns embeds the decode width, and **the width in the
    /// name must be the width the pixels were decoded at** — the plan and this
    /// stamp deciding separately is precisely the class of bug the `keyed_scale`
    /// note in `lumit-render`'s Quality documents, so both ask this question the
    /// same way.
    fn stamp(&self, item: Uuid, lt: f64, native: bool) -> Option<(String, u64)>;

    /// [`Self::stamp`] for a footage layer's own picture, which may decode
    /// smaller than the preview tier when the layer is shown smaller
    /// (`lumit_core::shown_size`). A stamper that never decodes at shown
    /// size names it as [`Self::stamp`] does.
    fn stamp_layer(
        &self,
        item: Uuid,
        lt: f64,
        native: bool,
        _layer: &lumit_core::model::Layer,
    ) -> Option<(String, u64)> {
        self.stamp(item, lt, native)
    }

    /// The source's own frame rate, when known.
    ///
    /// Only the flow engagement gate needs this: flow that cannot help
    /// renders as plain Nearest, and a key that did not know that would hash
    /// the sub-frame position of a frame which is bit-identical to its
    /// neighbours — re-rendering, on a fast section of a ramp, frames it
    /// already has. The default answers `None`, which keys flow as engaged: the
    /// safe direction, since over-keying costs a cache miss and under-keying
    /// shows a stale picture.
    fn source_fps(&self, _item: Uuid) -> Option<f64> {
        None
    }

    /// The camera `comp` actually renders with at comp time `t`.
    ///
    /// A frame drawn through a solve-linked Camera layer is drawn with a
    /// pose the *document does not contain* — it is derived from a camera solve
    /// held outside this crate — so a key made from the stored properties would
    /// name two different pictures the same, and the first one banked would be
    /// served for the second. Asking the stamper is how the derived pose reaches
    /// the key without `lumit-eval` learning what a camera solve is.
    ///
    /// The default answers what the document holds, which is what every camera
    /// with no link resolves to anyway.
    fn camera(&self, _doc: &Arc<Document>, comp: &Composition, t: f64) -> Option<CameraPose> {
        comp.camera_pose(t)
    }

    /// The camera solves a solved camera is placed by, when it is a parent.
    /// Asked for the reason [`Self::camera`] is: a layer parented to a solved
    /// camera moves with a solve the document doesn't hold. The default has
    /// none, which places such a camera by its own values.
    fn solves(&self) -> Option<&dyn lumit_core::track::CameraSolveStore> {
        None
    }

    /// A fingerprint of what `comp`'s **mix** sounds like
    /// (docs/impl/audio-nodes.md §3).
    ///
    /// A Volume is a mixer control and moves no pixel, so nothing in this walk
    /// hashes one. An Audio level driver left on *This comp* turns the mix into
    /// pixels all the same, and without this term pulling a fader would hand
    /// back the frame drawn before the pull, for ever. Asked of the host for
    /// the reason the camera pose is: the mix is the render's own job list, and
    /// this crate does not know what a decoder is.
    ///
    /// The default answers `None`, which folds nothing: a host with no mixer
    /// keys such a frame exactly as it did before this existed.
    fn mix_fingerprint(&self, _doc: &Arc<Document>, _comp: &Composition) -> Option<u64> {
        None
    }

    fn heard_fingerprint(
        &self,
        _: &Arc<Document>,
        _: &Composition,
        _: Option<Uuid>,
    ) -> Option<u64> {
        None
    }

    /// What the installed frame-synthesis model is, for a layer whose Flow
    /// engine names one (docs/impl/addons.md §6.3, §7).
    ///
    /// A frame painted by a model is painted with something the document does
    /// not contain, so the document alone cannot name it: two machines with
    /// two different packs, or one machine before and after an update, make
    /// different pictures out of the same project. The host answers with the
    /// pack's identity and this crate folds it in without ever learning what a
    /// pack is.
    ///
    /// The default answers `None`, which is also what a host with nothing
    /// installed answers: the layer previews with the built-in engine, and the
    /// key says exactly that.
    fn synthesis_identity(&self) -> Option<[u8; 32]> {
        None
    }

    /// What a planes-tier `task` is read by on this machine, and what the
    /// effect instance `instance` has been analysed to (docs/impl/addons.md
    /// §6.1, §7).
    ///
    /// The synthesis pack's reason, one tier along: which pack read the frames
    /// is a fact about the machine and not about the document, so the document
    /// alone cannot name a picture drawn through a plane. An analysis landing
    /// is the same kind of fact, and it changes the picture without touching a
    /// row of the document, so the host folds that in here as well. The host
    /// answers and this crate folds it in without ever learning what a pack is.
    ///
    /// The default answers `None`, for a host that has no such tier at all.
    fn planes_identity(
        &self,
        _task: lumit_core::planes::PlaneTask,
        _instance: Uuid,
    ) -> Option<[u8; 32]> {
        None
    }

    /// What a Roto brush's run holds at `frame` on this machine, and where
    /// `segments` says its seed row asks for a segmentation model, which pack
    /// read the base frame (docs/impl/addons.md §6.2, §7).
    ///
    /// The planes tier's reason again, one tier along. A propagation landing
    /// changes the picture without touching a row of the document, so without
    /// the run every frame banked before it would be served with no matte. The
    /// pack is a fact about the machine, so replacing it would otherwise leave
    /// every frame banked with the old matte in it named as before.
    ///
    /// The default answers `None`, for a host with no such tier at all.
    fn roto_identity(&self, _instance: Uuid, _frame: i64, _segments: bool) -> Option<[u8; 32]> {
        None
    }

    /// What a library font family is drawn from, so a Text layer drawn before
    /// the font arrived is never served after it. `None` folds nothing.
    fn font_identity(&self, _family: &str, _face: &str) -> Option<[u8; 32]> {
        None
    }

    fn emoji_identity(&self, _family: &str) -> Option<[u8; 32]> {
        None
    }

    /// Where a file a row names is read from when it isn't at the path the
    /// document holds, such as a LUT in the user's library.
    fn file_on_this_machine(&self, _path: &str) -> Option<String> {
        None
    }
}

/// The content-hash key for `comp` rendered at time `t` — or None when some
/// footage is not yet identifiable (no probe), in which case the frame is
/// rendered live and simply not cached.
pub fn comp_frame_key(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
) -> Option<FrameKey> {
    // Takes the document as an `&Arc` because an expression context needs an
    // owned handle on it: the caller's Arc is shared, so naming a frame clones
    // a pointer, never the project. (A deep clone here once cost hundreds of
    // MB per cache-bar refinement turn on a large project.)
    comp_key_visited(doc, comp, t, quality, stamper, &mut vec![comp.id])
}

/// The content name of **one effect instance** placed on `comp` at time `lt`
/// (docs/impl/node-graph-comp.md §5.3): the bytes an effect stack of exactly
/// that instance folds, with no layer of its own, as a group header's stack
/// does.
///
/// What a placed node graph's Input values are named by, so the renderer can
/// fold them into the nested comp's own name without learning how a stack is
/// hashed. `None` for the reason [`comp_frame_key`] answers `None`: something
/// the instance names is not yet identifiable, so the frame cannot be banked.
#[must_use]
pub fn instance_key(
    doc: &Arc<Document>,
    comp: &Composition,
    inst: &lumit_core::model::EffectInstance,
    lt: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
) -> Option<u128> {
    let mut h = blake3::Hasher::new();
    h.update(b"instance/");
    feed_effect_stack(
        &mut h,
        true,
        std::slice::from_ref(inst),
        None,
        comp,
        doc,
        lt,
        lt,
        quality,
        stamper,
        // `comp` is already on the chain: the instance is bound to the very
        // comp being named, and that comp's own key is folded beside this one.
        &mut vec![comp.id],
        true,
    )?;
    let on = ((comp, None), inst);
    let visited = &mut vec![comp.id];
    graph_time_key::feed_placed(&mut h, doc, comp, on, (lt, lt), quality, stamper, visited)?;
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    Some(u128::from_le_bytes(k))
}

/// [`comp_frame_key`] with the ancestor chain threaded through, so a nested
/// comp's own key is made with a fresh hasher — the name it has on its
/// own, the one `lumit-render` files its finished texture under — while a comp
/// that contains itself still stops at the cycle. For an acyclic project the
/// key this makes for a nested comp is exactly `comp_frame_key` of that comp
/// at that time, which is what lets the builder and the planner name a
/// Precomp layer's frame without walking the parent at all.
fn comp_key_visited(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<FrameKey> {
    let tag = moments::memo_tag(quality, visited);
    let depth = lumit_core::nesting::depth(visited);
    key_memo::memoised(doc, comp, t, tag, depth, || {
        graph_time_key::under(graph_time_key::Seen::Own, || {
            comp_key_viewed(
                doc,
                comp,
                t,
                lumit_core::comp_graph::GraphView::DEFAULTS,
                quality,
                stamper,
                visited,
            )
        })
    })
}

/// [`comp_key_visited`] for a comp somebody is **looking at through a host**
/// (docs/impl/node-graph-comp.md §5.3, §5.11): a node graph applied as an
/// effect or nested as a box, whose picture Inputs arrive on sockets. Every
/// other caller looks at the comp on its own, which is `GraphView::DEFAULTS`
/// and the bytes every key ever made already carries.
#[allow(clippy::too_many_arguments)]
fn comp_key_viewed(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    view: lumit_core::comp_graph::GraphView<'_>,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<FrameKey> {
    let mut h = blake3::Hasher::new();
    feed_comp(&mut h, doc, comp, t, view, quality, stamper, visited)?;
    let bytes = h.finalize();
    let mut k = [0u8; 16];
    k.copy_from_slice(&bytes.as_bytes()[..16]);
    Some(FrameKey(u128::from_le_bytes(k)))
}

#[allow(clippy::too_many_arguments)]
fn feed_comp(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    // How the comp is being looked at; read only by the node graph fork
    // below, since a layer comp has no Inputs to hand values to.
    view: lumit_core::comp_graph::GraphView<'_>,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let _on = lumit_core::expression::OnLayer::at(lumit_core::model::comp_context(doc, comp, t), t);
    let comp = &*lumit_core::expression::content::settled(doc, comp, t);
    h.update(b"comp/");
    feed_drawn(h, comp);
    h.update(&ALGO_VERSION.to_le_bytes());
    h.update(&comp.width.to_le_bytes());
    h.update(&comp.height.to_le_bytes());
    h.update(&quality.divisor.to_le_bytes());
    // The project's anti-aliasing count. It changes the pixels of every
    // comp, so it belongs in the name of every frame: without it a frame banked
    // before the setting moved would be handed back after it, and the picture
    // would silently disagree with the setting.
    h.update(
        &doc.anti_aliasing
            .samples_for(comp.width, comp.height)
            .to_le_bytes(),
    );
    if doc.colour_mixing != lumit_core::oklab::OKLAB {
        h.update(b"mixing");
        h.update(&doc.colour_mixing.to_le_bytes());
    }
    // How far a graph box keeps its picture. Only when moved off the
    // default, so every frame name from before it existed still holds.
    if !doc.graph_room.is_default() {
        h.update(b"room");
        h.update(&doc.graph_room.frames().to_le_bytes());
    }
    // The largest picture, which is the machine's and not the project's, but
    // changes the pixels of anything it cuts all the same.
    let side = lumit_core::largest_picture::side();
    if side != lumit_core::largest_picture::DEFAULT_SIDE {
        h.update(b"side");
        h.update(&side.to_le_bytes());
    }
    for c in comp.background.0 {
        h.update(&c.to_le_bytes());
    }
    feed_camera(h, doc, comp, t, stamper);
    // Comp-wide motion blur (docs/06 §4): the shutter shape is content
    // for every layer that blurs. Hashed only when the master is on AND at least
    // one layer actually has its motion-blur switch set — so toggling the master
    // (or nudging the shutter) in a comp where nothing blurs changes no pixels
    // and retires no cached frames.
    if comp.motion_blur.enabled && comp.layers.iter().any(|l| l.switches.motion_blur) {
        h.update(b"mblur/");
        feed_f64(h, comp.motion_blur.shutter_angle);
        feed_f64(h, comp.motion_blur.shutter_phase);
        h.update(&comp.motion_blur.samples.to_le_bytes());
        h.update(&comp.motion_blur.limit.to_le_bytes());
    }
    lights::feed_lights(h, doc, comp, t, quality, stamper, visited)?;
    lights::feed_shadow_sides(h, doc, comp, t);
    // **A node graph composition** (docs/impl/node-graph-comp.md §2.5). The
    // walk forks here, so every byte a layer comp feeds is unchanged and no
    // key ever made moves: a comp with no graph never reaches this line, and a
    // comp with one has no layers, no groups and no lights to feed.
    if let Some(graph) = &comp.graph {
        feed_comp_graph(h, doc, comp, graph, t, view, quality, stamper, visited)?;
        return Some(());
    }
    // Draw order is content: iterate the stack as rendered. Layers outside
    // their span, hidden, or muted by someone else's solo contribute
    // nothing — presence is gated, never hashed, so trimming a bar without
    // crossing `t` changes no key, and soloing the only contributing layer
    // (same picture) keeps its cached frames valid.
    let guided = (comp.layers.iter()).any(|l| l.switches.guide && l.switches.visible);
    let any_solo = lumit_core::model::any_picture_solo(comp) && !guided;
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    for layer in &comp.layers {
        // An Audio layer is sound and nothing else, so it is skipped
        // BEFORE the switch gate above rather than after it. That order is the
        // whole point: a layer tested for `visible` first would change this key
        // by being hidden or shown, and muting a music track would retire every
        // rendered frame of the comp. Skipped ahead of the gate, none of its
        // switches can reach the picture's name at all.
        if layer.audio_only {
            continue;
        }
        let in_span = clocks.in_span(layer, t);
        // `out_unwired` sits with the visibility switch on purpose: a
        // layer whose Layer out is unplugged draws nothing, so like a hidden one
        // it is fed to this key not at all - which is what makes unplugging it
        // retire the frames it used to be in.
        if !layer.switches.visible
            || layer.graph.out_unwired
            || !in_span
            || (any_solo && !layer.switches.solo)
        {
            continue;
        }
        if matches!(layer.kind, LayerKind::Camera { .. }) {
            continue; // folded in through camera_pose above
        }
        if guided {
            h.update(&[layer.switches.guide.into(), layer.switches.solo.into()]);
        }
        let lt = clocks.local_time(layer, t);
        // As the build draws it: a Sequence layer wearing its clip's effects
        // and blend mode, so a change to either retires the frame.
        let worn = lumit_core::sequence::transition::read_at(doc, layer, lt);
        moments::feed_own_moments(h, doc, comp, layer, t, quality, stamper, visited)?;
        let layer = worn.as_ref().unwrap_or(layer);
        feed_layer_clocked(
            h, doc, comp, layer, t, lt, quality, stamper, visited, &clocks,
        )?;
    }
    // **Live group headers** (docs/impl/group-effects.md §4). A group
    // whose header stack has an enabled instance and whose drawn run is
    // non-empty renders as one wrapped unit, so the key must carry (a) which
    // members the effects reach — a member drifting out of the run changes
    // which pixels the stack sees, so it must retire cached frames — and (b)
    // the stack itself, fed exactly as a layer's effects feed (resolved
    // values at comp time, live instances only). A group that is not live
    // feeds nothing, so every key ever made holds bit-for-bit.
    for (span, g) in lumit_core::group::order::GroupOrder::live_spans(comp) {
        h.update(b"group-fx/");
        if g.pass_through {
            h.update(b"pass-through/");
        }
        // The run feeds by stack POSITION, never by id — identity never feeds
        // a key (a duplicated comp shares its original's cache). The span's
        // start and length say exactly which of the drawn rows the header's
        // stack reaches, and they move the moment a member drifts out of the
        // run or back in.
        h.update(&(span.start as u32).to_le_bytes());
        h.update(&((span.end - span.start) as u32).to_le_bytes());
        feed_effect_stack(
            h, true, &g.effects, None, comp, doc, t, t, quality, stamper, visited, true,
        )?;
    }
    Some(())
}

pub(crate) fn feed_drawn(h: &mut blake3::Hasher, comp: &Composition) {
    if let Some(rate) = comp.motion_blur.drawn {
        h.update(b"drawn/");
        h.update(&rate.num().to_le_bytes());
        h.update(&rate.den().to_le_bytes());
    }
}

pub(crate) fn feed_camera(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    stamper: &dyn SourceStamper,
) {
    match stamper.camera(doc, comp, t) {
        Some(pose) => {
            h.update(b"cam");
            for v in [
                pose.zoom,
                pose.position.0,
                pose.position.1,
                pose.position.2,
                pose.rotation_deg.0,
                pose.rotation_deg.1,
                pose.rotation_deg.2,
                // Scene depth's scale: a lens effect reading this comp's
                // distance draws differently when it moves.
                comp.px_per_metre(t),
            ] {
                feed_f64(h, v);
            }
            // Depth of field is drawn into the picture (docs/impl/camera.md
            // §5), so it belongs in the frame's name. Fed only when the camera
            // carries one, so a comp without it names its frames as it always
            // did and nothing already banked is retired.
            if let Some(dof) = pose.dof {
                h.update(b"dof");
                for v in [dof.focus_distance, dof.aperture, dof.blur_level] {
                    feed_f64(h, v);
                }
            }
        }
        // No camera layer: the default camera, which the comp's size above
        // already pins down.
        None => {
            h.update(b"flat");
        }
    }
}

/// Fold a **node graph composition** into the frame key (docs/impl/
/// node-graph-comp.md §2.5).
///
/// In document order: each box's kind tag and its content, then every wire as
/// its four parts, length-prefixed. Box **ids** are fed only where the layer
/// graph feeds them - in the wires, because a wire has no position and the id
/// is the only thing that says which of two identical boxes feeds the socket -
/// so two graphs of the same content in two comps name the same frame.
///
/// Layout, exposure and groups feed nothing: moving a box, twirling one or
/// naming a wash changes no pixel.
#[allow(clippy::too_many_arguments)]
fn feed_comp_graph(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    graph: &lumit_core::comp_graph::CompGraph,
    t: f64,
    view: lumit_core::comp_graph::GraphView<'_>,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let name = |h: &mut blake3::Hasher, s: &str| {
        h.update(&(s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    h.update(b"graph-comp/");
    graph_time_key::under_boxes(|| {
        feed_boxes(h, doc, comp, graph, t, view, quality, stamper, visited)
    })?;
    for edge in &graph.edges {
        h.update(b"wire/");
        h.update(edge.from.as_bytes());
        name(h, &edge.from_port);
        h.update(edge.to.as_bytes());
        name(h, &edge.to_port);
    }
    feed_drivers(h, doc, comp, graph, t, stamper);
    graph_time_key::feed(h, doc, comp, graph, t, view, quality, stamper, visited)?;
    Some(())
}

fn feed_drivers(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    graph: &lumit_core::comp_graph::CompGraph,
    t: f64,
    stamper: &dyn SourceStamper,
) {
    // **The graph's own clock, where a driver turns it.** A driver's output
    // moves with time even when every stored number holds still - a Wiggle
    // into a Switch's Index cuts between two pictures on a graph whose
    // parameters are all static - so without this two such frames would share
    // a name and the second would be served the first. The layer graph's own
    // fold says the same thing for the same reason.
    //
    // The time and nothing else: it already gives every frame of a driven
    // graph its own name, which is the safe direction, and each driver's own
    // parameters are hashed by the box loop above.
    let driven = graph.edges.iter().any(|e| {
        matches!(graph.node(e.from), Some(lumit_core::comp_graph::GraphNode::Fx(inst))
            if lumit_core::fx::builtins::def(&inst.effect.match_name)
                .is_some_and(|d| d.schema().category.is_driver()))
    });
    if driven {
        h.update(b"graph-drivers/");
        feed_f64(h, t);
    }
    feed_graph_analyses(h, doc, comp, graph, t, stamper);
}

#[allow(clippy::too_many_arguments)]
fn feed_boxes(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    graph: &lumit_core::comp_graph::CompGraph,
    t: f64,
    view: lumit_core::comp_graph::GraphView<'_>,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    use lumit_core::comp_graph::GraphNode;
    for node in &graph.nodes {
        match node {
            // A Read box is the layer it behaves like (§2.1), so its picture
            // is named by the very arm a layer's source is named by.
            GraphNode::Read { id, item, .. } => {
                h.update(b"read/");
                match doc
                    .item(*item)
                    .and_then(|i| lumit_core::comp_graph::read_layer(*id, i, comp))
                {
                    Some(layer) => {
                        feed_source(h, doc, comp, &layer, t, t, quality, stamper, visited)?;
                    }
                    // An item somebody deleted draws transparent, and says so.
                    None => {
                        h.update(b"noitem");
                    }
                }
            }
            // The Input's five facts and its default, as the declaration they
            // are - the whole record rather than a parse of it, exactly as a
            // Light layer's own properties are fed.
            GraphNode::Input { id, input } => {
                h.update(b"input/");
                // The declaration without its preview item, which is not a
                // fact about the Input so much as about how it is being looked
                // at: it stands in for the picture only where nothing feeds it
                // (§5.11), so it is fed below, in that view alone.
                let mut declared = input.clone();
                declared.preview = None;
                if let Ok(json) = serde_json::to_vec(&declared) {
                    h.update(&json);
                }
                if let Some(item) = input.preview.filter(|_| !view.pictures_fed) {
                    h.update(b"preview/");
                    match doc
                        .item(item)
                        .and_then(|i| lumit_core::comp_graph::read_layer(*id, i, comp))
                    {
                        Some(layer) => {
                            feed_source(h, doc, comp, &layer, t, t, quality, stamper, visited)?;
                        }
                        None => {
                            h.update(b"noitem");
                        }
                    }
                }
            }
            // An Fx box is an ordinary instance, fed by the group header's own
            // call shape: no layer, so no driver graph of its own and the
            // comp's unshifted marker context.
            GraphNode::Fx(inst) => {
                h.update(b"fx/");
                // The bypass tick changes the picture - a bypassed box hands
                // on what it was given - and `feed_effect_stack` says nothing
                // at all about an instance that is off, so it is said here.
                h.update(&[u8::from(inst.enabled)]);
                feed_effect_stack(
                    h,
                    true,
                    std::slice::from_ref(inst),
                    None,
                    comp,
                    doc,
                    t,
                    t,
                    quality,
                    stamper,
                    visited,
                    true,
                )?;
            }
            GraphNode::Output { id } => {
                h.update(b"output/");
                h.update(id.as_bytes());
            }
        }
    }
    Some(())
}

fn feed_f64(h: &mut blake3::Hasher, v: f64) {
    // Canonicalise the one f64 equality wrinkle: 0.0 and -0.0 render alike.
    let v = if v == 0.0 { 0.0 } else { v };
    h.update(&v.to_bits().to_le_bytes());
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
