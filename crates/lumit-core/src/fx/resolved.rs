use std::sync::Arc;

use super::*;
use crate::{
    expression::ExpressionContext,
    graph::NodeRef,
    model::{EffectInstance, EffectNamespace, EffectValue},
};
use uuid::Uuid;

/// The Motion blur output view (docs/08 §3.2, FX-19): the finished blurred
/// picture, or a diagnostic look at the motion field, the confidence that
/// steers the streak, or the dominant motion the reconstruction borrows in the
/// places confidence is low. A per-pixel choice the kernel branches on last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MbView {
    Rendered,
    /// The per-pixel flow vectors, colour-coded (red = +x, green = +y, grey =
    /// still) — for checking the motion the smear follows.
    MotionVectors,
    /// The per-pixel confidence as greyscale (white = trusted, black = suspect)
    /// — for seeing where the streak is steered by its neighbourhood instead of
    /// by its own vector.
    Confidence,
    /// The tile/neighbour-max dominant motion, colour-coded on the same scale as
    /// [`MbView::MotionVectors`] (docs/impl/optical-flow.md §4.5 item 3) — the
    /// blocky field an uncertain pixel borrows its direction from. Flipping
    /// between this and Motion vectors is how the borrow is checked by eye.
    TileMax,
}

impl MbView {
    /// The kernel's integer code, so the CPU oracle and the WGSL uniform agree.
    pub fn code(self) -> i32 {
        match self {
            MbView::Rendered => 0,
            MbView::MotionVectors => 1,
            MbView::Confidence => 2,
            MbView::TileMax => 3,
        }
    }
}

/// The Motion blur reconstruction tier (docs/impl/optical-flow.md §4.5
/// "Tiers"). **The only choice a user sees** — there is no method
/// picker; one method adapts internally, and this buys it more work per pixel.
///
/// # In plain terms
///
/// Normal spaces the samples along a streak about two pixels apart and draws
/// each streak straight. High halves the spacing (smoother long streaks) and
/// re-reads the motion field partway along each streak so a streak can *bend* —
/// which is what a spinning or swinging object's smear actually does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MbQuality {
    /// Straight streaks, samples ~2 px apart (the default).
    Normal,
    /// Curved streaks (the field is re-sampled along the trail) and samples
    /// ~1 px apart.
    High,
}

impl MbQuality {
    /// The kernel's integer code, so the CPU oracle and the WGSL uniform agree.
    pub fn code(self) -> i32 {
        match self {
            MbQuality::Normal => 0,
            MbQuality::High => 1,
        }
    }

    /// Pixels between adjacent taps along a streak — §4's `S = ceil(‖v‖ / 2)`
    /// adaptive-tap rule, with High halving the step.
    pub fn tap_spacing(self) -> f32 {
        match self {
            MbQuality::Normal => 2.0,
            MbQuality::High => 1.0,
        }
    }

    /// Whether the field is re-sampled partway along each streak (curved
    /// trails, §4's destination-flow fixed point applied per tap).
    pub fn curved(self) -> bool {
        matches!(self, MbQuality::High)
    }
}

/// The Matte key output view (docs/08 §3.21): the finished keyed picture,
/// or a diagnostic look at the screen matte the key derives. A per-op choice the
/// kernel and CPU reference branch on (identically) at the end. The integer codes
/// are the wire form the WGSL uniform reads: 0 Final, 1 Screen matte, 2 Status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatteKeyView {
    Final,
    /// The screen matte itself as greyscale (white kept, black keyed) — for
    /// seeing exactly what the key is holding out.
    ScreenMatte,
    /// A continuous heat view of the matte: greyscale, with the uncertain
    /// mid-tones tinted so at-risk edges and holes stand out.
    Status,
}

impl MatteKeyView {
    pub fn code(self) -> u32 {
        match self {
            MatteKeyView::Final => 0,
            MatteKeyView::ScreenMatte => 1,
            MatteKeyView::Status => 2,
        }
    }

    /// The view for a stored Choice index, clamped to the known set (unknown
    /// codes fall back to Final — a safe, non-diagnostic default).
    pub fn from_code(code: u32) -> Self {
        match code {
            1 => MatteKeyView::ScreenMatte,
            2 => MatteKeyView::Status,
            _ => MatteKeyView::Final,
        }
    }
}

