use std::borrow::Cow;
use std::sync::Arc;

use uuid::Uuid;

pub mod colours;
pub mod live;
pub mod retime;
pub mod shapes;

use crate::anim::Property;
use crate::expression::ExpressionContext;
use crate::fx::builtins;
use crate::fx::drivers::{audio_level::SOURCE_LAYER, expression, frequency_band, hit_shape};
use crate::fx::schema::ParamKind;
use crate::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
use crate::model::{Composition, EffectInstance, EffectValue, Layer, LayerKind, TransformGroup};
use crate::sequence::{effect_stack::is_intrinsic, geometry::read_group};

pub const ROOM_KEY: &str = "reaction_room";

const STEPS: f64 = 4.0;
const SHARE: f64 = 0.05;
const FALL: f64 = 0.25;
const SPEED: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    Pulse,
    PulseRunning,
    Oscillate,
    OscillateRunning,
    Wiggle,
    Strobe,
    Gate,
    Step,
    StepBack,
    Rise,
    Bounce,
    Shape,
}

impl Reaction {
    pub const ALL: [(&'static str, Reaction); 12] = [
        ("pulse", Reaction::Pulse),
        ("pulse_running", Reaction::PulseRunning),
        ("oscillate", Reaction::Oscillate),
        ("oscillate_running", Reaction::OscillateRunning),
        ("wiggle", Reaction::Wiggle),
        ("strobe", Reaction::Strobe),
        ("gate", Reaction::Gate),
        ("step", Reaction::Step),
        ("step_back", Reaction::StepBack),
        ("rise", Reaction::Rise),
        ("bounce", Reaction::Bounce),
        ("shape", Reaction::Shape),
    ];

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().find(|(n, _)| *n == id).map(|(_, r)| *r)
    }

