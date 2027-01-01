use std::borrow::Cow;
use std::sync::Arc;

use uuid::Uuid;

use super::{CompGraph, GraphNode, NODE_GRAPH, SWITCH};
use crate::expression::ExpressionContext;
use crate::fx::effects::node_graph;
use crate::fx::markers::MarkerContext;
use crate::fx::moments::OwnMoments;
use crate::fx::params::{ParamId, Value};
use crate::fx::temporal::{
    posterize_held_time, stack_accumulation_mb, stack_flow_wants, stack_posterize,
    AccumulationMbParams, FlowWant,
};
use crate::graph::{InputRef, LayerGraph, NodeRef, INPUT_PORT};
use crate::model::{
    Composition, Document, EffectInstance, EffectNamespace, EffectValue, Layer, MotionBlur,
};
use crate::time::{layer_time, Rational};

const DEEPEST: u8 = 32;

thread_local! {
    static SETTLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const SOURCE_ROW: &str = "source";

#[derive(Debug, Clone, Copy)]
pub struct At {
    pub t: f64,
    pub base: f64,
    pub sample: bool,
    pub forced: Option<MotionBlur>,
    pub bounded: bool,
    pub measured: bool,
    depth: u8,
}

impl PartialEq for At {
    fn eq(&self, o: &Self) -> bool {
        self.t.to_bits() == o.t.to_bits()
            && self.base.to_bits() == o.base.to_bits()
            && self.sample == o.sample
            && self.forced == o.forced
            && self.bounded == o.bounded
    }
}

impl At {
    #[must_use]
    pub const fn new(t: f64, base: f64) -> Self {
        Self {
            t,
            base,
            sample: false,
            forced: None,
            bounded: false,
            measured: false,
            depth: 0,
        }
    }

    #[must_use]
    pub const fn sampled(self, sample: bool) -> Self {
        Self { sample, ..self }
    }

    #[must_use]
    pub const fn measured(self, measured: bool) -> Self {
        Self { measured, ..self }
    }

    #[must_use]
    pub const fn on_file(self) -> Self {
        self.sampled(self.sample || !self.bounded)
    }

    #[must_use]
    pub const fn placed(self, t: f64, base: f64) -> Self {
        Self { t, base, ..self }
    }

    #[must_use]
    pub fn still(&self) -> bool {
        self.t.to_bits() != self.base.to_bits()
    }

    fn to(self, t: f64) -> Self {
        Self {
            t,
            depth: self.depth.saturating_add(1),
            ..self
        }
    }

    #[must_use]
    pub fn read(&self, end: Option<f64>, frame: f64) -> Option<(f64, f64)> {
        let past = |t: f64| end.is_some_and(|end| t >= end);
        let within = |t: f64| t >= 0.0 && !past(t);
        if self.sample {
            let last = end.map_or(f64::MAX, |end| (end - frame).max(0.0));
            let held = |t: f64| if past(t) { last } else { t.max(0.0) };
            return Some((held(self.t), held(self.base)));
        }
        (!self.still() || !within(self.base) || within(self.t)).then_some((self.t, self.base))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub dt: f64,
    pub start: Rational,
    pub end: Option<f64>,
}

impl Clock {
    #[must_use]
    pub fn of(comp: &Composition) -> Self {
        Self {
            dt: comp.frame_seconds(),
            start: Rational::ZERO,
            end: Some(comp.duration.0.to_f64()),
        }
    }

    #[must_use]
    pub fn on(comp: &Composition, layer: &Layer) -> Self {
        Self {
            start: layer.start_offset.0,
            end: (!layer.is_adjustment()).then(|| comp.duration.0.to_f64()),
            ..Self::of(comp)
        }
    }

    fn held_in(&self, t: f64) -> f64 {
        let Some(end) = self.end else { return t };
        let at = t + self.start.to_f64();
        if at < 0.0 {
            layer_time(0.0, self.start)
        } else if at >= end {
            layer_time((end - self.dt).max(0.0), self.start)
        } else {
            t
        }
    }

    fn posterized(&self, inst: &EffectInstance, t: f64) -> Option<f64> {
        let p = stack_posterize(std::slice::from_ref(inst), true, t)?;
        let held = posterize_held_time(t + self.start.to_f64(), p.rate, p.phase);
        let at = layer_time(held, self.start);
        Some(if held < 0.0 || (at - t).abs() < 1e-9 {
            t
        } else {
            at
        })
    }
}

pub type Neighbour = (i32, At, Option<(i32, FlowWant)>);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoxTimes {
    pub moved: Option<At>,
    pub neighbours: Vec<Neighbour>,
    pub samples: Option<(AccumulationMbParams, Vec<At>)>,
    pub moments: Vec<At>,
}

impl BoxTimes {
    #[must_use]
    pub fn plain(&self) -> bool {
        *self == Self::default()
    }

    pub fn of_input(&self, moments: bool) -> impl Iterator<Item = At> + '_ {
        let samples = self.samples.iter().flat_map(|(_, s)| s.iter().copied());
        let moments = self.moments.iter().copied().filter(move |_| moments);
        self.neighbours
            .iter()
            .map(|(_, at, _)| *at)
            .chain(samples)
            .chain(moments)
    }
}

fn definition(inst: &EffectInstance) -> Option<&'static dyn crate::fx::registry::EffectDef> {
    (inst.enabled
        && matches!(
            inst.effect.namespace,
            EffectNamespace::Builtin | EffectNamespace::Ofx | EffectNamespace::Lfx
        ))
    .then(|| crate::fx::catalogue::BUILTIN_DEFS.get(&inst.effect.match_name))
    .flatten()
}