/// How the Matte key recolours pixels where despill removed screen tint (docs/08
/// §3.21, Keylight's Replace method). Codes are the WGSL wire form: 0
/// Source, 1 Hard colour, 2 Soft colour, 3 None.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceMethod {
    /// Keep the original source colour (no colour replacement; alpha still keys).
    Source,
    HardColour,
    /// Blend in the replace colour scaled by the pixel's own brightness (the
    /// default — it settles into shading rather than reading as a flat patch).
    SoftColour,
    None,
}

impl ReplaceMethod {
    pub fn code(self) -> u32 {
        match self {
            ReplaceMethod::Source => 0,
            ReplaceMethod::HardColour => 1,
            ReplaceMethod::SoftColour => 2,
            ReplaceMethod::None => 3,
        }
    }

    /// The method for a stored Choice index, clamped to the known set (unknown
    /// codes fall back to Soft colour, the tasteful default).
    pub fn from_code(code: u32) -> Self {
        match code {
            0 => ReplaceMethod::Source,
            1 => ReplaceMethod::HardColour,
            3 => ReplaceMethod::None,
            _ => ReplaceMethod::SoftColour,
        }
    }
}

/// The Matte key's full resolved parameter bundle (docs/08 §3.21): the
/// Keylight-style colour-difference keyer, flattened to plain numbers that the CPU
/// reference ([`cpu::matte_key`](crate::fx::cpu::matte_key)) and the WGSL kernel
/// both read, so preview and export match op-for-op. Every field is
/// already unit-normalised by the resolve step; the maths derive the screen's
/// primary channel and reference from `key` identically on both paths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatteKeyParams {
    /// Which picture to output (Final / Screen matte / Status), as a wire code.
    pub view: u32,
    /// Scene-linear RGBA screen (key) colour; alpha ignored. Its largest channel
    /// picks the primary screen axis.
    pub key: [f32; 4],
    /// Screen gain (Keylight's Screen strength): scales the matte's fall-off. 1.0
    /// keys the exact screen to zero; > 1 keys more aggressively. `≥ 0`.
    pub gain: f32,
    /// Screen balance, 0..1: how the two non-screen channels are weighted into the
    /// reference the primary is measured against (0 = their min, 1 = their max,
    /// 0.5 = their average, the default).
    pub balance: f32,
    /// Despill bias (scene-linear RGBA, alpha ignored): shifts the reference the
    /// unspill clamps the primary down to. A neutral grey is a no-op.
    pub despill_bias: [f32; 4],
    /// Alpha bias (scene-linear RGBA, alpha ignored): shifts what colour counts as
    /// neutral for the matte. A neutral grey is a no-op.
    pub alpha_bias: [f32; 4],
    /// Despill amount, 0..1: fraction of the primary's screen excess pulled out of
    /// kept pixels (Keylight's screen despill).
    pub spill: f32,
    /// Clip black, 0..1: screen-matte values at/below this map to 0 (fully keyed).
    pub clip_black: f32,
    /// Clip white, 0..1: screen-matte values at/above this map to 1 (fully kept).
    pub clip_white: f32,
    /// Clip rollback, 0..1: pulls the clipped matte back toward the un-clipped
    /// matte, recovering fine edge detail the clips would erode (0 = full clip).
    pub clip_rollback: f32,
    /// Replace method wire code (0 Source, 1 Hard, 2 Soft, 3 None).
    pub replace_method: u32,
    /// Scene-linear RGBA replace colour used by the Hard/Soft replace methods.
    pub replace_colour: [f32; 4],
    /// Screen pre-blur radius in **raster** pixels: how far the picture
    /// the key is *judged from* is softened. The colour that comes out is still
    /// the sharp original. 0 is the neutral, and the whole stage is skipped.
    pub pre_blur: f32,
    /// Screen matte shrink (−) / grow (+) in **raster** pixels: a
    /// morphological march of the matte's edge, inward or outward. 0 is the
    /// neutral.
    pub shrink_grow: f32,
    /// Screen matte softness in **raster** pixels: a Gaussian blur of
    /// the matte, and only the matte. 0 is the neutral.
    pub softness: f32,
    /// Despot black, 0..1: how far an isolated dark speck is lifted to
    /// its neighbours. 0 is the neutral.
    pub despot_black: f32,
    /// Despot white, 0..1: how far an isolated bright speck is dropped
    /// to its neighbours. 0 is the neutral.
    pub despot_white: f32,
    /// 0..1, blended against the untouched premultiplied input; 0 is the identity.
    pub mix: f32,
}

