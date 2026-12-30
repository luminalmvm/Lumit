use std::borrow::Cow;

use uuid::Uuid;

use crate::expression::OnLayer;
use crate::fx::effects::film_strip::{self, FilmStripDef};
use crate::fx::effects::grade_group::{group_of, part_of};
use crate::fx::follow::{self, Follow};
use crate::fx::markers::MarkerContext;
use crate::fx::moments::{shown_by, stack_own_moments};
use crate::fx::registry::EffectDef;
use crate::grade::groups;
use crate::group::order::GroupOrder;
use crate::group::retime::{GroupClocks, Moment};
use crate::model::{
    BlendMode, Composition, Document, EffectInstance, EffectNamespace, Layer, LayerKind,
};
use crate::sequence::{shown_at, transition, Clip, ClipSource, Shown};
use crate::time::{on_grid, Rational};

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub at: f64,
    pub adjusts: bool,
    pub film: bool,
    effect: Uuid,
    layer: Uuid,
    clip: Option<Uuid>,
}

#[must_use]
pub fn wears(doc: &Document, layer: &Layer) -> bool {
    let any = |fx: &[EffectInstance], apart: bool| {
        let live = |e: &EffectInstance| match apart {
            true => shown_by(e, layer.id).is_some(),
            false => film_strip::live(e),
        };
        let shared = |e: &EffectInstance| {
            let group = group_of(e).and_then(|id| groups::group(doc, id));
            group.is_some_and(|g| g.part(part_of(e)).iter().any(live))
        };
        fx.iter().any(|e| live(e) || shared(e))
    };
    layer.switches.fx
        && (any(&layer.effects, layer.is_adjustment())
            || matches!(&layer.kind, LayerKind::Sequence { clips }
                if clips.iter().any(|c| any(&c.effects, true))))
}

#[must_use]
pub fn on_own_clock<'c>(
    comp: &'c Composition,
    clocks: &GroupClocks<'_>,
    layer: Uuid,
    at: &Moment,
) -> (Cow<'c, Composition>, f64) {
    let on = clocks.on(layer, 0.0).or(at.on);
    (clocks.on_clock(comp, on), clocks.comp_time_at(layer, at))
}

#[must_use]
pub fn held_back(doc: &Document, layer: &Layer, clocks: &GroupClocks<'_>, t: f64) -> f64 {
    let lt = clocks.local_time(layer, t);
    match follow::split(doc, layer) {
        Some((_, Follow::Hold)) => crate::fx::temporal::effect_time_on(layer, lt) - lt,
        _ => 0.0,
    }
}

#[must_use]
pub fn drawn(doc: &Document, comp: &Composition, layer: &Layer, t: f64) -> Vec<(Uuid, f64)> {
    let mut reach = Reach {
        doc,
        comp,
        clocks: GroupClocks::new(comp),
        seen: Vec::new(),
        out: Vec::new(),
    };
    if wears(doc, layer) && layer.occupies_time(t) {
        let lt = reach.clocks.local_time(layer, t);
        reach.from(&groups::seen_at(doc, layer, lt), t);
    }
    reach.out
}

struct Reach<'a> {
    doc: &'a Document,
    comp: &'a Composition,
    clocks: GroupClocks<'a>,
    seen: Vec<(usize, u64)>,
    out: Vec<(Uuid, f64)>,
}

impl Reach<'_> {
    fn from(&mut self, layer: &Layer, t: f64) {
        let known = (layer.effects.len(), t.to_bits());
        let shows = |e: &&EffectInstance| shown_by(e, layer.id).is_some();
        if !layer.effects.iter().any(|e| shows(&e)) || self.seen.contains(&known) {
            return;
        }
        self.seen.push(known);
        let (doc, comp) = (self.doc, self.comp);
        let lt = self.clocks.local_time(layer, t);
        let _on = OnLayer::of(layer, lt);
        let split = follow::split(doc, layer);
        let held = matches!(split, Some((_, Follow::Hold)));
        if !held {
            for e in layer.effects.iter().filter(shows) {
                if !self.out.contains(&(e.id, t)) {
                    self.out.push((e.id, t));
                }
            }
        }
        if let Some((i, how)) = split {
            let above = follow::inner(layer, i, how);
            for at in follow::times(doc, comp, &self.clocks, layer, t, t) {
                self.from(&above, at.time);
            }
        }
        let markers = MarkerContext::for_layer(comp, layer);
        let own = stack_own_moments(layer.id, &layer.effects, layer.switches.fx, lt, &markers);
        let start = layer.start_offset.0.to_f64();
        if let Some((i, own)) = own.filter(|_| !held && !layer.is_adjustment()) {
            let above = follow::inner(layer, i, Follow::Moments);
            for at in own.times() {
                self.from(&above, at + start);
            }
        }
    }
}

