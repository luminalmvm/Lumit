use std::borrow::Cow;
use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use uuid::Uuid;

use super::passes::{PassCx, Passes};
use super::time::{
    applied, box_times, is_time_box, moment_port, quiet_values, reads_other_times, settled,
    shown_socket, At, Clock,
};
use super::{
    is_driver, repeat_values, CompGraph, GraphNode, InputKind, Projection, Repeat, REPEAT_END,
};
use crate::expression::ExpressionContext;
use crate::fx::drivers::{ResolvedDrivers, NO_CLONE};
use crate::fx::markers::MarkerContext;
use crate::graph::INPUT_PORT;
use crate::group::retime::{GroupClocks, Moment};
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer};

const MOST_VISITS: usize = 1 << 16;
const MOST_PASSES: u32 = 4096;

#[derive(Clone, Copy)]
pub struct Docs<'a> {
    pub doc: &'a Document,
    pub shared: Option<&'a Arc<Document>>,
}

impl<'a> From<&'a Arc<Document>> for Docs<'a> {
    fn from(doc: &'a Arc<Document>) -> Self {
        Self {
            doc,
            shared: Some(doc),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Visit {
    pub node: Uuid,
    pub path: Vec<Uuid>,
    pub at: At,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Demands {
    pub reads: Vec<Visit>,
    pub host: Vec<(usize, At)>,
    pub times: Vec<At>,
}

type Values = Vec<(String, EffectValue)>;

enum Fed<'a> {
    Host,
    Unfed,
    Box(Rc<Scope<'a>>, Uuid),
    Pass {
        outer: Rc<Scope<'a>>,
        repeat: Rc<Repeat>,
        from: Vec<(Uuid, String)>,
        copies: bool,
        k: u32,
    },
}

struct Scope<'a> {
    comp: &'a Composition,
    graph: Cow<'a, CompGraph>,
    values: Values,
    projection: Projection,
    repeats: Vec<Rc<Repeat>>,
    fed: Fed<'a>,
    path: Vec<Uuid>,
}

impl<'a> Scope<'a> {
    fn new(
        comp: &'a Composition,
        graph: Cow<'a, CompGraph>,
        values: Values,
        fed: Fed<'a>,
        path: Vec<Uuid>,
    ) -> Rc<Self> {
        let projection = graph.project(&values);
        let repeats = graph.repeats().unwrap_or_default();
        Rc::new(Self {
            comp,
            graph,
            values,
            projection,
            repeats: repeats.into_iter().map(Rc::new).collect(),
            fed,
            path,
        })
    }

    fn projected<'s>(&'s self, inst: &'s EffectInstance) -> &'s EffectInstance {
        self.projection
            .effects
            .iter()
            .find(|e| e.id == inst.id)
            .unwrap_or(inst)
    }
}

type Key = (*const (), Uuid, u32, u64);

struct Walk<'a> {
    docs: Docs<'a>,
    owned: OnceCell<Arc<Document>>,
    clock: Clock,
    size: [f32; 2],
    scopes: Vec<(Key, Rc<Scope<'a>>)>,
    seen: std::collections::HashSet<(*const (), Uuid, [u64; 2], [bool; 3])>,
    timed: std::collections::HashSet<([u64; 2], bool, bool)>,
    next: Vec<(Rc<Scope<'a>>, Uuid, At)>,
    out: Demands,
}

fn name(scope: &Rc<Scope<'_>>) -> *const () {
    Rc::as_ptr(scope).cast()
}

impl<'a> Walk<'a> {
    fn context(&self, scope: &Scope<'_>, t: f64) -> Arc<ExpressionContext> {
        let doc = self
            .docs
            .shared
            .unwrap_or_else(|| self.owned.get_or_init(|| Arc::new(self.docs.doc.clone())));
        Arc::new(ExpressionContext {
            document: Arc::clone(doc),
            comp: Some(scope.comp.id),
            layer: None,
            comp_time: t,
            current_depth: 0,
            inputs: (!scope.values.is_empty()).then(|| scope.values.as_slice().into()),
        })
    }

    fn ask(&mut self, scope: &Rc<Scope<'a>>, node: Uuid, at: At) {
        let bits = [at.t.to_bits(), at.base.to_bits()];
        let how = [at.sample, at.forced.is_some(), at.holds_ends];
        let key = (name(scope), node, bits, how);
        if self.seen.len() < MOST_VISITS && self.seen.insert(key) {
            if self.timed.insert((bits, at.sample, at.forced.is_some())) {
                self.out.times.push(at);
            }
            self.next.push((Rc::clone(scope), node, at));
        }
    }

    fn ask_into(&mut self, scope: &Rc<Scope<'a>>, node: Uuid, port: &str, at: At) {
        if let Some((from, _)) = scope.graph.wire_into(node, port) {
            self.ask(scope, *from, at);
        }
    }

    fn picture(&mut self, scope: &Rc<Scope<'a>>, input: Uuid, at: At) {
        let mut pictures = scope.graph.nodes.iter().filter_map(|n| match n {
            GraphNode::Input { id, input } if input.kind == InputKind::Picture => Some((id, input)),
            _ => None,
        });
        let Some((nth, (_, facts))) = pictures
            .by_ref()
            .enumerate()
            .find(|(_, (id, _))| **id == input)
        else {
            return;
        };
        match &scope.fed {
            Fed::Host => self.out.host.push((nth, at)),
            Fed::Unfed => {
                if facts.preview.is_some() {
                    self.read(scope, input, at);
                }
            }
            Fed::Box(outer, node) => {
                let port = if nth == 0 { INPUT_PORT.id } else { &facts.id };
                self.ask_into(outer, *node, port, at);
            }
            Fed::Pass {
                outer,
                repeat,
                from,
                copies,
                k,
            } => match nth.checked_sub(1) {
                Some(n) => {
                    if let Some((node, _)) = from.get(n) {
                        self.ask(outer, *node, at);
                    }
                }
                None if *copies || *k == 0 => {
                    self.ask_into(outer, repeat.start, INPUT_PORT.id, at);
                }
                None => self.pass(outer, repeat, k - 1, at),
            },
        }
    }

    fn read(&mut self, scope: &Rc<Scope<'a>>, node: Uuid, at: At) {
        self.out.reads.push(Visit {
            node,
            path: scope.path.clone(),
            at,
        });
    }

    fn scoped(&mut self, key: Key, make: impl FnOnce(&Self) -> Rc<Scope<'a>>) -> Rc<Scope<'a>> {
        if let Some((_, scope)) = self.scopes.iter().rev().find(|(k, _)| *k == key) {
            return Rc::clone(scope);
        }
        let scope = make(self);
        self.scopes.push((key, Rc::clone(&scope)));
        scope
    }

    fn passes(&self, scope: &Rc<Scope<'a>>, r: &Repeat, t: f64) -> Passes {
        let Some(GraphNode::Fx(end)) = scope.graph.node(r.end) else {
            return Passes::default();
        };
        let context = self.context(scope, t);
        let drivers = match scope.projection.drivers.nodes.is_empty() {
            true => ResolvedDrivers::default(),
            false => crate::fx::drivers::resolve_drivers(
                &scope.projection.drivers,
                t,
                context.clone(),
                None,
            ),
        };
        let markers = MarkerContext::for_comp(scope.comp);
        scope.graph.passes(
            r,
            scope.projected(end),
            PassCx {
                drivers: &drivers,
                projection: &scope.projection,
                markers: &markers,
                context: &context,
                audio: None,
                clone: NO_CLONE,
                size: self.size,
                t,
            },
        )
    }

    fn pass(&mut self, outer: &Rc<Scope<'a>>, r: &Rc<Repeat>, k: u32, at: At) {
        let key = (name(outer), r.end, k, at.t.to_bits());
        let scope = self.scoped(key, |walk| {
            let passes = walk.passes(outer, r, at.t);
            let (graph, from) = outer.graph.repeat_graph(r);
            let mut values = outer.values.clone();
            if let Some(GraphNode::Fx(start)) = outer.graph.node(r.start) {
                let element = passes.element(k);
                values.extend(repeat_values(start, at.t, k, passes.count, &element));
            }
            let fed = Fed::Pass {
                outer: Rc::clone(outer),
                repeat: Rc::clone(r),
                from,
                copies: passes.copies,
                k,
            };
            Scope::new(
                outer.comp,
                Cow::Owned(graph),
                values,
                fed,
                outer.path.clone(),
            )
        });
        self.ask(&scope, r.end, at);
    }

    fn repeat(&mut self, scope: &Rc<Scope<'a>>, r: &Rc<Repeat>, at: At) {
        let passes = self.passes(scope, r, at.t);
        self.ask_into(scope, r.start, INPUT_PORT.id, at);
        let count = passes.count.min(MOST_PASSES);
        let first = if passes.copies {
            0
        } else {
            count.saturating_sub(1)
        };
        for k in first..count {
            self.pass(scope, r, k, at);
        }
    }

    fn effect(&mut self, scope: &Rc<Scope<'a>>, inst: &EffectInstance, at: At) {
        if is_driver(inst) {
            return;
        }
        let inst = scope.projected(inst);
        if inst.enabled && inst.effect.match_name == REPEAT_END {
            if let Some(r) = scope.repeats.iter().find(|r| r.end == inst.id).cloned() {
                self.repeat(scope, &r, at);
                return;
            }
        }
        if let Some((comp, graph)) =
            applied(self.docs.doc, inst).filter(|(comp, _)| !scope.path.contains(&comp.id))
        {
            let driven = scope.projection.drivers.edges.iter().any(|e| {
                matches!(&e.to, crate::graph::InputRef::Param {
                    node: crate::graph::NodeRef::Effect(id), ..
                } if *id == inst.id)
            });
            let when = if driven { at.t.to_bits() } else { 0 };
            let inner = self.scoped((name(scope), inst.id, 0, when), |walk| {
                let values = quiet_values(
                    inst,
                    graph,
                    &scope.projection.drivers,
                    Some(&scope.projection.effects),
                    &|| walk.context(scope, at.t),
                    at.t,
                );
                let mut path = scope.path.clone();
                path.push(comp.id);
                let fed = Fed::Box(Rc::clone(scope), inst.id);
                Scope::new(comp, Cow::Borrowed(graph), values, fed, path)
            });
            if let Some(output) = graph.output_id() {
                self.ask(&inner, output, at);
            }
        }
        let markers = MarkerContext::for_comp(scope.comp);
        let times = match is_time_box(inst) {
            true => box_times(
                &settled(
                    inst,
                    &scope.projection.drivers,
                    &scope.projection.effects,
                    &|| self.context(scope, at.t),
                    at.t,
                ),
                &at,
                &self.clock,
                &markers,
            ),
            false => Default::default(),
        };
        for e in scope.graph.edges.iter().filter(|e| e.to == inst.id) {
            let input = e.to_port == INPUT_PORT.id;
            match times.moved.filter(|_| input) {
                Some(moved) => self.ask(scope, e.from, moved),
                None if shown_socket(&scope.graph, inst, at.t, &e.to_port) => {
                    self.ask(scope, e.from, at);
                }
                None => {}
            }
            let moments = e.to_port == moment_port(&scope.graph, inst);
            for at in times.of_input(moments).filter(|_| input || moments) {
                self.ask(scope, e.from, at);
            }
        }
    }

    fn run(mut self) -> Demands {
        while let Some((scope, node, at)) = self.next.pop() {
            match scope.graph.node(node) {
                Some(GraphNode::Read { .. }) => self.read(&scope, node, at),
                Some(GraphNode::Input { .. }) => self.picture(&scope, node, at),
                Some(GraphNode::Output { .. }) => {
                    self.ask_into(&scope, node, INPUT_PORT.id, at);
                }
                Some(GraphNode::Fx(inst)) => self.effect(&scope, inst, at),
                None => {}
            }
        }
        self.out
    }
}

#[must_use]
pub fn demands<'a>(
    docs: Docs<'a>,
    (comp, graph): (&'a Composition, &'a CompGraph),
    (values, fed): (&[(String, EffectValue)], bool),
    clock: Clock,
    at: At,
    above: &[Uuid],
) -> Demands {
    let Some(output) = graph.output_id() else {
        return Demands::default();
    };
    let known = above.iter().copied().filter(|id| !id.is_nil());
    let mut path: Vec<Uuid> = known.filter(|id| *id != comp.id).collect();
    path.push(comp.id);
    let fed = if fed { Fed::Host } else { Fed::Unfed };
    let root = Scope::new(comp, Cow::Borrowed(graph), values.to_vec(), fed, path);
    let mut walk = Walk {
        docs,
        owned: OnceCell::new(),
        clock,
        size: [comp.width as f32, comp.height as f32],
        scopes: Vec::new(),
        seen: Default::default(),
        timed: Default::default(),
        next: Vec::new(),
        out: Demands::default(),
    };
    walk.ask(&root, output, at);
    walk.run()
}

#[must_use]
pub fn host_values(
    docs: Docs<'_>,
    (comp, layer): (&Composition, Option<&Layer>),
    inst: &EffectInstance,
    graph: &CompGraph,
    (t, lt): (f64, f64),
) -> Values {
    let none = crate::graph::LayerGraph::default();
    let context = || {
        let document = docs
            .shared
            .cloned()
            .unwrap_or_else(|| Arc::new(docs.doc.clone()));
        Arc::new(ExpressionContext {
            document,
            comp: Some(comp.id),
            layer: layer.map(|l| l.id),
            comp_time: t,
            current_depth: 0,
            inputs: None,
        })
    };
    let wires = layer.map_or(&none, |l| &l.graph);
    quiet_values(inst, graph, wires, None, &context, lt)
}

#[derive(Debug, Clone, PartialEq)]
pub struct HostMoment {
    pub effect: Uuid,
    pub nth: usize,
    pub at: At,
    pub moment: Moment,
}

#[must_use]
pub fn host_moments(
    docs: Docs<'_>,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    at: &Moment,
    frame: f64,
) -> Vec<HostMoment> {
    let graphs = |layer: &Layer| {
        layer.switches.fx
            && layer
                .effects
                .iter()
                .any(|e| applied(docs.doc, e).is_some_and(|(_, g)| reads_other_times(docs.doc, g)))
    };
    if !clocks.in_span_at(layer, at) {
        return Vec::new();
    }
    let lt = clocks.local_time_at(layer, at);
    let layer = &*crate::grade::groups::seen_at(docs.doc, layer, lt);
    if !graphs(layer) {
        return Vec::new();
    }
    let on = clocks.on(layer.id, frame).or(at.on);
    let start = layer.start_offset.0.to_f64();
    let held = crate::fx::temporal::this_layer_effect_time(
        &layer.effects,
        layer.switches.fx,
        lt,
        layer.start_offset.0,
    );
    let mut out = Vec::new();
    for e in layer.effects.iter().filter(|e| e.enabled) {
        let Some((inner, graph)) =
            applied(docs.doc, e).filter(|(_, g)| reads_other_times(docs.doc, g))
        else {
            continue;
        };
        let values = host_values(docs, (comp, Some(layer)), e, graph, (at.time, held));
        let asked = demands(
            docs,
            (inner, graph),
            (&values, true),
            Clock::on(comp, layer),
            At::new(held, held),
            &[],
        );
        for (nth, at) in asked.host {
            if at.t.to_bits() == held.to_bits() && at.forced.is_none() {
                continue;
            }
            let moment = Moment {
                time: at.t + start,
                on,
            };
            out.push(HostMoment {
                effect: e.id,
                nth,
                at,
                moment,
            });
        }
    }
    out
}