impl MatteKeyParams {
    /// Whether any **spatial** stage is asked for — the one predicate
    /// both render paths branch on, so the fast pointwise kernel and the staged
    /// pipeline are chosen identically. The garbage masks are asked separately,
    /// because they come from the mask carriage rather than from these numbers.
    #[must_use]
    pub fn spatial(&self) -> bool {
        self.pre_blur > 0.0
            || self.shrink_grow != 0.0
            || self.softness > 0.0
            || self.despot_black > 0.0
            || self.despot_white > 0.0
    }
}

/// Resolve a layer's live stack at layer time `lt` for a raster whose
/// diagonal is `diag_px` pixels; `px_scale` is raster pixels per comp pixel
/// (the §2.3 preview-resolution factor — 1.0 at full resolution), which
/// converts px@comp parameters exactly as `diag_px` converts % diag ones.
/// `markers` is the layer's §1.4 marker context ([`MarkerContext::for_layer`],
/// or [`MarkerContext::NONE`] where no comp is in play), consumed by the
/// marker-driven modes (Flash's Trigger and Strobe, §3.7). Placeholders,
/// unknown names and bypassed effects resolve to nothing (they render as
/// identity, docs/03 §8).
pub fn resolve_stack(
    effects: &[EffectInstance],
    lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
) -> ResolvedStack {
    // The same walk, handed one time for every effect: when `sample_lt ==
    // frame_lt` the temporal branch cannot fire, so this is the plain resolve.
    resolve_stack_temporal_named(
        effects,
        ResolvedDrivers::NONE,
        lt,
        lt,
        diag_px,
        px_scale,
        markers,
        context,
    )
    .1
}

/// Resolve a layer's live stack for a held/sub-frame re-render (docs/impl/
/// temporal-rerender.md §5): an effect flagged `sample_temporally == false`
/// resolves at the true frame time `frame_lt` (so a particle system or other
/// costly/stochastic effect is not re-run per held sample), while every other
/// effect resolves at the held/sample time `sample_lt`. When `sample_lt ==
/// frame_lt` this is byte-identical to [`resolve_stack`], so an ordinary
/// (non-temporal) render is unchanged — the two share one walk, differing only
/// in which layer time each effect is handed.
pub fn resolve_stack_temporal(
    effects: &[EffectInstance],
    sample_lt: f64,
    frame_lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
) -> ResolvedStack {
    resolve_stack_temporal_named(
        effects,
        ResolvedDrivers::NONE,
        sample_lt,
        frame_lt,
        diag_px,
        px_scale,
        markers,
        context,
    )
    .1
}