fn orchestrated(name: &str) -> bool {
    matches!(name, "posterize_time" | "time_offset" | "accumulation_mb")
}

#[must_use]
pub fn is_time_box(inst: &EffectInstance) -> bool {
    definition(inst).is_some_and(|def| {
        orchestrated(&inst.effect.match_name)
            || def.schema().traits.temporal.iter().any(|&o| o != 0)
            || def.shows_own_moments()
    })
}

#[must_use]
pub fn box_times(
    inst: &EffectInstance,
    at: &At,
    clock: &Clock,
    markers: &MarkerContext,
) -> BoxTimes {
    let mut out = BoxTimes::default();
    let Some(def) = definition(inst).filter(|_| at.depth < DEEPEST && is_time_box(inst)) else {
        return out;
    };
    let one = std::slice::from_ref(inst);
    let moved = |t: f64, base: f64| {
        let base = if at.still() { base } else { t };
        Some(At { base, ..at.to(t) }).filter(|to| to != at)
    };
    match inst.effect.match_name.as_str() {
        "posterize_time" => {
            let held = |t| clock.posterized(inst, t).unwrap_or(t);
            out.moved = moved(held(at.t), held(at.base));
            return out;
        }
        "time_offset" => {
            let to = |t: f64| match inst.float_at("offset", t).unwrap_or(0.0) {
                by if by == 0.0 || !by.is_finite() => t,
                by => layer_time(t + by, Rational::ZERO),
            };
            out.moved = moved(to(at.t), to(at.base));
            return out;
        }
        "accumulation_mb" => {
            out.samples = stack_accumulation_mb(one, true, at.t)
                .filter(|p| !at.still() && p.mix > 0.0)
                .map(|p| {
                    let samples = p.sample_offsets().into_iter().map(|off| At {
                        sample: true,
                        forced: p.forced_layer_mb().or(at.forced),
                        ..at.to(clock.held_in(at.t + off * clock.dt))
                    });
                    (p, samples.collect::<Vec<_>>())
                })
                .filter(|(_, samples)| !samples.is_empty());
            return out;
        }
        _ => {}
    }
    if def.shows_own_moments() && def.wants_own_moments(inst, Uuid::nil()) {
        let own: Option<OwnMoments> = def.own_moments(inst, at.t, markers);
        out.moments = own
            .into_iter()
            .flat_map(|m| m.times())
            .map(|t| at.to(t))
            .collect();
    }
    if !at.still() {
        let bounded = matches!(inst.effect.match_name.as_str(), "echo" | "motion_blur");
        out.neighbours = crate::fx::follow::neighbour_times(one, at.t, at.t, clock.dt)
            .into_iter()
            .map(|(o, t, measure)| {
                let at = At {
                    bounded,
                    measured: measure.iter().any(|(_, want)| *want == FlowWant::Full),
                    ..at.to(t)
                };
                (o, at, measure.first().copied())
            })
            .collect();
    }
    out
}

