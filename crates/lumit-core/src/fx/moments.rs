//! Effects that show their own input at another moment: Timewarp, Jolt's
//! time jolts and Film strip.
//!
//! The input is the layer as the effects above this one leave it, or on an
//! adjustment layer the composite below. The render builds it again at the
//! layer times [`OwnMoments`] names and hands the pictures to the effect as its
//! layer pictures, first moment first. The planner fetches footage for the same
//! moments and the frame key reads them, all from [`stack_own_moments`], so the
//! three can never disagree about which moments they are.

use crate::fx::effects::film_strip;
use crate::fx::follow;
use crate::fx::registry::EffectDef;
use crate::group::retime::{GroupClocks, Moment, On};
use crate::model::{Composition, Document, EffectInstance, EffectNamespace, Layer};
use crate::planes::sources::wearing;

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
        if !e.enabled || e.effect.namespace != EffectNamespace::Builtin {
            return None;
        }
        let def = crate::fx::builtins::def(&e.effect.match_name)?;
        let shows = def.wants_own_moments(e, owner) && !film_strip::live(e);
        shows.then_some((i, e, def))
    })?;
    let e = &*crate::comp_graph::time::settled_on_layer(e, lt);
    def.own_moments(e, lt, markers).map(|m| (i, m))
}

#[must_use]
pub fn effect_own_moments(
    layer: &Layer,
    i: usize,
    lt: f64,
    markers: &crate::fx::markers::MarkerContext,
) -> Option<OwnMoments> {
    let (effects, on) = (&layer.effects, layer.switches.fx);
    if let Some(e) = effects.get(i).filter(|e| film_strip::live(e)) {
        let e = &*crate::comp_graph::time::settled_on_layer(e, lt);
        return film_strip::FilmStripDef
            .own_moments(e, lt, markers)
            .filter(|_| on);
    }
    stack_own_moments(layer.id, effects, on, lt, markers)
        .filter(|(at, _)| *at == i)
        .map(|(_, m)| m)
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
/// Empty for nearly every layer, and for one out of its span now.
#[must_use]
pub fn own_moments_at(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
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
    let markers = crate::fx::markers::MarkerContext::for_layer(comp, layer);
    let _on = crate::expression::OnLayer::of(layer, lt);
    let mut out = stack_own_moments(layer.id, &layer.effects, layer.switches.fx, lt, &markers)
        .map_or_else(Vec::new, |(_, m)| {
            let on_clock = |at: f64| Moment {
                time: at + start,
                on,
            };
            m.times().into_iter().map(on_clock).collect()
        });
    if film_strip::on(layer) {
        let stack = Stack {
            doc,
            comp,
            clocks,
            frame,
            on,
        };
        stack.reach(&mut out, layer, at, 0);
    }
    out
}

struct Stack<'a> {
    doc: &'a Document,
    comp: &'a Composition,
    clocks: &'a GroupClocks<'a>,
    frame: f64,
    on: Option<On>,
}

impl Stack<'_> {
    fn reach(&self, out: &mut Vec<Moment>, layer: &Layer, at: &Moment, strips: u8) {
        let lt = self.clocks.local_time_at(layer, at);
        let start = layer.start_offset.0.to_f64();
        let markers = crate::fx::markers::MarkerContext::for_layer(self.comp, layer);
        let _on = crate::expression::OnLayer::of(layer, lt);
        for (i, e) in layer.effects.iter().enumerate() {
            let strips = strips + u8::from(film_strip::live(e));
            if strips > film_strip::DEEPEST {
                continue;
            }
            let Some(own) = effect_own_moments(layer, i, lt, &markers) else {
                continue;
            };
            let times = own.times().into_iter().map(|time| Moment {
                time: time + start,
                on: self.on,
            });
            let mut above = layer.clone();
            above.effects.truncate(i);
            if let Some(clip) = wearing(layer, e.id) {
                let same = |id| wearing(layer, id).is_none_or(|c| c.id == clip.id);
                above.effects.retain(|e| same(e.id));
            }
            self.then(out, &above, times, strips);
        }
        if let Some((i, how)) = follow::split(self.doc, layer) {
            let (doc, comp) = (self.doc, self.comp);
            let times = follow::times(doc, comp, self.clocks, layer, at.time, self.frame);
            let inner = follow::inner(layer, i, how);
            self.then(out, &inner, times.into_iter(), strips);
        }
    }

    fn then(
        &self,
        out: &mut Vec<Moment>,
        above: &Layer,
        times: impl Iterator<Item = Moment>,
        strips: u8,
    ) {
        for at in times {
            if !out.contains(&at) {
                out.push(at);
            }
            self.reach(out, above, &at, strips);
        }
    }
}