/// [`resolve_stack_temporal`] with the id of the effect instance behind each
/// op, 1:1 and in order with `ops`.
///
/// **Why the ids matter.** The render-time indicator has to land a measured
/// millisecond on the right row of the effect stack, and the mapping cannot be
/// reconstructed afterwards by filtering the effect list, because the walk also
/// drops placeholders, unknown names and the orchestration-only effects. So the
/// one walk that knows both answers reports both, and everything else stays 1:1
/// by construction.
///
/// `drivers` is the layer's driver graph, already evaluated at this frame
/// ([`resolve_drivers`](crate::fx::drivers::resolve_drivers)): a parameter a wire feeds
/// takes the wire's value instead of its own keyframes, substituted here, before
/// anything packs into a uniform. [`ResolvedDrivers::NONE`] is
/// every layer that has never opened the Graph panel.
#[allow(clippy::too_many_arguments)]
pub fn resolve_stack_temporal_named(
    effects: &[EffectInstance],
    drivers: &ResolvedDrivers,
    sample_lt: f64,
    frame_lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
) -> (Vec<Uuid>, ResolvedStack) {
    resolve_effects_temporal_named(
        effects, drivers, sample_lt, frame_lt, diag_px, px_scale, markers, context,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_effects_temporal_named<'a>(
    effects: impl IntoIterator<Item = &'a EffectInstance>,
    drivers: &ResolvedDrivers,
    sample_lt: f64,
    frame_lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
) -> (Vec<Uuid>, ResolvedStack) {
    let mut ids = Vec::new();
    let mut out = ResolvedStack::new();
    // Built-ins and the plugins that registered at run time — the
    // catalogue answers for both, and a lookup that misses resolves to nothing
    // either way. A Placeholder is excluded by name: it is a name this build
    // does not know, and asking the catalogue for it would be asking whether
    // some unrelated effect happens to share it.
    for e in effects.into_iter().filter(|e| {
        e.enabled
            && matches!(
                e.effect.namespace,
                EffectNamespace::Builtin | EffectNamespace::Ofx | EffectNamespace::Lfx
            )
    }) {
        let lt = if e.sample_temporally {
            sample_lt
        } else {
            frame_lt
        };
        // Every built-in is looked up in the catalogue and resolved by the one
        // generic loop below (docs/impl/effect-registry.md §6); a name this
        // build does not know resolves to nothing, which is how an unknown
        // effect stays an inert placeholder. The arena's own op order
        // *is* the stack order, so there is no second list to keep in step.
        // The catalogue, then the layer styles: a style resolves through
        // this very walk, so the lookup asks for "the definition of this name"
        // rather than picking a list (`fx::def`).
        if let Some(def) = super::builtins::def(&e.effect.match_name) {
            // An orchestration-only effect (Posterize time, Accumulation motion
            // blur) resolves to nothing at all: it changes *what time* the layers
            // it covers render at, which the frame walk reads straight off the
            // instance, and it has no per-pixel op to order among the others.
            // Skipping it here leaves it no op, no bag, and no id in the
            // indicator's list.
            if !def.is_image_op() {
                continue;
            }
            resolve_into_arena(
                def,
                e,
                NodeRef::Effect(e.id),
                lt,
                diag_px,
                px_scale,
                markers,
                &mut out,
                context.clone(),
                drivers,
            );
            ids.push(e.id);
        }
    }
    (ids, out)
}

/// One instance's rows resolved on their own, whether or not it makes a
/// picture.
///
/// [`resolve_stack_temporal_named`] skips an entry that answers
/// `is_image_op() == false`, which is right for a layer stack and wrong for a
/// node graph's Merge and Switch (docs/impl/node-graph-comp.md §2.3): the walk
/// realises those two with the compositor rather than a kernel, and their Mode,
/// Opacity and Index still keyframe, express and take a driver wire like any
/// row. This is the walk that reads them - the same one, entered at the
/// instance rather than at the stack, so there is no second set of rules for a
/// node graph's numbers.
///
/// An empty stack for a name this build does not know, which renders as the
/// row's default.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn resolve_instance(
    e: &EffectInstance,
    drivers: &ResolvedDrivers,
    lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
) -> ResolvedStack {
    let mut out = ResolvedStack::new();
    if let Some(def) = super::builtins::def(&e.effect.match_name) {
        resolve_into_arena(
            def,
            e,
            NodeRef::Effect(e.id),
            lt,
            diag_px,
            px_scale,
            markers,
            &mut out,
            context,
            drivers,
        );
    }
    out
}

/// A parameter's **hard** range in schema space — the bounds docs/08 §1.2 says
/// typing may not exceed, either side `None` where the parameter is one-sided
/// or unbounded.
///
/// The three numeric kinds are the whole of it. A Slider's `range` *is* its
/// hard range (there is no picture past a wipe's ends), an Angle is
/// deliberately unbounded so it can turn, and a Colour declares a per-channel
/// **edit** range rather than a bound, so none of them is clamped here.
#[must_use]
pub fn hard_range(kind: &ParamKind) -> (Option<f64>, Option<f64>) {
    match kind {
        ParamKind::Float { hard, .. } => *hard,
        ParamKind::Slider { range, .. } => (Some(range.0), Some(range.1)),
        #[allow(clippy::cast_precision_loss)]
        ParamKind::Int { hard, .. } => (hard.0.map(|v| v as f64), hard.1.map(|v| v as f64)),
        _ => (None, None),
    }
}

const MOST: f64 = 1e10;
const MOST_ALONG_A_WIRE: f64 = f32::MAX as f64;
const MOST_LIGHT: f64 = 65_504.0;

fn finite(v: f64, most: f64) -> f64 {
    if v.is_nan() {
        return 0.0;
    }
    v.clamp(-most, most)
}