#[must_use]
pub fn moment_port(graph: &CompGraph, inst: &EffectInstance) -> &'static str {
    let sourced =
        inst.effect.match_name == "time_loop" && graph.wire_into(inst.id, SOURCE_ROW).is_some();
    if sourced {
        SOURCE_ROW
    } else {
        INPUT_PORT.id
    }
}

#[must_use]
pub fn with_source<'a>(graph: &CompGraph, inst: &'a EffectInstance) -> Cow<'a, EffectInstance> {
    if moment_port(graph, inst) != SOURCE_ROW {
        return Cow::Borrowed(inst);
    }
    let mut inst = inst.clone();
    if let Some(p) = inst.params.iter_mut().find(|p| p.id == SOURCE_ROW) {
        p.value = EffectValue::Layer(Some(inst.id));
    }
    Cow::Owned(inst)
}

#[must_use]
pub fn settled_on_layer(inst: &EffectInstance, lt: f64) -> Cow<'_, EffectInstance> {
    let found = || {
        let context = crate::expression::on_layer(lt)?;
        let comp = context.document.comp(context.comp?)?;
        let layer = comp.layers.iter().find(|l| Some(l.id) == context.layer)?;
        let wired = |e: &crate::graph::Edge| matches!(&e.to, InputRef::Param { node: NodeRef::Effect(id), .. } if *id == inst.id);
        layer.graph.edges.iter().any(wired).then(|| {
            let context = || Arc::clone(&context);
            settled(inst, &layer.graph, &layer.effects, &context, lt)
        })
    };
    if SETTLING.replace(true) {
        return Cow::Borrowed(inst);
    }
    let found = found();
    SETTLING.set(false);
    found.unwrap_or(Cow::Borrowed(inst))
}

#[must_use]
pub fn settled<'a>(
    inst: &'a EffectInstance,
    drivers: &LayerGraph,
    effects: &[EffectInstance],
    context: &dyn Fn() -> Arc<ExpressionContext>,
    t: f64,
) -> Cow<'a, EffectInstance> {
    let wired: Vec<&str> = drivers
        .edges
        .iter()
        .filter_map(|e| match &e.to {
            InputRef::Param {
                node: NodeRef::Effect(id),
                port,
            } if *id == inst.id => Some(port.as_str()),
            _ => None,
        })
        .collect();
    let written = inst
        .params
        .iter()
        .any(|p| matches!(&p.value, EffectValue::Float(v) if v.animation.has_expression()));
    if wired.is_empty() && !written {
        return Cow::Borrowed(inst);
    }
    let context = context();
    let resolved = crate::fx::drivers::sound::heard(&context, |audio| {
        crate::fx::drivers::resolve_drivers_in(drivers, t, context.clone(), audio, Some(effects))
    });
    let mut inst = inst.clone();
    let id = inst.id;
    let schema = crate::fx::builtins::schema(&inst.effect.match_name);
    for p in &mut inst.params {
        let driven = wired
            .contains(&p.id.as_str())
            .then(|| resolved.param(NodeRef::Effect(id), ParamId::new(&p.id)))
            .flatten();
        match (&mut p.value, driven) {
            (EffectValue::Float(v), Some(to)) => {
                let to = f64::from(to.as_f32());
                let to = schema
                    .and_then(|s| s.params.iter().find(|row| row.id == p.id))
                    .map_or(to, |row| crate::fx::resolved::within_hard_range(row, to));
                *v = crate::anim::Property::fixed(to);
            }
            (EffectValue::Choice(v), Some(Value::Choice(to))) => *v = to,
            (EffectValue::Bool(v), Some(Value::Bool(to))) => *v = to,
            (EffectValue::Float(v), None) if v.animation.has_expression() => {
                *v = crate::anim::Property::fixed(v.value_in(t, &context));
            }
            _ => {}
        }
    }
    Cow::Owned(inst)
}

#[must_use]
pub fn quiet_values(
    inst: &EffectInstance,
    graph: &CompGraph,
    drivers: &LayerGraph,
    effects: Option<&[EffectInstance]>,
    context: &dyn Fn() -> Arc<ExpressionContext>,
    t: f64,
) -> Vec<(String, EffectValue)> {
    let resolved = drivers
        .edges
        .iter()
        .any(|e| matches!(&e.to, InputRef::Param { node: NodeRef::Effect(id), .. } if *id == inst.id))
        .then(|| {
            let context = context();
            crate::fx::drivers::sound::heard(&context, |audio| {
                let context = Arc::clone(&context);
                crate::fx::drivers::resolve_drivers_in(drivers, t, context, audio, effects)
            })
        });
    node_graph::overrides_of(inst, graph, resolved.as_ref())
}