fn dissolves(doc: &Document, layer: &Layer, clip: &Clip, lt: f64) -> bool {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return false;
    };
    matches!(shown_at(clips, lt), Shown::Two { outgoing, incoming, .. }
        if (outgoing.id == clip.id || incoming.id == clip.id)
            && transition::drawn_apart(doc, layer, outgoing, incoming))
}

fn holding<'a>(doc: &Document, layer: &'a Layer, effect: Uuid, lt: f64) -> Option<&'a Clip> {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    let holds = |c: &&Clip| {
        c.effects.iter().any(|e| e.id == effect)
            || groups::holder(doc, &c.effects, effect).is_some()
    };
    let shown = clips.playing(lt).find(holds);
    shown.or_else(|| clips.iter().find(holds))
}

#[must_use]
pub fn of(doc: &Document, comp: &Composition, layer: &Layer, effect: Uuid, t: f64) -> Vec<Cell> {
    let lt = GroupClocks::new(comp).local_time(layer, t);
    let start = layer.start_offset.0;
    let clip = holding(doc, layer, effect, lt);
    let worn = layer.effects.iter().any(|e| e.id == effect);
    let stack = match clip.filter(|_| !worn) {
        Some(clip) => transition::stack_of(doc, layer, clip),
        None => Cow::Owned(groups::expanded(doc, &layer.effects, start)),
    };
    let Some(e) = stack.iter().find(|e| e.id == effect && layer.switches.fx) else {
        return Vec::new();
    };
    let _on = OnLayer::of(layer, lt);
    let markers = MarkerContext::for_layer(comp, layer);
    let film = film_strip::live(e);
    let own = if film {
        let e = &*crate::comp_graph::time::settled_on_layer(e, lt);
        FilmStripDef.own_moments(e, lt, &markers)
    } else {
        let own = stack_own_moments(layer.id, &stack, true, lt, &markers);
        let own = own.filter(|(i, _)| stack.get(*i).is_some_and(|e| e.id == effect));
        own.map(|(_, own)| own).filter(|own| match clip {
            _ if groups::seen_at(doc, layer, lt).is_adjustment() => true,
            Some(clip) if !worn => {
                let mut times = own.times().into_iter().chain([lt]);
                times.any(|at| dissolves(doc, layer, clip, at))
            }
            _ => false,
        })
    };
    let cell = |at: f64| Cell {
        at: on_grid(at + start.to_f64()),
        adjusts: match clip {
            Some(clip) if !layer.is_adjustment() => clip.source == ClipSource::Adjustment,
            _ => groups::seen_at(doc, layer, at).is_adjustment(),
        },
        film,
        effect,
        layer: layer.id,
        clip: clip.map(|c| c.id),
    };
    own.map_or_else(Vec::new, |own| own.times().into_iter().map(cell).collect())
}

impl Cell {
    #[must_use]
    pub fn name(&self) -> u128 {
        let mut h = blake3::Hasher::new();
        for id in [self.effect, self.layer, self.clip.unwrap_or_default()] {
            h.update(id.as_bytes());
        }
        h.update(&self.at.to_bits().to_le_bytes());
        let mut name = [0u8; 16];
        name.copy_from_slice(&h.finalize().as_bytes()[..16]);
        u128::from_le_bytes(name)
    }

