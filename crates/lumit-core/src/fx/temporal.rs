use super::*;
use crate::group::retime::GroupClocks;
use crate::model::{Composition, EffectInstance, EffectNamespace, Layer};

/// A Posterize Time effect resolved at a layer time (docs/08 §3.25,
/// docs/impl/temporal-rerender.md): the coarse grid it snaps time to. Its
/// reach is implied by the carrier (superseding the old Scope choice):
/// a plain layer holds its own source and effect stack; an adjustment layer
/// holds everything below it — that composite IS its effect input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PosterizeParams {
    /// Posterised frame rate in fps — the grid the current time snaps down to.
    pub rate: f64,
    /// Grid phase offset in comp seconds (shifts where the steps land).
    pub phase: f64,
}

/// The held comp time for Posterize Time (docs/08 §3.25): the current comp time
/// `t` snapped down to the coarser `rate`-fps grid, offset by `phase` —
/// `floor((t − phase)·rate)/rate + phase`. A degenerate grid (`rate <= 0`)
/// holds nothing and returns `t` unchanged, never dividing by zero (the engine
/// no-panic rule, docs/14). Pure and deterministic, so the two comp times that
/// share a held frame re-render to the same pixels (docs/impl/temporal-rerender
/// §6).
pub fn posterize_held_time(t: f64, rate: f64, phase: f64) -> f64 {
    if rate <= 0.0 {
        return t;
    }
    ((t - phase) * rate + 1e-6).floor() / rate + phase
}

/// The layer time a Posterize Time holds this layer's own effect stack at
/// (docs/08 §3.25): the coarse-grid held time in the layer's own time
/// base, whenever the stack carries a live Posterize. `lt` is the layer time
/// the stack would otherwise resolve at and `start_offset` the layer's own
/// offset, so the hold is computed on the comp time `lt + start_offset`
/// (matching the adjustment below-render path, which holds on comp time) and
/// mapped back into the layer's base. Only the effect stack is held — the
/// caller keeps the layer's transform and source live, so the effects step on
/// the grid while the layer itself moves smoothly. On an adjustment layer the
/// below-render seam holds the input on the same grid, so this snap is
/// consistent with it. Pure and deterministic, shared by preview and export.
pub fn this_layer_effect_time(
    effects: &[EffectInstance],
    fx_on: bool,
    lt: f64,
    start_offset: crate::time::Rational,
) -> f64 {
    match stack_posterize(effects, fx_on, lt) {
        Some(p) => crate::time::layer_time(
            posterize_held_time(lt + start_offset.to_f64(), p.rate, p.phase),
            start_offset,
        ),
        None => lt,
    }
}

#[must_use]
pub fn effect_time_on(layer: &Layer, lt: f64) -> f64 {
    let _on = crate::expression::OnLayer::of(layer, lt);
    this_layer_effect_time(&layer.effects, layer.switches.fx, lt, layer.start_offset.0)
}