    #[must_use]
    pub fn id(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, r)| *r == self)
            .map_or("", |(n, _)| *n)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hearing {
    Comp,
    Layer(Uuid),
    Band(Uuid),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ask {
    pub reaction: Reaction,
    pub hearing: Hearing,
    pub amount: Option<f64>,
    pub at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReactionError {
    #[error("The effect has no control that takes a number by that name.")]
    NoControl,
    #[error("Only a layer with a picture of its own can move with the sound.")]
    NoPicture,
    #[error("That frequency band is not on this layer.")]
    NoBand,
    #[error("Lumit could not build the reaction.")]
    NotBuilt,
}

enum Head {
    Unit(OutputRef),
    Moved(OutputRef),
}

struct Chain {
    reaction: Reaction,
    nodes: Vec<EffectInstance>,
    edges: Vec<Edge>,
}

impl Chain {
    fn mint(
        &mut self,
        name: &str,
        part: &str,
        rows: &[(&str, f64)],
    ) -> Result<Uuid, ReactionError> {
        let mut node = builtins::instantiate(name).ok_or(ReactionError::NotBuilt)?;
        if !part.is_empty() {
            live::mark(&mut node, self.reaction, part);
        }
        for (id, value) in rows {
            set_number(&mut node, id, *value)?;
        }
        let id = node.id;
        self.nodes.push(node);
        Ok(id)
    }

    fn wire(&mut self, from: OutputRef, node: Uuid, port: &str) {
        let node = NodeRef::Driver(node);
        let port = port.to_owned();
        self.edges.push(Edge {
            from,
            to: InputRef::Param { node, port },
        });
    }

    fn math(
        &mut self,
        part: &str,
        op: u32,
        a: OutputRef,
        b: f64,
    ) -> Result<OutputRef, ReactionError> {
        let node = self.mint("math", part, &[("operation", f64::from(op)), ("b", b)])?;
        self.wire(a, node, "a");
        Ok(value_of(node))
    }

    fn written(
        &mut self,
        part: &str,
        text: &str,
        inputs: &[Result<OutputRef, f64>],
    ) -> Result<OutputRef, ReactionError> {
        let id = self.mint("expression", part, &[])?;
        let node = self.nodes.last_mut().ok_or(ReactionError::NotBuilt)?;
        expression::set_source(node, text);
        let mut wires = Vec::new();
        for input in inputs {
            let port = expression::add_input(node).ok_or(ReactionError::NotBuilt)?;
            match input {
                Ok(from) => wires.push((from.clone(), port)),
                Err(value) => match node.params.iter_mut().find(|p| p.id == port) {
                    Some(row) => row.value = EffectValue::Float(Property::fixed(*value)),
                    None => node.params.push(crate::model::EffectParam::new(
                        port,
                        EffectValue::Float(Property::fixed(*value)),
                    )),
                },
            }
        }
        for (from, port) in wires {
            self.wire(from, id, port);
        }
        Ok(value_of(id))
    }
}

fn set_number(node: &mut EffectInstance, id: &str, value: f64) -> Result<(), ReactionError> {
    let row = node
        .params
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or(ReactionError::NotBuilt)?;
    row.value = match &row.value {
        EffectValue::Float(_) => EffectValue::Float(Property::fixed(value)),
        EffectValue::Choice(_) => EffectValue::Choice(value as u32),
        EffectValue::Bool(_) => EffectValue::Bool(value != 0.0),
        _ => return Err(ReactionError::NotBuilt),
    };
    Ok(())
}

fn out(node: Uuid, port: &str) -> OutputRef {
    let port = port.to_owned();
    OutputRef::Driver { node, port }
}

fn value_of(node: Uuid) -> OutputRef {
    out(node, "value")
}

struct Row {
    port: String,
    base: f64,
    amount: f64,
    own: bool,
}

pub(crate) const OWN: &str = "own";

fn reach(base: f64, floor: f64, top: f64) -> f64 {
    let half = (top - floor) * 0.5;
    if base + half <= top {
        half
    } else if base - half >= floor {
        -half
    } else {
        top - base
    }
}

fn row_of(effect: &EffectInstance, port: &str, at: f64) -> Option<Row> {
    let def = builtins::def(&effect.effect.match_name)?;
    let mut rows = def.schema().params.iter().chain(def.derived(effect));
    let row = rows.find(|p| p.id == port)?;
    let (low, high, hard) = match &row.kind {
        ParamKind::Float { slider, hard, .. } => (slider.0, slider.1, hard.0.zip(hard.1)),
        ParamKind::Slider { range, .. } => (range.0, range.1, Some(*range)),
        ParamKind::Int { slider, hard, .. } => (
            slider.0 as f64,
            slider.1 as f64,
            hard.0.zip(hard.1).map(|(a, b)| (a as f64, b as f64)),
        ),
        ParamKind::Angle { .. } => (0.0, 360.0, None),
        _ => return None,
    };
    let base = effect.float_at(port, at)?;
    let span = (high - low).abs().max(1e-3);
    let amount = match hard {
        Some((floor, top)) => reach(base, floor, top),
        None => span * SHARE,
    };
    Some(Row {
        port: port.to_owned(),
        base,
        amount,
        own: true,
    })
}

fn band(graph: &LayerGraph, chain: &mut Chain, hearing: Hearing) -> Result<Uuid, ReactionError> {
    if let Hearing::Band(id) = hearing {
        return graph
            .nodes
            .iter()
            .find(|n| n.id == id && n.effect.match_name == frequency_band::MATCH_NAME)
            .map(|n| n.id)
            .ok_or(ReactionError::NoBand);
    }
    let id = chain.mint(frequency_band::MATCH_NAME, "", &[("decay", FALL)])?;
    if let Hearing::Layer(layer) = hearing {
        let node = chain.nodes.last_mut().ok_or(ReactionError::NotBuilt)?;
        set_number(node, "source", f64::from(SOURCE_LAYER))?;
        for row in node.params.iter_mut().filter(|p| p.id == "audio") {
            row.value = EffectValue::Layer(Some(layer));
        }
    }
    Ok(id)
}

const STEP_BACK: &str = "(max(input_2 - 1.0, 1.0) \
    - abs(input_1 % (2.0 * max(input_2 - 1.0, 1.0)) - max(input_2 - 1.0, 1.0))) * input_3";
const RISE: &str = "min(input_2, 1.0) * input_1 * input_3";
const BOUNCE: &str = "min(input_2, 1.0) * input_3 \
    * exp(-4.0 / 3.0 * input_4 * input_1) * cos(2.0 * 3.14159265 * input_4 * input_1)";
const BOUNCES: f64 = 3.0;

fn head(
    chain: &mut Chain,
    ear: Uuid,
    reaction: Reaction,
    amount: f64,
    fps: f64,
) -> Result<Head, ReactionError> {
    let level = out(ear, "level");
    let total = out(ear, "total");
    let count = out(ear, "count");
    let since = out(ear, "since");
    let wave = |shape: u32, low: f64, frequency: f64| {
        [
            ("shape", f64::from(shape)),
            ("minimum", low),
            ("maximum", amount),
            ("frequency", frequency),
        ]
    };
    Ok(match reaction {
        Reaction::Pulse => Head::Unit(level),
        Reaction::PulseRunning => Head::Unit(total),
        Reaction::Gate => Head::Unit(out(ear, "gate")),
        Reaction::Oscillate | Reaction::Strobe => {
            let rows = match reaction {
                Reaction::Strobe => wave(2, 0.0, fps / 4.0),
                _ => wave(0, -amount, SPEED),
            };
            let part = match reaction {
                Reaction::Strobe => "flash",
                _ => "swing",
            };
            let oscillator = chain.mint("oscillator", part, &rows)?;
            let scaled = chain.math("loud", 2, value_of(oscillator), 0.0)?;
            let node = chain
                .nodes
                .last()
                .map(|n| n.id)
                .ok_or(ReactionError::NotBuilt)?;
            chain.wire(level, node, "b");
            Head::Moved(scaled)
        }
        Reaction::OscillateRunning => {
            let phase = chain.math("phase", 2, total, 360.0 * SPEED)?;
            let oscillator = chain.mint("oscillator", "arc", &wave(0, -amount, 0.0))?;
            chain.wire(phase, oscillator, "phase");
            Head::Moved(value_of(oscillator))
        }
        Reaction::Wiggle => {
            let size = chain.math("size", 2, level, amount)?;
            let wiggle = chain.mint("wiggle", "wander", &[("frequency", 4.0)])?;
            chain.wire(size, wiggle, "amount");
            Head::Moved(value_of(wiggle))
        }
        Reaction::Step => {
            let step = chain.math("steps", 6, count, STEPS)?;
            Head::Moved(chain.math("rate", 2, step, amount / STEPS)?)
        }
        Reaction::StepBack => Head::Moved(chain.written(
            "turn",
            STEP_BACK,
            &[Ok(count), Err(STEPS), Err(amount / STEPS)],
        )?),
        Reaction::Rise => {
            Head::Moved(chain.written("climb", RISE, &[Ok(since), Ok(count), Err(amount)])?)
        }
        Reaction::Bounce => Head::Moved(chain.written(
            "bounce",
            BOUNCE,
            &[Ok(since), Ok(count), Err(amount), Err(BOUNCES)],
        )?),
        Reaction::Shape => {
            let shape = chain.mint(hit_shape::MATCH_NAME, live::SHAPE, &[("amount", amount)])?;
            chain.wire(since, shape, "since");
            chain.wire(count, shape, "count");
            Head::Moved(value_of(shape))
        }
    })
}

pub fn react(
    comp: &Composition,
    graph: &LayerGraph,
    effect: &EffectInstance,
    ports: &[&str],
    ask: Ask,
) -> Result<LayerGraph, ReactionError> {
    react_at_rate(comp.frame_rate.fps(), graph, effect, ports, ask)
}

pub(crate) fn react_at_rate(
    fps: f64,
    graph: &LayerGraph,
    effect: &EffectInstance,
    ports: &[&str],
    ask: Ask,
) -> Result<LayerGraph, ReactionError> {
    if let [port] = ports {
        if let Some(own) = effect.colour_at(port, ask.at) {
            let target = NodeRef::Effect(effect.id);
            return colours::react(graph, target, (*port, own), ask);
        }
    }
    let rows: Vec<Row> = ports
        .iter()
        .map(|port| row_of(effect, port, ask.at).ok_or(ReactionError::NoControl))
        .collect::<Result<_, _>>()?;
    wire(fps, graph, effect.id, rows, ask)
}

fn wire(
    fps: f64,
    graph: &LayerGraph,
    effect: Uuid,
    rows: Vec<Row>,
    ask: Ask,
) -> Result<LayerGraph, ReactionError> {
    let amount = ask
        .amount
        .or_else(|| rows.first().map(|r| r.amount))
        .ok_or(ReactionError::NoControl)?;
    let mut chain = Chain {
        reaction: ask.reaction,
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    let ear = band(graph, &mut chain, ask.hearing)?;
    let mut head = head(&mut chain, ear, ask.reaction, amount, fps)?;
    if let (Head::Unit(from), true) = (&head, rows.iter().all(|r| r.own)) {
        head = Head::Moved(chain.math("size", 2, from.clone(), amount)?);
    }
    let mut graph = graph.clone();
    for row in rows {
        let from = match &head {
            Head::Moved(from) => {
                let part = if row.own { OWN } else { "base" };
                chain.math(part, 0, from.clone(), row.base)?
            }
            Head::Unit(from) => {
                let ends = [
                    ("clamp", 0.0),
                    ("out_low", row.base),
                    ("out_high", row.base + amount),
                ];
                let remap = chain.mint("remap", "ends", &ends)?;
                chain.wire(from.clone(), remap, "value");
                value_of(remap)
            }
        };
        let to = InputRef::Param {
            node: live::subject(effect),
            port: row.port,
        };
        graph.edges.retain(|e| e.to != to);
        chain.edges.push(Edge { from, to });
    }
    graph.nodes.extend(chain.nodes);
    graph.edges.extend(chain.edges);
    Ok(graph)
}

#[must_use]
pub fn keeps_room(e: &EffectInstance) -> bool {
    e.effect.match_name == "transform" && e.extra.contains_key(ROOM_KEY)
}

struct Home<'a> {
    effect: &'a EffectInstance,
    transform: &'a TransformGroup,
    since: f64,
}

fn home(context: &ExpressionContext, effect: Uuid) -> Option<Home<'_>> {
    let comp = context.document.comp(context.comp?)?;
    let layer = comp.layers.iter().find(|l| Some(l.id) == context.layer)?;
    if let Some(effect) = layer.effects.iter().find(|e| e.id == effect) {
        return Some(Home {
            effect,
            transform: &layer.transform,
            since: 0.0,
        });
    }
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    clips.iter().find_map(|clip| {
        let placed = clip.placement.as_deref().map(|p| &p.transform);
        Some(Home {
            effect: clip.effects.iter().find(|e| e.id == effect)?,
            transform: placed.unwrap_or(&layer.transform),
            since: clip.place_start.to_f64(),
        })
    })
}

#[must_use]
pub(crate) fn turn(e: &EffectInstance, context: &Arc<ExpressionContext>, lt: f64) -> [f64; 2] {
    let told = e.extra.get(ROOM_KEY).and_then(|told| told.as_array());
    let Some([Some(x), Some(y)]) = told.map(|at| [0, 1].map(|i| at.get(i)?.as_f64())) else {
        return [0.0; 2];
    };
    let Some(home) = home(context, e.id) else {
        return [0.0; 2];
    };
    let now = |p: &Property| p.value_at_with_context(lt - home.since, Arc::clone(context));
    let anchor = home.transform;
    [now(&anchor.anchor_x) - x, now(&anchor.anchor_y) - y]
}

pub fn react_transform(
    comp: &Composition,
    layer: &Layer,
    ports: &[&str],
    ask: Ask,
) -> Result<(Vec<EffectInstance>, LayerGraph), ReactionError> {
    let no_picture = matches!(
        layer.kind,
        LayerKind::Camera { .. } | LayerKind::Light { .. } | LayerKind::Null
    );
    if layer.audio_only || no_picture {
        return Err(ReactionError::NoPicture);
    }
    let mut effects = layer.effects.clone();
    if !effects.iter().any(|e| e.enabled && keeps_room(e)) {
        let mut made = builtins::instantiate("transform").ok_or(ReactionError::NotBuilt)?;
        let own = effects.iter().find(|e| is_intrinsic(e)).map(read_group);
        let own = own.map_or(Cow::Borrowed(&layer.transform), Cow::Owned);
        let anchor = [&own.anchor_x, &own.anchor_y].map(|p| p.value_at(ask.at));
        for (axis, at) in ["x", "y"].iter().zip(anchor) {
            set_number(&mut made, &format!("anchor_{axis}"), at)?;
            set_number(&mut made, &format!("position_{axis}"), at)?;
        }
        made.extra
            .insert(ROOM_KEY.to_owned(), serde_json::json!(anchor));
        effects.push(made);
    }
    let moved = effects
        .iter()
        .rfind(|e| e.enabled && keeps_room(e))
        .ok_or(ReactionError::NotBuilt)?;
    let graph = react(comp, &layer.graph, moved, ports, ask)?;
    Ok((effects, graph))
}

#[cfg(test)]
mod tests;
