//! Effects that show their own input at another moment: Timewarp, and Jolt's
//! time jolts.
//!
//! The input is the layer as the effects above this one leave it, or on an
//! adjustment layer the composite below. The render builds it again at the
//! layer times [`OwnMoments`] names and hands the pictures to the effect as its
//! layer pictures, first moment first. The planner fetches footage for the same
//! moments and the frame key reads them, all from [`stack_own_moments`], so the
//! three can never disagree about which moments they are.

use crate::fx::effects::film_strip;
use crate::fx::registry::EffectDef;
use crate::group::retime::{GroupClocks, Moment};
use crate::model::{EffectInstance, EffectNamespace};

#[derive(Debug, Clone, PartialEq)]
pub struct OwnMoments {
    /// The first moment, layer time in seconds.
    pub a: f64,
    /// A second moment and how far towards it the picture sits, 0 to 1. For an
    /// effect that mixes or interpolates between two frames.
    pub b: Option<(f64, f32)>,
    pub more: Vec<f64>,
}

impl OwnMoments {
    #[must_use]
    pub fn times(&self) -> Vec<f64> {
        std::iter::once(self.a)
            .chain(self.b.map(|(b, _)| b))
            .chain(self.more.iter().copied())
            .collect()
    }
}

/// The first live effect in `effects` that shows its input at other moments,
/// its index in `effects` and those moments at layer time `lt`, with the
/// layer's markers and the comp's rate in `markers`. `None` when the
/// stack is switched off or has none, which is nearly every stack, and on a
/// frame where that effect shows the frame itself. One such effect a stack: a
/// second one shows its input at the frame's own time.
#[must_use]
pub fn stack_own_moments(
    owner: uuid::Uuid,
    effects: &[EffectInstance],
    fx_on: bool,
    lt: f64,
    markers: &crate::fx::markers::MarkerContext,
) -> Option<(usize, OwnMoments)> {
    if !fx_on {
        return None;
    }
    let (i, e, def) = effects.iter().enumerate().find_map(|(i, e)| {
        let def = shown_by(e, owner).filter(|_| !film_strip::live(e))?;
        Some((i, e, def))
    })?;
    let e = &*crate::comp_graph::time::settled_on_layer(e, lt);
    def.own_moments(e, lt, markers).map(|m| (i, m))
}

#[must_use]
pub(crate) fn shown_by(e: &EffectInstance, owner: uuid::Uuid) -> Option<&'static dyn EffectDef> {
    if !e.enabled || e.effect.namespace != EffectNamespace::Builtin {
        return None;
    }
    crate::fx::builtins::def(&e.effect.match_name).filter(|def| def.wants_own_moments(e, owner))
}

/// Whether an op of `def` takes a slot in its layer's list of layer pictures:
/// it has a Layer row of its own, or it shows its own input at other moments.
/// The one predicate the draw builder fills the list by and the op walk reads
/// it by, so the two stay one for one.
#[must_use]
pub fn takes_layer_pictures(def: &dyn EffectDef) -> bool {
    def.schema().layer_input().is_some() || def.shows_own_moments()
}

/// The moments `layer` of `comp` is built again at for an effect on it that
/// shows its own input at other moments, on the clock of the groups round it.
/// Empty for nearly every layer, one out of its span, and an adjustment layer.
#[must_use]
pub fn own_moments_at(
    doc: &crate::model::Document,
    comp: &crate::model::Composition,
    clocks: &GroupClocks<'_>,
    layer: &crate::model::Layer,
    at: &Moment,
    frame: f64,
) -> Vec<Moment> {
    if !clocks.in_span_at(layer, at) {
        return Vec::new();
    }
    let start = layer.start_offset.0.to_f64();
    let lt = clocks.local_time_at(layer, at);
    let on = clocks.on(layer.id, frame).or(at.on);
    let layer = &*crate::grade::groups::seen_at(doc, layer, lt);
    if layer.is_adjustment() {
        return Vec::new();
    }
    let markers = crate::fx::markers::MarkerContext::for_layer(comp, layer);
    let _on = crate::expression::OnLayer::of(layer, lt);
    stack_own_moments(layer.id, &layer.effects, layer.switches.fx, lt, &markers).map_or_else(
        Vec::new,
        |(_, m)| {
            let on_clock = |at: f64| Moment {
                time: at + start,
                on,
            };
            m.times().into_iter().map(on_clock).collect()
        },
    )
}