/// The first enabled built-in Posterize Time effect in a live stack, resolved
/// at layer time `lt`. None when the stack is bypassed or carries none — so a
/// layer with no Posterize pays nothing and renders normally. A stack with more
/// than one takes the first in order (a single time-hold per layer in v1).
pub fn stack_posterize(
    effects: &[EffectInstance],
    fx_on: bool,
    lt: f64,
) -> Option<PosterizeParams> {
    if !fx_on {
        return None;
    }
    effects
        .iter()
        .filter(|e| e.enabled && e.effect.namespace == EffectNamespace::Builtin)
        .find(|e| e.effect.match_name == "posterize_time")
        .map(|e| {
            let rate = e.float_at("rate", lt).unwrap_or(12.0);
            let phase = e.float_at("phase", lt).unwrap_or(0.0);
            PosterizeParams { rate, phase }
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Own,
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampled {
    pub time: f64,
    pub held_on_group: Option<f64>,
    pub hold: Option<Hold>,
}

impl Sampled {
    pub fn local_near(&self, clocks: &GroupClocks<'_>, layer: &Layer, at: f64, off: f64) -> f64 {
        match self.held_on_group.filter(|_| self.time == at) {
            Some(held) => held + off,
            None => clocks.local_time(layer, at + off),
        }
    }
}

/// The comp time each layer in a stack is *sampled* at — the time its source
/// footage is decoded and its transform/effects read — once the live Posterize
/// Time effects covering it have held their input on the coarse grid (docs/08
/// §3.25, docs/impl/temporal-rerender.md). The vector is 1:1 with `layers` and
/// in the same top-to-bottom document order (index 0 is the topmost layer, so a
/// layer at a higher index is *below*).
///
/// Two holds compose onto a running sample time as the walk descends (the
/// reach is implied by the carrier, no Scope choice):
/// * a Posterize on a plain layer holds that layer's own sample time (so its
///   footage playback and transform step — the owner's per-layer stop-motion),
///   affecting only itself;
/// * a Posterize on an ADJUSTMENT layer holds the sample time of every layer
///   beneath it (the owner's global stop-motion pass) — the composite below is
///   that layer's effect input, so "this layer's effects" reaches it.
///
/// This is the piece that makes Posterize Time visibly step *footage playback*,
/// not only comp-driven animation: the decode planner reads this to snap which
/// source frame each covered layer decodes to the held grid, matching the held
/// re-render the draw builder already performs. Nested/stacked Posterize
/// adjustments compose by snapping the already-held time again, so a coarser
/// grid above dominates. Pure and deterministic, and shared by the preview
/// decode planner and export so the two hold the identical frame.
pub fn posterize_sample_times(
    layers: &[Layer],
    clocks: &GroupClocks<'_>,
    t_comp: f64,
) -> Vec<Sampled> {
    let mut below_hold = t_comp;
    let mut above = None;
    let mut out = Vec::with_capacity(layers.len());
    for layer in layers {
        let own = clocks.comp_time(layer.id, below_hold);
        let lt = crate::time::layer_time(own, layer.start_offset.0);
        let _on = crate::expression::OnLayer::of(layer, lt);
        let here = stack_posterize(&layer.effects, layer.switches.fx, lt);
        let grouped = !layer.is_adjustment() && !clocks.groups(layer.id).is_empty();
        out.push(match &here {
            None => Sampled {
                time: below_hold,
                held_on_group: None,
                hold: above,
            },
            Some(p) if grouped => {
                let held = posterize_held_time(own, p.rate, p.phase);
                Sampled {
                    time: below_hold + (held - own),
                    held_on_group: Some(crate::time::layer_time(held, layer.start_offset.0)),
                    hold: above.or(Some(Hold::Own)),
                }
            }
            Some(p) => Sampled {
                time: posterize_held_time(below_hold, p.rate, p.phase),
                held_on_group: None,
                hold: above.or(Some(Hold::Own)),
            },
        });
        // A Posterize carried by an ADJUSTMENT layer holds every layer beneath
        // it too (the composite below is its effect input) — compose its
        // grid onto the running below-hold so nested holds snap the
        // already-held time again.
        if let Some(p) = &here {
            if layer.is_adjustment() {
                below_hold = posterize_held_time(below_hold, p.rate, p.phase);
                above = Some(Hold::Above);
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccumulationMbParams {
    pub samples: u32,
    /// Shutter angle in degrees (the open fraction is `shutter_angle / 360`).
    pub shutter_angle: f64,
    /// Shutter phase in degrees (where the open interval sits; -90 centres it).
    pub shutter_phase: f64,
    /// Averaged-over-original blend, 0..1 (1 = full accumulation blur).
    pub mix: f64,
    pub blend: u32,
    /// Force per-layer motion blur on every layer during the sub-frame
    /// sample renders (docs/08 §3.26): the effect's shutter stands in for the
    /// comp master and every layer's own switch, so one effect blurs every
    /// moving layer without toggling each one and each sample is itself
    /// transform-smeared. The comp is never mutated — the forced shutter rides
    /// on the sample-render's cloned comp only.
    pub force_all: bool,
    /// Which channel of the Matte layer drives the per-pixel shutter
    /// (`CHANNEL_OPTIONS` index: 0 luminance, 1 alpha, 2 R, 3 G, 4 B), and
    /// whether it is read the other way round. This effect draws no pass of
    /// its own, so nothing prepares its matte at the dispatch seam — the
    /// combine does it itself, once, before reading.
    pub matte_channel: u32,
    pub matte_invert: bool,
}

impl AccumulationMbParams {
    /// Where the **frame's own time** sits across the open shutter, 0..1: the
    /// point the matte shrinks the shutter toward.
    ///
    /// **In plain terms.** The samples are spread across the time the shutter
    /// is open, and one moment in that span is the frame the viewer asked for
    /// — with the standard −90° phase on a 180° shutter, the middle. A matte
    /// that scales the shutter angle has to shrink the span toward *that*
    /// moment and no other, because black must mean "no motion blur here",
    /// which is the frame itself and not some sub-frame instant a quarter of a
    /// frame early.
    ///
    /// Clamped to 0..1: a phase that puts the frame outside the open shutter
    /// altogether (the shutter opens after the frame, or shuts before it)
    /// shrinks toward the nearest end of the span it has. A closed shutter has
    /// no span at all and answers the middle, which costs nothing because
    /// every sample is at the same instant anyway.
    #[must_use]
    pub fn shutter_anchor(&self) -> f64 {
        let open = self.shutter_angle / 360.0;
        if open == 0.0 {
            return 0.5;
        }
        (-(self.shutter_phase / 360.0) / open).clamp(0.0, 1.0)
    }

    /// The sub-frame sample offsets in *frames* across the open shutter, reusing
    /// the shared per-layer motion-blur shutter maths ([`crate::model::
    /// MotionBlur::sample_offsets`]) so the two derive the identical centred
    /// samples. Empty when `samples < 2` (a single sample is no blur — the caller
    /// then falls back to the plain frame-time composite). A caller turns each
    /// offset into a comp-time sample by `t + offset · dt` (dt = one frame in comp
    /// seconds).
    pub fn sample_offsets(&self) -> Vec<f64> {
        self.shutter().sample_offsets()
    }

    /// The shutter as a [`crate::model::MotionBlur`] — the shared centred-shutter
    /// maths the per-layer switch uses, always enabled with this effect's
    /// angle/phase/samples. A layer it forces to blur goes up to the default
    /// limit when it moves fast, as one blurred by its own switch does.
    fn shutter(&self) -> crate::model::MotionBlur {
        crate::model::MotionBlur {
            enabled: true,
            shutter_angle: self.shutter_angle,
            shutter_phase: self.shutter_phase,
            samples: self.samples,
            ..crate::model::MotionBlur::default()
        }
    }

    /// The per-layer motion-blur shutter to force on every layer during the
    /// sample renders when *Force on all layers* is set (docs/08 §3.26), or None
    /// otherwise. Some carries this effect's own shutter (angle/phase/samples),
    /// so the caller drops it onto the sample render's cloned comp master and
    /// every layer's own switch — never the original comp.
    pub fn forced_layer_mb(&self) -> Option<crate::model::MotionBlur> {
        self.force_all.then(|| self.shutter())
    }
}

/// The first enabled built-in accumulation motion blur effect in a live stack,
/// resolved at layer time `lt`. None when the stack is bypassed or carries none
/// — so a layer with no accumulation blur pays nothing. A stack with more than
/// one takes the first in order (a single accumulation pass per layer in v1).
pub fn stack_accumulation_mb(
    effects: &[EffectInstance],
    fx_on: bool,
    lt: f64,
) -> Option<AccumulationMbParams> {
    if !fx_on {
        return None;
    }
    effects
        .iter()
        .filter(|e| e.enabled && e.effect.namespace == EffectNamespace::Builtin)
        .find(|e| e.effect.match_name == "accumulation_mb")
        .map(|e| {
            // Samples is a Float row (no integer kind); round and clamp to the
            // same 2..64 the schema declares, so a hand-edited project cannot
            // demand an unbounded number of full comp re-renders.
            let samples = e
                .float_at("samples", lt)
                .unwrap_or(8.0)
                .round()
                .clamp(2.0, 64.0) as u32;
            let shutter_angle = e.float_at("shutter_angle", lt).unwrap_or(180.0);
            let shutter_phase = e.float_at("shutter_phase", lt).unwrap_or(-90.0);
            let mix = (e.float_at("mix", lt).unwrap_or(100.0) / 100.0).clamp(0.0, 1.0);
            let force_all = e.bool_of("force_all").unwrap_or(false);
            AccumulationMbParams {
                samples,
                shutter_angle,
                shutter_phase,
                mix,
                blend: match e.param(crate::fx::schema::BLEND_PARAM) {
                    Some(crate::model::EffectValue::Choice(c)) => *c,
                    _ => 0,
                },
                force_all,
                // The Matte's Channel and Invert. Read here rather than
                // at the dispatch seam because this effect has no dispatch: it
                // orchestrates a re-render, and the combine prepares its own
                // matte.
                matte_channel: match e.param(crate::fx::schema::MATTE_CHANNEL_PARAM) {
                    Some(crate::model::EffectValue::Choice(c)) => {
                        (*c).min(crate::fx::builtins::CHANNEL_OPTIONS.len() as u32 - 1)
                    }
                    _ => 0,
                },
                matte_invert: e
                    .bool_of(crate::fx::schema::MATTE_INVERT_PARAM)
                    .unwrap_or(false),
            }
        })
}

#[must_use]
pub fn held_in(comp: &Composition, t: f64) -> f64 {
    let end = comp.duration.0.to_f64();
    if t < 0.0 {
        0.0
    } else if t >= end {
        (end - 1.0 / comp.frame_rate.fps().max(1.0)).max(0.0)
    } else {
        t
    }
}

#[must_use]
pub fn motion_blur_forced(comp: &Composition, mb: crate::model::MotionBlur) -> Composition {
    let mut comp = comp.clone();
    comp.motion_blur = mb;
    for l in &mut comp.layers {
        l.switches.motion_blur = true;
    }
    comp
}

#[must_use]
pub fn layer_shutter(
    comp: &Composition,
    layer: &Layer,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Option<(AccumulationMbParams, Vec<f64>)> {
    if layer.is_adjustment() || t < 0.0 || t >= comp.duration.0.to_f64() {
        return None;
    }
    let lt = clocks.local_time(layer, t);
    let _on = crate::expression::OnLayer::of(layer, lt);
    let (effects, on) = (&layer.effects, layer.switches.fx);
    if stack_posterize(effects, on, lt).is_some() {
        return None;
    }
    let p = stack_accumulation_mb(effects, on, lt)?;
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let moments: Vec<_> = p
        .sample_offsets()
        .into_iter()
        .map(|off| held_in(comp, t + off * dt))
        .collect();
    (!moments.is_empty()).then_some((p, moments))
}

#[must_use]
pub fn precomp_shutter(
    comp: &Composition,
    layer: &Layer,
    nested: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Option<(AccumulationMbParams, Vec<(f64, f64)>)> {
    let (p, moments) = layer_shutter(comp, layer, clocks, t)?;
    let _on = crate::expression::OnLayer::of(layer, clocks.local_time(layer, t));
    let nested_at =
        |at| crate::model::nested_source_time(layer, nested, clocks.local_time(layer, at));
    let now = nested_at(t);
    if now < 0.0 || now >= nested.duration.0.to_f64() {
        return None;
    }
    let moments = moments.into_iter();
    let moments = moments.map(|at| (at, held_in(nested, nested_at(at))));
    Some((p, moments.collect()))
}

/// The sub-frame offsets, in comp frames, each layer's **footage** is wanted at
/// for the accumulation motion blur adjustments above it (docs/08 §3.26,
/// docs/impl/temporal-rerender.md §2). 1:1 with `layers`, top-to-bottom; empty
/// for a layer no live accumulation adjustment covers, which is every layer in
/// an ordinary comp, so the decode planner pays nothing there.
///
/// **In plain terms.** Accumulation motion blur re-renders the scene below it
/// at several moments inside one frame. Transforms and effects re-resolve at
/// those moments for free; footage does not, because a decoded frame is a
/// decoded frame. This is the list of moments the decode planner has to fetch
/// (or synthesise) each covered clip at, so that a clip playing under the
/// adjustment smears the way a moving layer does.
///
/// Every live accumulation adjustment above a layer contributes its offsets,
/// as a union: with two stacked, the inner one's own re-render wants its
/// samples of the footage and the outer one's re-render (inside which the inner
/// is held to a still) wants its own. A **plain layer carrying the effect**
/// wants its own offsets too, for itself alone: there it averages its own clip
/// over the shutter rather than re-rendering anything beneath. Sorted and
/// deduplicated on the exact value, since each consumer looks its offsets up
/// by the same maths that made them. Visibility and span are read at `t_comp`,
/// as the draw builder reads them for the draw itself.
pub fn accumulation_shutter_offsets(
    doc: &crate::model::Document,
    layers: &[Layer],
    clocks: &GroupClocks<'_>,
    t_comp: f64,
) -> Vec<Vec<f64>> {
    let mut above: Vec<f64> = Vec::new();
    let mut out = Vec::with_capacity(layers.len());
    for layer in layers {
        let live = layer.switches.visible && clocks.in_span(layer, t_comp);
        let lt = clocks.local_time(layer, t_comp);
        let worn = crate::sequence::transition::read_at(doc, layer, lt).filter(|_| live);
        let layer = worn.as_ref().unwrap_or(layer);
        let _on = crate::expression::OnLayer::of(layer, lt);
        let own = live
            .then(|| stack_accumulation_mb(&layer.effects, layer.switches.fx, lt))
            .flatten()
            .map(|p| p.sample_offsets())
            .unwrap_or_default();
        let merge = |into: &mut Vec<f64>| {
            for &off in &own {
                if !into.iter().any(|o| o.to_bits() == off.to_bits()) {
                    into.push(off);
                }
            }
            into.sort_by(f64::total_cmp);
        };
        if layer.is_adjustment() {
            out.push(above.clone());
            merge(&mut above);
        } else {
            let mut mine = above.clone();
            merge(&mut mine);
            out.push(mine);
        }
    }
    out
}

/// Whether an instance is one the catalogue can answer for — a built-in, or a
/// plugin that registered at run time. A placeholder is not: it is a
/// name this build does not understand, kept so the project round-trips, and it
/// renders as identity.
fn is_catalogued(e: &EffectInstance) -> bool {
    matches!(
        e.effect.namespace,
        EffectNamespace::Builtin | EffectNamespace::Ofx | EffectNamespace::Lfx
    )
}

/// The union of source-relative frame offsets a layer's live effect stack
/// needs at layer frame `frame` (docs/08 §1.3 `temporal`), always sorted and
/// always containing 0 (the current frame). `&[0]` when the stack is bypassed,
/// empty, or every effect is a plain single-frame one, so a layer with no
/// temporal effect pays nothing. The render pipeline decodes the layer's source
/// at each of these offsets so a temporal effect (echo, flow motion blur,
/// datamosh) can read its neighbours.
///
/// `frame` is the layer's local time in **frames of the comp**, the unit a
/// plugin is asked in, and `fps` the comp's rate, which a window set in
/// seconds reads.
///
/// **Per instance, not only per effect**. A built-in's window is a fact
/// about the effect and comes off its declaration, exactly as it always did. A
/// plugin's is a fact about *this copy of it at this frame*: a retimer answers
/// `getFramesNeeded` per instance and per time (docs/12 §2.1), so the definition
/// is asked ([`EffectDef::frames_needed`](super::registry::EffectDef::frames_needed)) and
/// answers for itself, falling back to the declaration when it has nothing more
/// specific to say. The frames it names are then in the frame key and in the
/// prefetch, which is what keeps a cached frame from outliving what it sampled.
pub fn stack_temporal_window(
    effects: &[EffectInstance],
    fx_on: bool,
    frame: f64,
    fps: f64,
) -> Vec<i32> {
    let mut offsets = vec![0i32];
    if fx_on {
        let live = effects
            .iter()
            .enumerate()
            .filter(|(i, e)| e.enabled && is_catalogued(e) && reads_neighbours(effects, *i));
        for (_, e) in live {
            let Some(def) = super::catalogue::BUILTIN_DEFS.get(&e.effect.match_name) else {
                continue;
            };
            match def.frames_needed_at(e, frame, fps) {
                Some(own) => offsets.extend_from_slice(&own),
                None => offsets.extend_from_slice(def.schema().traits.temporal),
            }
        }
    }
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}

/// The times **one box** asks its input at when it is asked at `t`, its own
/// time first (docs/impl/node-graph-comp.md §5.2). `dt` is one frame in the
/// clock `t` is measured in.
///
/// **In plain terms.** In a node graph a wire means "the picture this box
/// makes", so a box that reads other frames reads its input box at those
/// frames: Echo, Motion blur and Datamosh over their declared window, Posterize
/// time at the held grid time alone, accumulation motion blur across its
/// shutter, and a Time offset at its shifted second. Every other box, and every
/// bypassed one, asks at `t` and nowhere else.
///
/// It is the one table [`crate::comp_graph::CompGraph::time_demands`] walks, so
/// the lowering, the planner and the frame key cannot disagree about which
/// frames a graph is made from.
pub fn input_times(inst: &EffectInstance, t: f64, dt: f64) -> Vec<f64> {
    if !inst.enabled || !is_catalogued(inst) {
        return vec![t];
    }
    // The stack helpers answer for a slice of one, so the rate, phase and
    // shutter are resolved by the very code the layer path resolves them with.
    let one = std::slice::from_ref(inst);
    if let Some(p) = stack_posterize(one, true, t) {
        return vec![posterize_held_time(t, p.rate, p.phase)];
    }
    if let Some(p) = stack_accumulation_mb(one, true, t) {
        let mut out = vec![t];
        out.extend(p.sample_offsets().into_iter().map(|off| t + off * dt));
        return out;
    }
    let Some(def) = super::catalogue::BUILTIN_DEFS.get(&inst.effect.match_name) else {
        return vec![t];
    };
    if inst.effect.match_name == TIME_OFFSET {
        return vec![t + inst.float_at("offset", t).unwrap_or(0.0)];
    }
    let window = match def.frames_needed_at(inst, t, 1.0 / dt) {
        Some(own) => own,
        None => def.schema().traits.temporal.to_vec(),
    };
    let mut out = vec![t];
    out.extend(
        window
            .iter()
            .filter(|&&o| o != 0)
            .map(|&o| t + f64::from(o) * dt),
    );
    out
}

const TIME_OFFSET: &str = "time_offset";

/// The source-relative frame offsets a **layer** needs at layer time `lt`, the
/// stack's own window unioned with what any node graph applied to it demands of
/// the picture it is handed (§5.2). `dt` is one frame of the comp the layer
/// sits in.
///
/// **In plain terms.** A graph applied as an effect can hold an Echo on its
/// first picture Input, and that Input is the layer's own picture: the layer
/// therefore has to be rendered at the frames the Echo asks for, exactly as it
/// would for an Echo sitting in the stack. This is where the two lists become
/// one, and the planner and the frame key both read it, so they agree.
///
/// A demand at a fraction of a frame is dropped: a layer's neighbours are whole
/// frames, and there is no in-between one to fetch.
pub fn layer_temporal_window(
    doc: &crate::model::Document,
    layer: &Layer,
    lt: f64,
    dt: f64,
) -> Vec<i32> {
    let mut offsets = stack_temporal_window(&layer.effects, layer.switches.fx, lt, 1.0 / dt);
    if layer.switches.fx && dt > 0.0 {
        for inst in layer
            .effects
            .iter()
            .filter(|e| e.enabled && e.effect.match_name == crate::comp_graph::NODE_GRAPH)
        {
            offsets.extend(graph_demands_on_provided(doc, inst, lt, dt));
        }
    }
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}

fn graph_demands_on_provided(
    doc: &crate::model::Document,
    inst: &EffectInstance,
    lt: f64,
    dt: f64,
) -> Vec<i32> {
    use crate::comp_graph::{GraphNode, InputKind};
    let Some(graph) = super::effects::node_graph::comp_of(inst)
        .and_then(|comp| doc.comp(comp))
        .and_then(|comp| comp.graph.as_ref())
    else {
        return Vec::new();
    };
    let (Some(output), Some(provided)) = (
        graph.output_id(),
        graph.nodes.iter().find_map(|n| match n {
            GraphNode::Input { id, input } if input.kind == InputKind::Picture => Some(*id),
            _ => None,
        }),
    ) else {
        return Vec::new();
    };
    graph
        .time_demands(output, lt, &|box_inst, at| input_times(box_inst, at, dt))
        .into_iter()
        .filter(|(node, at)| *node == provided && at.to_bits() != lt.to_bits())
        .filter_map(|(_, at)| {
            let frames = (at - lt) / dt;
            let whole = frames.round();
            // A fraction of a frame has no neighbour to fetch, and a demand
            // beyond what an offset can hold is not one either.
            ((frames - whole).abs() < 1e-6 && whole.abs() <= f64::from(i32::MAX))
                .then_some(whole as i32)
        })
        .collect()
}

/// True when any live effect in the stack reads frames other than the
/// current one — the cheap gate the render/cache paths check before doing
/// any neighbour-frame work.
///
/// Deliberately the **declaration** rather than the per-instance answer: this is
/// the gate in front of the window, it runs on every layer of every frame, and a
/// plugin that reads other frames at all says so at describe time (its declared
/// window is widened to ±1 for exactly this reason, docs/12 §2.1). A plugin that
/// declared no temporal access and then asked for another frame would be
/// answered with the frame in hand, which is what the spec says it gets.
pub fn stack_is_temporal(effects: &[EffectInstance], fx_on: bool) -> bool {
    fx_on
        && effects
            .iter()
            .filter(|e| e.enabled && is_catalogued(e))
            .any(|e| {
                schema(&e.effect.match_name)
                    .is_some_and(|s| s.traits.temporal.iter().any(|&o| o != 0))
            })
}

/// The neighbour offset **one effect** wants a dense flow field measured
/// against, by match name — the single table both the decode worker (which
/// measures) and the render (which binds a field to an op) read, so the two
/// cannot disagree about which field belongs to whom.
///
/// Flow motion blur (docs/08 §3.2) wants `1` (the +1 neighbour); Datamosh
/// (§3.12) wants `-1`. Both are purely static reads of the schema's own
/// match name (the dynamic per-instance check a combined Glitch effect used
/// to need is gone), and both are also temporal — their windows reach that
/// same offset — so the neighbour machinery already fetches the source frame the
/// flow is measured against.
pub fn effect_flow_neighbour(match_name: &str) -> Option<i32> {
    match match_name {
        "motion_blur" => Some(1),
        "datamosh" => Some(-1),
        _ => None,
    }
}

/// Every neighbour offset a live effect in the stack wants a dense **flow
/// field** measured against (per-pixel motion vectors between the current
/// source frame and that neighbour), computed in the decode worker and handed
/// to the kernels as textures — the gate mirroring [`stack_is_temporal`] that
/// the render/decode paths check before doing any flow work. Sorted and
/// deduplicated; empty when the stack wants none, so a plain layer pays nothing.
///
/// **One offset per consumer, not one per layer.** Until this, the
/// layer carried a single field and the first flow-consuming effect in stack
/// order took it, leaving the other silently doing nothing. The two want
/// *different measurements* — forward to the next frame versus back to the
/// previous — so there was never one field to share; measuring both is the only
/// honest answer. They are separate entries in the same flow cache, keyed by the
/// frame pair they were measured over, so a stack with one of them costs exactly
/// what it always did.
/// Which of the file's channels this stack asks to be decoded into red, green,
/// blue and alpha (docs/08 §3.97), or `None` for a stack that does not ask.
///
/// Read by the decode planner, beside [`stack_flow_neighbours`] and for the
/// same reason: both are effect settings that have to be known *before* the
/// pixels exist, so the plan reads them rather than the stack.
///
/// **The last enabled one wins.** Two Extract channels on one layer is a
/// contradiction rather than a chain — there is only one decode — and the
/// bottom of the stack is the one nearer the picture, so it is the one that
/// gets asked for. Effects off is every layer decoding as itself.
#[must_use]
pub fn stack_extracted_channels(
    effects: &[EffectInstance],
    fx_on: bool,
) -> Option<[Option<String>; 4]> {
    if !fx_on {
        return None;
    }
    effects
        .iter()
        .filter(|e| e.effect.namespace == EffectNamespace::Builtin)
        .filter(|e| e.effect.match_name == "extract_channels")
        .filter_map(crate::fx::effects::extract_channels::selection)
        .next_back()
}

pub fn stack_flow_neighbours(effects: &[EffectInstance], fx_on: bool) -> Vec<i32> {
    stack_flow_wants(effects, fx_on)
        .into_iter()
        .map(|(o, _)| o)
        .collect()
}

/// How a consumer wants the motion to one neighbour handed over. Ordered by
/// how much work it asks for, so two consumers of one offset get the larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FlowWant {
    /// Nothing measured: a field of no motion at full confidence, which only
    /// says the neighbour is a usable frame of the same shot (Denoise with
    /// Follow motion off).
    Still,
    /// Measured, and handed over at the size it was measured at (Denoise).
    Measured,
    /// Measured, and brought up to the frame's own size (Motion blur and
    /// Datamosh).
    Full,
}

impl FlowWant {
    /// What a frame's name folds in for a field wanted this way. A field at
    /// its measured size, or one of no motion, is not the same data as one at
    /// the frame's size, which keeps the name it always had.
    #[must_use]
    pub fn name_tag(self) -> &'static [u8] {
        match self {
            Self::Still => b"still",
            Self::Measured => b"measured",
            Self::Full => b"",
        }
    }
}

/// Every offset **one instance** wants motion measured against, and how.
/// Motion blur and Datamosh want one each, at the frame's size
/// ([`effect_flow_neighbour`]); Denoise wants every frame it reads.
#[must_use]
pub fn effect_flow_neighbours(e: &EffectInstance) -> Vec<(i32, FlowWant)> {
    if e.effect.match_name == "denoise" {
        return super::effects::denoise::Denoise::flow_wants(e);
    }
    effect_flow_neighbour(&e.effect.match_name)
        .map(|o| (o, FlowWant::Full))
        .into_iter()
        .collect()
}

/// Whether the effect at `i` in `effects` reads the frames either side. Every
/// temporal effect does, except a Denoise that is not the first enabled
/// effect: its neighbours are the raw frames, so an effect ahead of it runs on
/// this frame and not on them, and averaging them in would undo it. Such a
/// Denoise reads no neighbours, gets no field, and works as at Frames 0.
fn reads_neighbours(effects: &[EffectInstance], i: usize) -> bool {
    effects
        .get(i)
        .is_none_or(|e| e.effect.match_name != "denoise")
        || effects.iter().position(|e| e.enabled) == Some(i)
}

/// [`stack_flow_neighbours`] with how each offset is wanted: the most any
/// consumer of it asks for. Sorted by offset. A Denoise that is not first
/// wants nothing ([`reads_neighbours`]).
#[must_use]
pub fn stack_flow_wants(effects: &[EffectInstance], fx_on: bool) -> Vec<(i32, FlowWant)> {
    let mut wants: Vec<(i32, FlowWant)> = Vec::new();
    if fx_on {
        for (_, e) in effects.iter().enumerate().filter(|(i, e)| {
            e.enabled
                && e.effect.namespace == EffectNamespace::Builtin
                && reads_neighbours(effects, *i)
        }) {
            for (o, want) in effect_flow_neighbours(e) {
                match wants.iter_mut().find(|(w, _)| *w == o) {
                    Some(slot) => slot.1 = slot.1.max(want),
                    None => wants.push((o, want)),
                }
            }
        }
    }
    wants.sort_unstable_by_key(|(o, _)| *o);
    wants
}

/// Where each flow consumer in the stack measures its motion, as the offset
/// it asked for and the offset it is measured against. That is the one it
/// asked for, unless `crosses` says a cut lies that way: then the other side,
/// and the field is turned round. With a cut both ways there is no field, and
/// the effect passes the picture through.
///
/// Denoise's offsets are never turned round: a neighbour across a cut is
/// another shot, so it gets no field and is left out.
pub fn stack_flow_sides(
    effects: &[EffectInstance],
    fx_on: bool,
    crosses: impl Fn(i32) -> bool,
) -> Vec<(i32, i32)> {
    stack_flow_sides_wanted(effects, fx_on, crosses)
        .into_iter()
        .map(|(o, side, _)| (o, side))
        .collect()
}

pub fn stack_flow_sides_wanted(
    effects: &[EffectInstance],
    fx_on: bool,
    crosses: impl Fn(i32) -> bool,
) -> Vec<(i32, i32, FlowWant)> {
    stack_flow_wants(effects, fx_on)
        .into_iter()
        .filter_map(|(o, want)| {
            let sides: &[i32] = if want == FlowWant::Full {
                &[o, -o]
            } else {
                &[o]
            };
            sides.iter().find(|&&s| !crosses(s)).map(|&s| (o, s, want))
        })
        .collect()
}

/// Takes the field off every neighbour Denoise would read that is the same
/// picture as this frame or as a nearer neighbour, by `name` of each offset
/// (offset 0 is the frame itself, and `None` is a picture with no name, which
/// is kept). A held frame, a still or slower footage shows the same picture
/// again, and the same noise twice is not two measurements of it. `offsets`
/// is what a rebuilt layer's neighbours are measured by: the picture's offset
/// and the offset each of its fields is filed under and how.
pub fn leave_out_repeats(
    offsets: &mut [(i32, Vec<(i32, FlowWant)>)],
    name: impl Fn(i32) -> Option<u128>,
) {
    let mut order: Vec<usize> = (0..offsets.len()).collect();
    order.sort_by_key(|&i| offsets.get(i).map(|(o, _)| (o.abs(), *o)));
    let mut seen: Vec<u128> = name(0).into_iter().collect();
    for i in order {
        let Some((o, measures)) = offsets.get_mut(i) else {
            continue;
        };
        let Some(n) = name(*o) else { continue };
        if seen.contains(&n) {
            measures.retain(|(_, w)| *w == FlowWant::Full);
        } else {
            seen.push(n);
        }
    }
}

fn flow_field_key(asked: i32, side: i32) -> i32 {
    match asked == side {
        true => asked,
        false => asked.saturating_mul(256),
    }
}

#[must_use]
pub fn flow_fields_on(sides: &[(i32, i32, FlowWant)], on: i32) -> Vec<(i32, FlowWant)> {
    sides
        .iter()
        .filter(|&&(_, side, _)| side == on)
        .map(|&(asked, side, want)| (flow_field_key(asked, side), want))
        .collect()
}

#[must_use]
pub fn effect_flow_field_keys(match_name: &str) -> Option<[i32; 2]> {
    effect_flow_neighbour(match_name).map(|o| [flow_field_key(o, o), flow_field_key(o, -o)])
}

/// Whether `layers` show another shot at comp time `b` than at `a`: a layer
/// that draws starts or ends between them, or a Sequence layer moves on to
/// another clip. The difference between two shots is not motion.
pub fn cut_between(layers: &[Layer], a: f64, b: f64) -> bool {
    layers
        .iter()
        .filter(|l| l.switches.visible && !l.audio_only)
        .any(|l| {
            let live = |t: f64| t >= l.in_point.0.to_f64() && t < l.out_point.0.to_f64();
            let clip = |t: f64| match &l.kind {
                crate::model::LayerKind::Sequence { clips } => crate::sequence::active_clip(
                    clips,
                    crate::time::layer_time(t, l.start_offset.0),
                )
                .map(|c| c.id),
                _ => None,
            };
            live(a) != live(b) || clip(a) != clip(b)
        })
}

/// Whether a Sequence layer of `clips` shows another clip at layer time `b`
/// than at `a`, for a stack whose flow `wants` include Denoise's. Denoise
/// averages only the clip's own frames: another clip, even of the same
/// footage, is another shot, as [`cut_between`] has it. Motion blur and
/// Datamosh read across as they always have.
#[must_use]
pub fn denoise_cut(
    wants: &[(i32, FlowWant)],
    clips: &[crate::sequence::Clip],
    a: f64,
    b: f64,
) -> bool {
    let clip = |t| crate::sequence::active_clip(clips, t).map(|c| c.id);
    wants.iter().any(|(_, w)| *w != FlowWant::Full) && clip(a) != clip(b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod extracted_channel_tests {
    use super::*;
    use crate::fx::effects::extract_channels as ec;

    fn extractor(channels: &[&str], slot: usize, option: u32) -> EffectInstance {
        let names: Vec<String> = channels.iter().map(|c| (*c).to_owned()).collect();
        let mut inst = crate::fx::builtins::instantiate("extract_channels").unwrap();
        inst.extra
            .insert(ec::EXTRA_KEY.to_owned(), ec::channels_extra(&names));
        inst.params.push(crate::model::EffectParam::new(
            ec::SLOT_IDS[slot],
            crate::model::EffectValue::Choice(option),
        ));
        inst
    }

    #[test]
    fn the_stack_hands_over_the_channels_it_asks_for() {
        let stack = vec![extractor(&["R", "Z"], 0, 2)];
        assert_eq!(
            stack_extracted_channels(&stack, true),
            Some([Some("Z".into()), None, None, None])
        );
    }
}