    #[must_use]
    pub fn seen(&self, doc: &Document, comp: &Composition) -> Composition {
        let mut seen = comp.clone();
        let own = comp.layers.iter().position(|l| l.id == self.layer);
        for group in seen.groups.iter_mut().filter(|_| !self.adjusts) {
            group.effects.clear();
            group.pass_through = true;
        }
        let mut end = comp.layers.len();
        for (span, group) in GroupOrder::live_spans(comp) {
            let around = own.is_some_and(|own| (span.start..span.end).contains(&own));
            if self.adjusts && around && !group.pass_through {
                end = end.min(span.end);
                let apart = seen.groups.iter_mut().filter(|group| group.id == span.id);
                apart.for_each(|group| group.effects.clear());
            }
        }
        for (i, l) in seen.layers.iter_mut().enumerate() {
            if own == Some(i) {
                *l = self.cut(doc, l);
                continue;
            }
            l.switches.visible &= match l.kind {
                LayerKind::Camera { .. } | LayerKind::Light { .. } => true,
                LayerKind::Null => self.adjusts,
                _ => self.adjusts && own.is_some_and(|own| own < i && i < end),
            };
            l.switches.solo &= self.adjusts;
        }
        seen
    }

    #[must_use]
    pub fn alone(&self, mut seen: Composition) -> Composition {
        for l in &mut seen.layers {
            if l.id != self.layer {
                l.switches.visible = false;
                continue;
            }
            l.transform = Default::default();
            l.parent = None;
            (l.switches.three_d, l.switches.motion_blur) = (false, false);
        }
        seen
    }

    fn cut(&self, doc: &Document, layer: &Layer) -> Layer {
        let start = layer.start_offset.0;
        let mut cut = layer.clone();
        cut.effects = groups::expanded(doc, &layer.effects, start);
        let worn = cut.effects.iter().any(|e| e.id == self.effect);
        if let LayerKind::Sequence { clips } = &mut cut.kind {
            if let Some(clip) = clips.iter().find(|c| Some(c.id) == self.clip) {
                let others = clips.iter().filter(|c| c.id != clip.id);
                let others: Vec<Uuid> = others.flat_map(|c| &c.effects).map(|e| e.id).collect();
                cut.effects.retain(|e| !others.contains(&e.id));
                *clips = clips.for_picture(Shown::One { clip, gain: 1.0 }, true);
            }
            let edits = |c: &Clip| c.blend.is_some() || self.adjusts || Some(c.id) == self.clip;
            let any = clips.iter().any(edits);
            for clip in clips.iter_mut().filter(|c| any && edits(c)) {
                if Some(clip.id) == self.clip && !worn {
                    let from = start.checked_add(clip.place_start).unwrap_or(start);
                    clip.effects = groups::expanded(doc, &clip.effects, from);
                    self.keep_above(&mut clip.effects, true);
                    clip.edges = Default::default();
                }
                clip.blend = None;
                if self.adjusts {
                    (clip.placement, clip.adjustment_coverage) = (None, None);
                    clip.masks.clear();
                    clip.fade_in.seconds = Rational::ZERO;
                    clip.fade_out.seconds = Rational::ZERO;
                    clip.opacity = 1.0;
                }
            }
        }
        self.keep_above(&mut cut.effects, worn);
        cut.styles.clear();
        (cut.matte, cut.blend) = (None, BlendMode::Normal);
        cut.switches.collapse = false;
        cut.switches.visible = true;
        if self.adjusts {
            cut.masks.clear();
            cut.paint.clear();
            (cut.transform, cut.parent) = (Default::default(), None);
            (cut.switches.three_d, cut.switches.motion_blur) = (false, false);
        } else {
            cut.switches.solo = false;
        }
        self.reached(&mut cut);
        cut
    }

    fn keep_above(&self, effects: &mut Vec<EffectInstance>, holds: bool) {
        let mut past = !holds;
        effects.retain_mut(|e| {
            if e.id == self.effect {
                (past, e.enabled) = (true, false);
                return true;
            }
            let builtin = e.effect.namespace == EffectNamespace::Builtin;
            match e.effect.match_name.as_str() {
                "accumulation_mb" if builtin => true,
                "posterize_time" if builtin => self.adjusts,
                _ => !past,
            }
        });
    }

    fn reached(&self, layer: &mut Layer) {
        let grid = |s: f64| Rational::from_f64_on_grid(s, Rational::FLICK_DEN).ok();
        let Some(at) = grid(self.at).filter(|_| !layer.occupies_time(self.at)) else {
            return;
        };
        let flick = Rational::new(1, Rational::FLICK_DEN).unwrap_or(Rational::ZERO);
        layer.in_point.0 = layer.in_point.0.min(at);
        layer.out_point.0 = layer.out_point.0.max(at.checked_add(flick).unwrap_or(at));
    }
}
