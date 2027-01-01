use std::cell::{Cell, RefCell};
use std::sync::Arc;

use uuid::Uuid;

use super::{
    audio_level, frequency_band, points, ArenaPool, Eval, ResolvedDrivers, EVAL_BUDGET, NO_CLONE,
};
use crate::expression::ExpressionContext;
use crate::fx::catalogue::BUILTIN_DEFS;
use crate::fx::markers::MarkerContext;
use crate::fx::params::{ParamId, Value};
use crate::fx::registry::{installed::Definition, AudioTap};
use crate::fx::resolved::resolve_into_arena;
use crate::fx::schema::{ParamKind, Port, PortType};
use crate::graph::{InputRef, LayerGraph, NodeRef, OutputRef};
use crate::model::EffectInstance;

pub const LOUD: f32 = 0.3;

const MAX_HOPS: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shown {
    Fill(f32),
    Colour([f32; 4]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub driver: Uuid,
    pub shown: Shown,
}

#[must_use]
pub fn levels(
    graph: &LayerGraph,
    effects: &[EffectInstance],
    lt: f64,
    context: Arc<ExpressionContext>,
    audio: Option<&dyn AudioTap>,
) -> Vec<Level> {
    let ev = Eval {
        graph,
        context,
        audio,
        frame_t: lt,
        projection: points::Projection::FLAT,
        budget: Cell::new(EVAL_BUDGET),
        streams: RefCell::new(Vec::new()),
        arenas: RefCell::new(ArenaPool::default()),
        cross: true,
        stack: None,
        clone: NO_CLONE,
        point: None,
        cloud: None,
    };
    graph
        .nodes
        .iter()
        .filter_map(|inst| {
            let (port, ty) = shown_port(graph, inst)?;
            let value = ev.output(inst.id, port, lt, 0);
            let shown = match (ty, value) {
                (PortType::Colour, Some(Value::Colour(c))) => Shown::Colour(c),
                (PortType::Colour, _) => Shown::Fill(0.0),
                (_, value) => {
                    let (low, high) = ev.span(effects, inst, port, lt, 0)?;
                    Shown::Fill(value.map_or(0.0, |v| fill(v.as_f32(), low, high)))
                }
            };
            Some(Level {
                driver: inst.id,
                shown,
            })
        })
        .collect()
}

fn fill(value: f32, low: f32, high: f32) -> f32 {
    let at = (value - low.min(high)) / (high - low).abs();
    if at.is_finite() {
        at.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn shown_port(graph: &LayerGraph, inst: &EffectInstance) -> Option<(&'static str, PortType)> {
    let outputs = BUILTIN_DEFS
        .get(&inst.effect.match_name)?
        .signature()
        .outputs();
    let wired = graph.edges.iter().find_map(|e| match &e.from {
        OutputRef::Driver { node, port } if *node == inst.id => {
            outputs.iter().find(|p| p.id == port)
        }
        _ => None,
    });
    let heard = |p: &&Port| p.id == "level";
    if inst.effect.match_name == frequency_band::MATCH_NAME {
        return outputs.iter().find(heard).map(|p| (p.id, p.ty));
    }
    let main = || match inst.effect.match_name.as_str() {
        "beat_trigger" => outputs.iter().find(|p| p.id == "envelope"),
        _ => outputs.first(),
    };
    wired
        .or_else(main)
        .filter(|p| matches!(p.ty, PortType::Number | PortType::Colour))
        .map(|p| (p.id, p.ty))
}

impl Eval<'_> {
    fn span(
        &self,
        effects: &[EffectInstance],
        inst: &EffectInstance,
        port: &str,
        lt: f64,
        hops: u32,
    ) -> Option<(f32, f32)> {
        if hops >= MAX_HOPS {
            return None;
        }
        let row = |id: &str| self.row_at(inst, id, lt);
        let own = match (inst.effect.match_name.as_str(), port) {
            ("audio_level", audio_level::PEAK_PORT) => Some((0.0, 1.0)),
            ("audio_level", _) => Some((0.0, LOUD)),
            (frequency_band::MATCH_NAME, _) => Some((0.0, 1.0)),
            ("split", _)
            | ("beat_trigger", "pulse" | "envelope")
            | ("clone_index", "normalised" | "random") => Some((0.0, 1.0)),
            ("wiggle", _) => row("amount").map(|a| (-a, a)),
            ("remap", _) => row("out_low").zip(row("out_high")),
            (_, "value") => row("minimum").zip(row("maximum")),
            _ => None,
        };
        own.or_else(|| self.span_of_source(effects, inst, lt, hops))
            .or_else(|| self.span_of_target(effects, inst.id, port, lt, hops))
            .filter(|(low, high)| low != high)
    }

    fn span_of_source(
        &self,
        effects: &[EffectInstance],
        inst: &EffectInstance,
        lt: f64,
        hops: u32,
    ) -> Option<(f32, f32)> {
        if inst.effect.match_name != "smooth" {
            return None;
        }
        let from = self.graph.wire_into(&InputRef::Param {
            node: NodeRef::Driver(inst.id),
            port: "value".to_owned(),
        })?;
        match from {
            OutputRef::Driver { node, port } => {
                self.span(effects, self.graph.node(*node)?, port, lt, hops + 1)
            }
            _ => None,
        }
    }

    fn span_of_target(
        &self,
        effects: &[EffectInstance],
        driver: Uuid,
        port: &str,
        lt: f64,
        hops: u32,
    ) -> Option<(f32, f32)> {
        if hops >= MAX_HOPS {
            return None;
        }
        self.graph
            .edges
            .iter()
            .find_map(|e| match (&e.from, &e.to) {
                (
                    OutputRef::Driver { node, port: from },
                    InputRef::Param {
                        node: to,
                        port: row,
                    },
                ) if *node == driver && from == port => match to {
                    NodeRef::Effect(id) => slider(effects.iter().find(|fx| fx.id == *id)?, row),
                    NodeRef::Driver(id) => {
                        let next = self.graph.node(*id)?;
                        match (next.effect.match_name.as_str(), row.as_str()) {
                            ("remap", "value") => self
                                .row_at(next, "in_low", lt)
                                .zip(self.row_at(next, "in_high", lt)),
                            ("smooth", "value") => {
                                self.span_of_target(effects, *id, "value", lt, hops + 1)
                            }
                            _ => slider(next, row),
                        }
                    }
                    NodeRef::Source | NodeRef::Out => None,
                },
                _ => None,
            })
    }

    fn row_at(&self, inst: &EffectInstance, id: &str, lt: f64) -> Option<f32> {
        if let Some(wired) = self.input(inst.id, id, lt, 1) {
            return Some(wired.as_f32());
        }
        let def = BUILTIN_DEFS.get(&inst.effect.match_name)?;
        self.with_arena(|bag| {
            resolve_into_arena(
                def,
                inst,
                NodeRef::Driver(inst.id),
                lt,
                0.0,
                1.0,
                &MarkerContext::NONE,
                bag,
                self.context_at(lt),
                ResolvedDrivers::NONE,
            );
            bag.get(0)?.params.get(ParamId::new(id)).map(Value::as_f32)
        })
    }
}

fn slider(inst: &EffectInstance, row: &str) -> Option<(f32, f32)> {
    let def = Definition::get(&inst.effect.match_name)?;
    let kind = def.rows(inst).find(|p| p.id == row)?.kind;
    let (low, high) = match kind {
        ParamKind::Float { slider, .. } => slider,
        ParamKind::Slider { range, .. } => range,
        ParamKind::Int { slider, .. } => (slider.0 as f64, slider.1 as f64),
        ParamKind::Angle { .. } => (0.0, 360.0),
        _ => return None,
    };
    Some((low as f32, high as f32))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::anim::Property;
    use crate::fx::builtins::instantiate;
    use crate::graph::Edge;
    use crate::model::EffectValue;

    struct Steady(f32);

    impl AudioTap for Steady {
        fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
            None
        }

        fn strip(
            &self,
            _: Option<Uuid>,
            _: Option<Uuid>,
            _: f64,
            half: f64,
            out: &mut Vec<f32>,
        ) -> Option<f64> {
            let rate = 48_000.0;
            out.resize((2.0 * half * rate) as usize, self.0);
            Some(rate)
        }
    }

    fn driver(name: &str, rows: &[(&str, f64)]) -> EffectInstance {
        let mut inst = instantiate(name).unwrap();
        for (id, v) in rows {
            let row = inst.params.iter_mut().find(|p| p.id == *id).unwrap();
            row.value = EffectValue::Float(Property::fixed(*v));
        }
        inst
    }

    fn wire(from: &EffectInstance, port: &str, to: NodeRef, row: &str) -> Edge {
        Edge {
            from: OutputRef::Driver {
                node: from.id,
                port: port.to_owned(),
            },
            to: InputRef::Param {
                node: to,
                port: row.to_owned(),
            },
        }
    }

    fn read(graph: &LayerGraph, effects: &[EffectInstance], tap: &dyn AudioTap) -> Vec<Level> {
        let context = Arc::new(ExpressionContext::detached());
        levels(graph, effects, 0.0, context, Some(tap))
    }

    fn fill_of(graph: &LayerGraph, effects: &[EffectInstance], driver: &EffectInstance) -> f32 {
        let found = read(graph, effects, &Steady(LOUD / 2.0));
        match found.iter().find(|l| l.driver == driver.id).unwrap().shown {
            Shown::Fill(at) => at,
            Shown::Colour(c) => panic!("a colour {c:?}"),
        }
    }

    #[test]
    fn a_driver_that_feeds_nothing_still_shows_its_level() {
        let mut ears = instantiate("audio_level").unwrap();
        let graph = |ears: &EffectInstance| LayerGraph {
            nodes: vec![ears.clone()],
            ..LayerGraph::default()
        };
        assert!((fill_of(&graph(&ears), &[], &ears) - 0.5).abs() < 0.01);
        ears.enabled = false;
        assert_eq!(fill_of(&graph(&ears), &[], &ears), 0.0);
    }

    #[test]
    fn a_level_is_measured_along_the_chain_it_feeds() {
        let ears = instantiate("audio_level").unwrap();
        let remap = driver(
            "remap",
            &[
                ("in_high", f64::from(LOUD)),
                ("out_low", 20.0),
                ("out_high", 80.0),
            ],
        );
        let smooth = driver("smooth", &[("time", 0.0)]);
        let blur = instantiate("blur").unwrap();
        let graph = LayerGraph {
            edges: vec![
                wire(&ears, "amplitude", NodeRef::Driver(remap.id), "value"),
                wire(&remap, "value", NodeRef::Driver(smooth.id), "value"),
                wire(&smooth, "value", NodeRef::Effect(blur.id), "radius"),
            ],
            nodes: vec![ears.clone(), remap.clone(), smooth.clone()],
            ..LayerGraph::default()
        };
        let stack = [blur];
        for each in [&ears, &remap, &smooth] {
            let at = fill_of(&graph, &stack, each);
            assert!((at - 0.5).abs() < 0.01, "{}: {at}", each.effect.match_name);
        }
    }

    #[test]
    fn a_driver_with_no_range_of_its_own_is_measured_on_the_row_it_drives() {
        let sum = driver("math", &[("a", 30.0), ("b", 0.0)]);
        let blur = instantiate("blur").unwrap();
        let alone = LayerGraph {
            nodes: vec![sum.clone()],
            ..LayerGraph::default()
        };
        assert!(read(&alone, &[], &Steady(0.0)).is_empty());

        let (low, high) = slider(&blur, "radius").unwrap();
        let wired = LayerGraph {
            edges: vec![wire(&sum, "value", NodeRef::Effect(blur.id), "radius")],
            ..alone
        };
        let sent = read_value(&wired, &sum);
        let at = fill_of(&wired, &[blur], &sum);
        assert!((at - fill(sent, low, high)).abs() < 1e-4, "{at}");
    }

    fn read_value(graph: &LayerGraph, from: &EffectInstance) -> f32 {
        let InputRef::Param {
            node: NodeRef::Effect(effect),
            port,
        } = &graph.edges[0].to
        else {
            panic!("a wire out of {}", from.id);
        };
        let context = Arc::new(ExpressionContext::detached());
        super::super::driven_param(graph, *effect, port, (0.0, 0.0), context, None).unwrap() as f32
    }

    #[test]
    fn the_wire_picks_which_output_is_shown() {
        let beat = instantiate("beat_trigger").unwrap();
        let peak = instantiate("audio_level").unwrap();
        let cycle = instantiate("colour_cycle").unwrap();
        let points = instantiate("layer_points").unwrap();
        let blur = instantiate("blur").unwrap();
        let graph = LayerGraph {
            edges: vec![wire(&peak, "peak", NodeRef::Effect(blur.id), "radius")],
            nodes: vec![beat.clone(), peak.clone(), cycle.clone(), points.clone()],
            ..LayerGraph::default()
        };
        assert_eq!(shown_port(&graph, &beat).unwrap().0, "envelope");
        assert_eq!(shown_port(&graph, &peak).unwrap().0, "peak");
        assert!(shown_port(&graph, &points).is_none());
        let half = fill_of(&graph, &[blur], &peak);
        assert!((half - LOUD / 2.0).abs() < 0.01, "{half}");
        let shown = read(&graph, &[], &Steady(0.0));
        let colour = shown.iter().find(|l| l.driver == cycle.id).unwrap();
        assert!(matches!(colour.shown, Shown::Colour(_)));
    }
}