fn boxes_within<'a>(
    doc: &'a Document,
    graph: &'a CompGraph,
    seen: &mut Vec<Uuid>,
    of: &mut dyn FnMut(&'a CompGraph, &'a EffectInstance) -> bool,
) -> bool {
    graph.nodes.iter().any(|node| {
        let GraphNode::Fx(inst) = node else {
            return false;
        };
        if inst.effect.match_name != NODE_GRAPH {
            return of(graph, inst);
        }
        let Some(inner) = node_graph::comp_of(inst)
            .filter(|id| inst.enabled && !crate::nesting::stops(seen, id))
            .and_then(|id| doc.comp(id))
        else {
            return false;
        };
        seen.push(inner.id);
        let found = inner
            .graph
            .as_ref()
            .is_some_and(|graph| boxes_within(doc, graph, seen, of));
        seen.pop();
        found
    })
}

#[must_use]
pub fn reads_other_times(doc: &Document, graph: &CompGraph) -> bool {
    boxes_within(doc, graph, &mut Vec::new(), &mut |_, inst| {
        is_time_box(inst)
    })
}

#[must_use]
pub fn measures_motion(doc: &Document, graph: &CompGraph) -> bool {
    boxes_within(doc, graph, &mut Vec::new(), &mut |_, inst| {
        !stack_flow_wants(std::slice::from_ref(inst), true).is_empty()
    })
}

#[must_use]
pub fn layer_measures_motion(doc: &Document, layer: &Layer) -> bool {
    let measures = |e| applied(doc, e).is_some_and(|(_, graph)| measures_motion(doc, graph));
    layer.switches.fx && layer.effects.iter().any(measures)
}

#[must_use]
pub fn applied<'a>(
    doc: &'a Document,
    inst: &EffectInstance,
) -> Option<(&'a Composition, &'a CompGraph)> {
    if !inst.enabled || inst.effect.match_name != NODE_GRAPH {
        return None;
    }
    let comp = doc.comp(node_graph::comp_of(inst)?)?;
    Some((comp, comp.graph.as_ref()?))
}

#[must_use]
pub fn follows(doc: &Document, inst: &EffectInstance) -> bool {
    fn within(doc: &Document, graph: &CompGraph, nth: Option<usize>, depth: u8) -> bool {
        let Some(output) = graph.output_id().filter(|_| depth < 8) else {
            return false;
        };
        let picture = |i: &super::GraphInput| i.kind == super::InputKind::Picture;
        let entry = graph.nodes.iter().filter_map(|n| match n {
            GraphNode::Input { id, input } if picture(input) => Some(*id),
            _ => None,
        });
        let entries: Vec<Uuid> = match nth {
            Some(nth) => entry.skip(nth).take(1).collect(),
            None => entry.collect(),
        };
        let cone = graph.cone_of(output);
        graph.nodes.iter().any(|node| {
            let GraphNode::Fx(inst) = node else {
                return false;
            };
            let live = inst.enabled
                && inst.effect.namespace == EffectNamespace::Builtin
                && cone.contains(&inst.id);
            let time = matches!(
                inst.effect.match_name.as_str(),
                "echo" | "motion_blur" | "timewarp" | "posterize_time" | "time_offset"
            );
            live && (time
                || applied(doc, inst).is_some_and(|(_, inner)| within(doc, inner, None, depth + 1)))
                && graph
                    .reach(inst.id, false)
                    .iter()
                    .any(|id| entries.contains(id))
        })
    }
    applied(doc, inst).is_some_and(|(_, graph)| within(doc, graph, Some(0), 0))
}

pub(super) fn shown_socket(graph: &CompGraph, inst: &EffectInstance, t: f64, port: &str) -> bool {
    if inst.effect.match_name != SWITCH {
        return true;
    }
    let Some(n) = port.strip_prefix("in").and_then(|n| n.parse::<i64>().ok()) else {
        return true;
    };
    graph.plain_switch_index(inst, t).is_none_or(|at| at == n)
}