fn near_hard_range(p: &ParamSchema, v: f64) -> f64 {
    match hard_range(&p.kind) {
        (Some(lo), Some(hi)) if hi > lo => finite(v, MOST).clamp(lo - (hi - lo), hi + (hi - lo)),
        _ => v,
    }
}

pub(crate) fn within_hard_range(p: &ParamSchema, v: f64) -> f64 {
    let (lo, hi) = hard_range(&p.kind);
    if p.unit == Unit::Degrees && lo == Some(-3600.0) && hi == Some(3600.0) && v.is_finite() {
        return if v.abs() > 3600.0 { v % 360.0 } else { v };
    }
    // `max`/`min` rather than `clamp`, which panics on a reversed pair
    // (14-ENGINEERING-RULES §4: no panics in an engine crate, even for
    // a schema that could only be wrong by hand).
    v.max(lo.unwrap_or(f64::NEG_INFINITY))
        .min(hi.unwrap_or(f64::INFINITY))
}

/// Evaluate every parameter a migrated effect declares into the stack's arena
/// (docs/impl/effect-registry.md §3, step 1).
///
/// No effect has resolve code of its own: the clamps, the `exp2` and the hue
/// matrix sit in the effect's `packed` method, called once at dispatch by
/// whichever of the two render paths is running.
///
/// The bag carries **schema-space** numbers — Saturation 100 means 100 per
/// cent, not a factor of 1 — because that is what the effect's typed reader and
/// its declared default are written in. Only two conversions happen here, and
/// both are about *rasters* rather than about the effect:
///
/// - `Px` is px@comp on the way in (docs/08 §2.3 forbids anything else), so it
///   is multiplied by `px_scale` to reach the raster in play. Every distance
///   a built-in declares is this.
/// - `PctDiag` would become `v / 100 × diag_px` (the caller has already scaled
///   `diag_px` by the preview factor). No built-in parameter declares it any
///   more; the arm stays so the enum resolves completely.
///
/// Both are what [`ResolvedStack::rescale_spatial`] moves again if the stack is
/// later reused at another size.
///
/// After the declared parameters comes the one thing the declaration cannot
/// carry: values derived from layer time, the marker context or a whole
/// keyframed track ([`EffectDef::resolve_derived`]). Almost every effect
/// pushes nothing there.
///
/// **A driven parameter never reads its keyframes.** A wire from a driver into
/// a socket substitutes here — after the property would have been evaluated,
/// before the raster conversion and before anything packs — so a driven number
/// travels through the identical `Unit` arm a typed one does, and the kernels
/// cannot tell the two apart. This is also the one walk drivers
/// themselves resolve through, `node` naming which of the two they are.
///
/// **And a driven number is held to the same hard range a typed one is**, as
/// is an expression's answer. It is clamped *here* because this is the walk
/// **both** the preview and the export take, so the two clamp identically by
/// construction. On an **effect's** sockets only — see the comment at the
/// substitution for why a driver's own row is left alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_into_arena(
    def: &'static dyn EffectDef,
    e: &EffectInstance,
    node: NodeRef,
    lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    bags: &mut ResolvedStack,
    context: Arc<ExpressionContext>,
    drivers: &ResolvedDrivers,
) {
    bags.begin_at(def, e.id, lt);
    // The rows this *instance* declares beyond its schema's — a shader's own
    // uniforms (docs/impl/custom-shader.md §1.5), and nothing at all for every
    // other effect. They resolve through the identical loop below, which is
    // what makes a derived parameter animate, rescale and cache exactly as a
    // declared one does; the arena is told about them so that
    // [`ResolvedStack::rescale_spatial`] can move the spatial ones too.
    let derived = def.derived(e);
    bags.set_derived(derived);
    bags.reserve(def.schema().params.len() + derived.len());
    let rows = super::rows::Rows::of(&e.params);
    let float_of = |id: &str| -> Option<(f64, bool)> {
        match rows.value(id)? {
            EffectValue::Float(p) => {
                let written = p.animation.has_expression();
                Some((p.value_in(lt, &context), written))
            }
            _ => None,
        }
    };
    let lens = super::optics::state::driven_rows(def, e, &context);
    let mut wired: Vec<(&str, f64)> = Vec::new();
    for p in def.schema().params.iter().chain(derived) {
        let from_lens = lens.iter().find(|(id, _)| *id == p.id).map(|(_, v)| *v);
        let driven = if drivers.is_empty() {
            None
        } else {
            drivers.param(node, ParamId::new(p.id))
        };
        // The driven *number*, held to the declared hard range. The
        // `Value` above stays unclamped for the Colour arm, whose range is a
        // per-channel edit range rather than a hard bound.
        //
        // **An effect's parameters only.** A hard bound is a statement about
        // what a *kernel* was written for; a driver's own sockets exist to be
        // fed arbitrary numbers by the wire before them — Remap's whole job is
        // to take a wide number and narrow it, and a Remap that could not see
        // past its input slider would be a Remap that cannot remap. Nothing
        // escapes: a chain of drivers ends at an effect socket, and that is
        // where the clamp is.
        let number = driven
            .map(|v| f64::from(v.as_f32()))
            .or(from_lens)
            .or_else(|| {
                float_of(p.id)
                    .map(|(v, _)| v)
                    .filter(|_| matches!(p.kind, ParamKind::Seed))
            });
        let driven_num = number.map(|v| {
            if matches!(node, NodeRef::Effect(_)) {
                within_hard_range(p, v)
            } else {
                v
            }
        });
        if let Some(v) = driven_num {
            wired.push((p.id, v));
        }
        let own = || {
            let (v, written) = float_of(p.id)?;
            let held = written && matches!(node, NodeRef::Effect(_));
            Some(match (held, node) {
                (true, _) => within_hard_range(p, v),
                (false, NodeRef::Effect(_)) => near_hard_range(p, v),
                _ => v,
            })
        };
        // A number the instance does not carry reads its declared default: a
        // project saved before the parameter existed simply renders.
        let (most, most_light) = match node {
            NodeRef::Effect(_) => (MOST, MOST_LIGHT),
            _ => (MOST_ALONG_A_WIRE, MOST_ALONG_A_WIRE),
        };
        let spatial = |v: f64| -> f32 {
            let v = finite(v, most) as f32;
            match p.unit {
                Unit::PctDiag => v / 100.0 * diag_px,
                Unit::Px => v * px_scale,
                // Everything else is a number the raster does not move:
                // a share, an angle, a duration, and — until the catalogue
                // test catches it — an undeclared unit, which must render
                // rather than fault (14-ENGINEERING-RULES §4).
                Unit::Unset
                | Unit::Raw
                | Unit::Percent
                | Unit::Degrees
                | Unit::Seconds
                | Unit::Frames
                | Unit::PerSecond
                | Unit::FrameWidth
                | Unit::FrameHeight => v,
            }
        };
        let value = match p.kind {
            // A Slider is a Float with a closed range: the kind is the
            // control, so it resolves through exactly the Float path and an
            // adopting parameter's output cannot move.
            ParamKind::Float { default, .. }
            | ParamKind::Slider { default, .. }
            | ParamKind::Angle { default, .. } => {
                Value::Float(spatial(driven_num.or_else(own).unwrap_or(default)))
            }
            ParamKind::Int { default, .. } => Value::Int(
                driven_num
                    .or_else(own)
                    .map_or(default as i32, |v| finite(v, most).round() as i32),
            ),
            ParamKind::Bool { default } => Value::Bool(
                from_lens
                    .map(|v| v != 0.0)
                    .or_else(|| match rows.value(p.id)? {
                        EffectValue::Bool(on) => Some(*on),
                        _ => None,
                    })
                    .unwrap_or(default),
            ),
            ParamKind::Choice { default, .. } => {
                Value::Choice(match (from_lens, rows.value(p.id)) {
                    (Some(v), _) => v as u32,
                    (None, Some(EffectValue::Choice(crate::oklab::PROJECT)))
                        if p.id == "colour_mixing" =>
                    {
                        context.document.colour_mixing.min(crate::oklab::RGB) + 1
                    }
                    (None, Some(EffectValue::Choice(c))) => *c,
                    _ => default,
                })
            }
            ParamKind::Colour { default, .. } => match driven {
                // A colour socket takes a colour and nothing else;
                // a wire of any other type was refused at commit, and a stale
                // one falls through to the stored keyframes rather than
                // painting a number.
                Some(Value::Colour(c)) => {
                    Value::Colour(c.map(|c| finite(f64::from(c), most_light) as f32))
                }
                _ => Value::Colour(
                    e.colour_in(p.id, lt, &context)
                        .unwrap_or(default)
                        .map(|c| finite(c, most_light) as f32),
                ),
            },
            ParamKind::Seed => Value::Int(
                driven_num
                    .map(crate::model::EffectParam::whole_seed)
                    .or_else(|| e.seed_at(p.id, lt))
                    .map_or(0, |s| s as i32),
            ),
            // A File slot, a Layer binding and a mask's geometry are decided by
            // the *caller*, which is the only thing that knows which cube
            // loaded, which layer was rendered or which masks the layer carries
            // (docs/impl/layer-input.md); they are threaded beside the op as an
            // aux slot instead (docs/impl/effect-registry.md
            // §2.5a), so the bag deliberately carries nothing for them. An
            // effect declaring one must declare the list it consumes:
            // `a_side_table_effect_declares_the_list_it_consumes` in
            // lumit-render fails the moment one does not, and a silent default
            // here would be a picture quietly rendering without its LUT.
            //
            // An **Action** skips for a stronger reason still: those
            // three carry their payload beside the op, and a button carries
            // nothing anywhere. It is not a value, so it is not in the bag,
            // and so it is not in the frame key either — pressing Analyse
            // renames no frame.
            //
            // A **clip reference** skips for the File slot's reason: which
            // clip is meant is a question for the host that reads the sound
            // (docs/impl/audio-nodes.md §2), not a number a kernel reads.
            ParamKind::File { .. }
            | ParamKind::ColourName { .. }
            | ParamKind::Layer { .. }
            | ParamKind::Clip
            | ParamKind::MaskPath { .. }
            | ParamKind::Action => continue,
            // A curve is small enough to ride in the bag itself, so
            // unlike the three above it needs no slot beside the op. It does
            // not animate, so there is nothing to evaluate at `lt` — only the
            // straightening every read applies.
            ParamKind::Curve { default } => Value::Curve(match rows.value(p.id) {
                Some(EffectValue::Curve(points)) => CurvePoints::sanitised(points),
                // A project saved before the row existed has no entry, and the
                // declared shape is what it would have been given —
                // never the diagonal, which for an over-life curve is a
                // different picture.
                _ => CurvePoints::sanitised(default),
            }),
            ParamKind::Shape => Value::Shape(match rows.value(p.id) {
                Some(EffectValue::Shape(points)) => shape_points::ShapePoints::sanitised(points),
                _ => shape_points::ShapePoints::EMPTY,
            }),
            // Stops ride in the bag as a curve's points do.
            ParamKind::Gradient { .. } => Value::Gradient(match rows.value(p.id) {
                Some(EffectValue::Gradient(ramp)) => {
                    colour_stops::ColourStops::of(ramp, lt, context.document.colour_mixing)
                }
                _ => colour_stops::ColourStops::EMPTY,
            }),
            // A text is short enough to ride in the bag too. It does not
            // animate, so it is only cut to the cap.
            ParamKind::Text { default } => Value::Text(ShortText::new(match rows.value(p.id) {
                Some(EffectValue::Text(text)) => text,
                _ => default,
            })),
        };
        bags.push(ParamId::new(p.id), value);
    }
    // A derivation reads the instance's own rows, so a wired one is handed
    // the number its wire holds, as the bag was.
    let held;
    let e = if wired.is_empty() {
        e
    } else {
        let mut copy = e.clone();
        for p in &mut copy.params {
            if let Some((_, v)) = wired.iter().find(|(id, _)| p.id == *id) {
                p.hold(*v);
            }
        }
        held = copy;
        &held
    };
    let _on = crate::expression::OnLayer::at(context.clone(), lt);
    def.resolve_derived(
        &ResolveCx {
            inst: e,
            lt,
            diag_px,
            px_scale,
            markers,
            context,
        },
        &mut |id, value| {
            let value = match value {
                Value::Float(v) if matches!(node, NodeRef::Effect(_)) => {
                    Value::Float(finite(f64::from(v), MOST) as f32)
                }
                Value::Vec4(v) if matches!(node, NodeRef::Effect(_)) => {
                    Value::Vec4(v.map(|v| finite(f64::from(v), MOST) as f32))
                }
                other => other,
            };
            bags.push(id, value);
        },
    );
}
