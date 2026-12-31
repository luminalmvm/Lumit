use std::cell::RefCell;
use std::collections::HashMap;

use lumit_core::comp_graph::passes::{PassCx, Passes};
use lumit_core::comp_graph::time::{self, At, BoxTimes};
use lumit_core::comp_graph::{CompGraph, GraphNode, GraphView, Projection, Repeat};
use lumit_core::fx::temporal::{leave_out_repeats, FlowWant};
use lumit_core::graph::INPUT_PORT;
use lumit_core::model::{Composition, EffectInstance, EffectValue};

use super::*;
use crate::graph_draw::Around;

pub(super) type Feed<'s> = dyn Fn(&GraphLower<'_>, usize, &mut GraphDraw) -> Option<usize> + 's;

pub(super) struct Scope<'s> {
    pub(super) comp: &'s Composition,
    pub(super) graph: &'s CompGraph,
    pub(super) view: GraphView<'s>,
    pub(super) feed: Option<&'s Feed<'s>>,
    pub(super) path: Vec<Uuid>,
    pub(super) timed: bool,
    landed: RefCell<Vec<(At, Vec<Landed>)>>,
}

impl<'s> Scope<'s> {
    pub(super) fn new(
        (comp, graph): (&'s Composition, &'s CompGraph),
        view: GraphView<'s>,
        feed: Option<&'s Feed<'s>>,
        path: Vec<Uuid>,
        timed: bool,
    ) -> Self {
        Self {
            comp,
            graph,
            view,
            feed,
            path,
            timed,
            landed: RefCell::new(Vec::new()),
        }
    }

    pub(super) fn landed(&self, at: &At, node: Uuid, port: &str) -> Option<Option<usize>> {
        let landed = self.landed.borrow();
        let (_, steps) = landed.iter().find(|(a, _)| a == at)?;
        steps
            .iter()
            .find(|(id, out, _)| *id == node && out == port)
            .map(|(_, _, step)| *step)
    }

    pub(super) fn has(&self, at: &At, node: Uuid) -> bool {
        let landed = self.landed.borrow();
        landed
            .iter()
            .any(|(a, steps)| a == at && steps.iter().any(|(id, _, _)| *id == node))
    }

    pub(super) fn wired(&self, at: &At, node: Uuid, port: &str) -> Option<usize> {
        let (from, from_port) = self.graph.wire_into(node, port)?;
        self.landed(at, *from, from_port).flatten()
    }

    pub(super) fn put(&self, at: &At, steps: impl IntoIterator<Item = Landed>) {
        let mut landed = self.landed.borrow_mut();
        match landed.iter_mut().find(|(a, _)| a == at) {
            Some((_, held)) => held.extend(steps),
            None => landed.push((*at, steps.into_iter().collect())),
        }
    }
}

pub(super) struct Loop<'s> {
    pub(super) outer: &'s Scope<'s>,
    pub(super) repeat: &'s Repeat,
    pub(super) end: &'s EffectInstance,
    inner: CompGraph,
    fed: Vec<(Uuid, String)>,
    passes: RefCell<Vec<(At, Passes)>>,
    made: RefCell<Vec<(At, u32, Option<usize>)>>,
}

impl<'s> Loop<'s> {
    pub(super) fn new(
        outer: &'s Scope<'s>,
        repeat: &'s Repeat,
        end: &'s EffectInstance,
    ) -> Option<Self> {
        let Some(GraphNode::Fx(_)) = outer.graph.node(repeat.start) else {
            return None;
        };
        let (inner, fed) = outer.graph.repeat_graph(repeat);
        Some(Self {
            outer,
            repeat,
            end,
            inner,
            fed,
            passes: RefCell::default(),
            made: RefCell::default(),
        })
    }

    pub(super) fn keep_passes(&self, at: &At, passes: Passes) {
        self.passes.borrow_mut().push((*at, passes));
    }
}

pub(super) struct Quiet {
    projection: Projection,
    context: Arc<ExpressionContext>,
}

impl GraphLower<'_> {
    pub(super) fn with_at<R>(&self, at: At, f: impl FnOnce(&GraphLower<'_>) -> R) -> R {
        let pixels = self.pixels_at(&at);
        let audio =
            crate::audio_tap::DocumentAudio::new(self.doc, self.heard.0, self.heard.1 + at.t);
        f(&GraphLower {
            at,
            t: at.t,
            frame_t: at.base,
            pixels_by_layer: &pixels,
            audio: &audio,
            sampled: self.sampled || at.sample,
            ..*self
        })
    }

    fn pixels_at(&self, at: &At) -> HashMap<Uuid, &CompLayerPixels> {
        let mut out: HashMap<Uuid, &CompLayerPixels> = self.raw.clone();
        for (id, dt) in self.boxes {
            let Some(lp) = self.raw.get(id).copied() else {
                continue;
            };
            let placed = lp.placed_at(at.base, at.base);
            let offset = if at.still() {
                crate::plan::moments::moment_offset(at.t, at.base, *dt)
            } else {
                0.0
            };
            let mut moments = placed.shutter.iter();
            match moments.find(|(o, _)| o.to_bits() == offset.to_bits()) {
                Some((_, Some(moment))) => out.insert(*id, &**moment),
                Some((_, None)) => out.remove(id),
                None => out.insert(*id, placed),
            };
        }
        out
    }

    pub(super) fn port(
        &self,
        scope: &Scope<'_>,
        node: Uuid,
        port: &str,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let (from, from_port) = scope.graph.wire_into(node, port)?;
        self.land(scope, *from, from_port, plan)
    }

    fn port_at(
        &self,
        scope: &Scope<'_>,
        (node, port): (Uuid, &str),
        at: At,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let (from, from_port) = scope.graph.wire_into(node, port)?;
        if at == self.at {
            return self.land(scope, *from, from_port, plan);
        }
        if let Some(step) = scope.landed(&at, *from, from_port) {
            return step;
        }
        self.with_at(at, |then| then.land(scope, *from, from_port, plan))
    }

    pub(super) fn quiet(&self, scope: &Scope<'_>) -> Quiet {
        Quiet {
            projection: scope.graph.project(scope.view.quiet),
            context: Arc::new(ExpressionContext {
                document: self.doc.clone(),
                comp: Some(scope.comp.id),
                layer: None,
                comp_time: self.t,
                current_depth: 0,
                inputs: (!scope.view.quiet.is_empty()).then(|| scope.view.quiet.into()),
            }),
        }
    }

    pub(super) fn quiet_values(
        &self,
        quiet: Option<&Quiet>,
        inst: &EffectInstance,
        inner: &CompGraph,
    ) -> Vec<(String, EffectValue)> {
        let Some(quiet) = quiet else {
            return Vec::new();
        };
        let effects = &quiet.projection.effects;
        let inst = effects.iter().find(|e| e.id == inst.id).unwrap_or(inst);
        time::quiet_values(
            inst,
            inner,
            &quiet.projection.drivers,
            Some(effects),
            &|| Arc::clone(&quiet.context),
            self.t,
        )
    }

    pub(super) fn times(
        &self,
        quiet: &Quiet,
        markers: &lumit_core::fx::markers::MarkerContext,
    ) -> Vec<(Uuid, BoxTimes)> {
        let effects = &quiet.projection.effects;
        effects
            .iter()
            .filter(|inst| time::is_time_box(inst))
            .map(|inst| {
                let settled = time::settled(
                    inst,
                    &quiet.projection.drivers,
                    effects,
                    &|| Arc::clone(&quiet.context),
                    self.t,
                );
                let times = time::box_times(&settled, &self.at, &self.clock, markers);
                (inst.id, times)
            })
            .filter(|(_, times)| !times.plain())
            .collect()
    }

    pub(super) fn moved(
        &self,
        scope: &Scope<'_>,
        id: Uuid,
        at: At,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        self.port_at(scope, (id, INPUT_PORT.id), at, plan)
    }

    pub(super) fn averaged(
        &self,
        scope: &Scope<'_>,
        id: Uuid,
        input: Option<usize>,
        (p, samples): &(lumit_core::fx::temporal::AccumulationMbParams, Vec<At>),
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let samples: Vec<Option<usize>> = samples
            .iter()
            .map(|at| self.port_at(scope, (id, INPUT_PORT.id), *at, plan))
            .collect();
        if p.blend == 0 && samples.iter().all(|s| *s == input) {
            return input;
        }
        plan.steps.push(GraphStep::Average {
            input,
            samples,
            matte: scope.wired(&self.at, id, lumit_core::graph::MATTE_PORT.id),
            shutter: crate::graph_draw::Shutter {
                mix: (p.blend, p.mix as f32),
                matte_channel: p.matte_channel,
                matte_invert: p.matte_invert,
                anchor: p.shutter_anchor() as f32,
            },
        });
        Some(plan.steps.len() - 1)
    }

    pub(super) fn around(
        &self,
        scope: &Scope<'_>,
        inst: &EffectInstance,
        times: &BoxTimes,
        plan: &mut GraphDraw,
    ) -> Option<Box<Around>> {
        if times.neighbours.is_empty() && times.moments.is_empty() {
            return None;
        }
        let source = time::moment_port(scope.graph, inst);
        let moments = times
            .moments
            .iter()
            .map(|at| self.port_at(scope, (inst.id, source), *at, plan))
            .collect();
        let shown = |at: At| -> Option<u128> {
            let (from, _) = scope.graph.wire_into(inst.id, INPUT_PORT.id)?;
            let GraphNode::Read { .. } = scope.graph.node(*from)? else {
                return None;
            };
            let frame = |lower: &GraphLower<'_>| {
                let lp = lower.pixels_by_layer.get(from)?;
                Some(u128::from(lp.source_frame.unsigned_abs()))
            };
            self.with_at(at, frame)
        };
        let of = |o: i32| match o {
            0 => Some(self.at),
            o => times.neighbours.iter().find(|n| n.0 == o).map(|n| n.1),
        };
        let mut offsets: Vec<_> = times
            .neighbours
            .iter()
            .map(|(o, _, measure)| (*o, measure.iter().copied().collect::<Vec<_>>()))
            .collect();
        if offsets
            .iter()
            .flat_map(|(_, m)| m)
            .any(|(_, want)| *want != FlowWant::Full)
        {
            leave_out_repeats(&mut offsets, |o| of(o).and_then(shown));
        }
        let neighbours = times
            .neighbours
            .iter()
            .zip(offsets)
            .map(|((offset, at, _), (_, measure))| {
                let step = self.port_at(scope, (inst.id, INPUT_PORT.id), *at, plan);
                (*offset, step, measure.first().copied())
            })
            .collect();
        Some(Box::new(Around {
            neighbours,
            moments,
        }))
    }

    fn passes_of(&self, of: &Loop<'_>, plan: &GraphDraw) -> Passes {
        let held = of.passes.borrow();
        if let Some((_, passes)) = held.iter().find(|(at, _)| *at == self.at) {
            return passes.clone();
        }
        drop(held);
        let (comp, values) = (of.outer.comp, of.outer.view.values);
        let projection = of.outer.graph.project(values);
        let context = Arc::new(ExpressionContext {
            document: self.doc.clone(),
            comp: Some(comp.id),
            layer: None,
            comp_time: self.t,
            current_depth: 0,
            inputs: (!values.is_empty()).then(|| values.into()),
        });
        let drivers = lumit_core::fx::drivers::resolve_drivers_cloned(
            &projection.drivers,
            self.t,
            context.clone(),
            Some(self.audio),
            lumit_core::fx::points::Projection::FLAT,
            self.clone,
        );
        let markers = lumit_core::fx::markers::MarkerContext::for_comp(comp);
        let passes = of.outer.graph.passes(
            of.repeat,
            of.end,
            PassCx {
                drivers: &drivers,
                projection: &projection,
                markers: &markers,
                context: &context,
                audio: Some(self.audio),
                clone: self.clone,
                size: [plan.width as f32, plan.height as f32],
                t: self.t,
            },
        );
        of.keep_passes(&self.at, passes.clone());
        passes
    }

    pub(super) fn pass(&self, of: &Loop<'_>, k: u32, plan: &mut GraphDraw) -> Option<usize> {
        let passes = self.passes_of(of, plan);
        let made = |j: u32| {
            let made = of.made.borrow();
            let held = made
                .iter()
                .rev()
                .find(|(at, n, _)| *n == j && *at == self.at);
            held.map(|(_, _, step)| *step)
        };
        let from = if passes.copies {
            k
        } else {
            (0..=k).rev().find(|j| made(*j).is_some()).unwrap_or(0)
        };
        let mut last = None;
        for j in from..=k {
            if let Some(step) = made(j) {
                last = step;
                continue;
            }
            if plan.steps.len() >= MAX_REPEAT_STEPS {
                break;
            }
            let element = passes.element(j);
            let more = lumit_core::comp_graph::repeat_values(
                of.repeat.start,
                passes.seed,
                j,
                passes.count,
                &element,
            );
            let with = |values: &[(String, EffectValue)]| {
                values
                    .iter()
                    .cloned()
                    .chain(more.iter().cloned())
                    .collect::<Vec<_>>()
            };
            let values = with(of.outer.view.values);
            let quiet = if of.outer.timed {
                with(of.outer.view.quiet)
            } else {
                Vec::new()
            };
            let feed = |lower: &GraphLower<'_>, nth: usize, plan: &mut GraphDraw| match nth
                .checked_sub(1)
            {
                Some(n) => {
                    let (node, port) = of.fed.get(n)?;
                    lower.land(of.outer, *node, port, plan)
                }
                None if passes.copies || j == 0 => {
                    lower.port(of.outer, of.repeat.start, INPUT_PORT.id, plan)
                }
                None => lower.pass(of, j - 1, plan),
            };
            let scope = Scope::new(
                (of.outer.comp, &of.inner),
                GraphView {
                    values: &values,
                    quiet: &quiet,
                    pictures_fed: true,
                },
                Some(&feed),
                of.outer.path.clone(),
                of.outer.timed,
            );
            last = self.lower(&scope, plan);
            of.made.borrow_mut().push((self.at, j, last));
        }
        last
    }
}
