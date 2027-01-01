use super::*;
use lumit_core::fx::drivers::hit_shape::Side;
use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
use lumit_core::ops::Op;
use lumit_core::reactions::live::{self, Dial};
use lumit_core::reactions::retime::{self, clip, Recipe};
use lumit_core::reactions::{self, shapes, Ask, Hearing, Reaction};
use lumit_core::sequence::Clip;

pub mod retimed;

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BridgeHearing {
    Comp,
    Layer(uuid::Uuid),
    Band(uuid::Uuid),
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeBand {
    pub id: uuid::Uuid,
    pub from: f64,
    pub to: f64,
    pub floor: f64,
    pub ceiling: f64,
    pub threshold: f64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeDial {
    Amount,
    Speed,
    Steps,
    Base,
    Attack,
    Release,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeHitSide {
    Attack,
    Release,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeHitShape {
    pub attack: f64,
    pub release: f64,
    pub attack_curve: BridgeScalar,
    pub release_curve: BridgeScalar,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeReaction {
    pub effect: uuid::Uuid,
    pub reaction: Option<String>,
    pub band: BridgeBand,
    pub decay: f64,
    pub hears: Option<uuid::Uuid>,
    pub hears_clip: bool,
    pub keyed: bool,
    pub shared: bool,
    pub params: Vec<String>,
    pub amount: Option<f64>,
    pub speed: Option<f64>,
    pub steps: Option<f64>,
    pub base: Option<f64>,
    pub shape: Option<BridgeHitShape>,
    pub retime: bool,
    pub colours: Vec<BridgeListedColour>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeListedColour {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeReacting {
    pub effect: uuid::Uuid,
    pub params: Vec<String>,
    pub reaction: Option<String>,
    pub room: bool,
    pub adds: bool,
    pub band: Option<BridgeBand>,
    pub decay: f64,
    pub amount: Option<f64>,
    pub speed: Option<f64>,
    pub steps: Option<f64>,
    pub base: Option<f64>,
    pub shape: Option<BridgeHitShape>,
    pub colours: Vec<BridgeListedColour>,
    pub on: bool,
    pub parts: Vec<uuid::Uuid>,
}

impl BridgeReacting {
    #[frb(ignore)]
    fn of(graph: &LayerGraph, effect: uuid::Uuid, now: live::Live) -> Self {
        let node = graph.node(now.band);
        let shape = shape_of(&now);
        Self {
            effect,
            params: now.rows,
            reaction: now.reaction.map(|r| r.id().to_owned()),
            room: false,
            adds: true,
            band: node.filter(|n| still(graph, n)).map(|n| band_at(n, 0.0)),
            decay: node.and_then(|n| n.float_at("decay", 0.0)).unwrap_or(0.0),
            amount: now.amount,
            speed: now.speed,
            steps: now.steps,
            base: now.base,
            shape,
            colours: painted(&now.colours),
            on: now.on,
            parts: now.parts,
        }
    }
}

fn shape_of(now: &live::Live) -> Option<BridgeHitShape> {
    let [attack, release] = now.curves.as_ref()?;
    let read = |p| BridgeScalar::read_at(p, lumit_core::time::Rational::ZERO);
    Some(BridgeHitShape {
        attack: now.attack.unwrap_or(0.0),
        release: now.release.unwrap_or(0.0),
        attack_curve: read(attack),
        release_curve: read(release),
    })
}

fn side_of(side: BridgeHitSide) -> Side {
    match side {
        BridgeHitSide::Attack => Side::Attack,
        BridgeHitSide::Release => Side::Release,
    }
}

fn painted(colours: &[[f64; 4]]) -> Vec<BridgeListedColour> {
    let listed = colours.iter();
    listed
        .map(|[r, g, b, _]| BridgeListedColour {
            r: *r,
            g: *g,
            b: *b,
        })
        .collect()
}

fn still(graph: &LayerGraph, node: &EffectInstance) -> bool {
    let mut rows = BAND_ROWS.iter().chain(&["decay"]);
    rows.all(|row| held_still(graph, node, row))
}

#[frb(sync)]
#[must_use]
pub fn shapes_subject() -> uuid::Uuid {
    shapes::SUBJECT
}

#[frb(ignore)]
pub(crate) fn reacting(layer: &Layer) -> Vec<BridgeReacting> {
    let recipe = layer.retime.as_ref().filter(|_| retime::takes(layer));
    listed(recipe, &layer.graph, &layer.effects)
}

#[frb(ignore)]
pub(crate) fn reacting_clip(clip: &Clip) -> Vec<BridgeReacting> {
    let none = LayerGraph::default();
    let graph = clip.graph.as_deref().unwrap_or(&none);
    listed(clip.retime.as_ref(), graph, &clip.effects)
}

fn listed(
    map: Option<&lumit_core::anim::Property>,
    graph: &LayerGraph,
    effects: &[EffectInstance],
) -> Vec<BridgeReacting> {
    let mut found: Vec<BridgeReacting> = Vec::new();
    let recipe = map.and_then(Recipe::read);
    if let Some(r) = recipe {
        let now = live::live(&r.graph, retime::SUBJECT, retime::SPEED);
        found.extend(now.map(|now| BridgeReacting {
            parts: Vec::new(),
            ..BridgeReacting::of(&r.graph, retime::SUBJECT, now)
        }));
    }
    for edge in &graph.edges {
        let (effect, port) = match &edge.to {
            InputRef::Param {
                node: NodeRef::Effect(effect),
                port,
            } => (effect, port),
            InputRef::Param {
                node: NodeRef::Source,
                port,
            } if shapes::parse(port).is_some() => (&shapes::SUBJECT, port),
            _ => continue,
        };
        if found
            .iter()
            .any(|r| r.effect == *effect && r.params.contains(port))
        {
            continue;
        }
        let target = effects.iter().find(|e| e.id == *effect);
        if target.is_none() && *effect != shapes::SUBJECT {
            continue;
        }
        let tail = match &edge.from {
            OutputRef::Driver { node, .. } => graph.node(*node),
            _ => None,
        };
        if let Some(now) = live::live(graph, *effect, port) {
            found.push(BridgeReacting {
                room: target.is_some_and(reactions::keeps_room),
                adds: tail.is_some_and(|n| live::adds(graph, n)),
                ..BridgeReacting::of(graph, *effect, now)
            });
        }
    }
    own_parts(graph, effects, &mut found);
    found
}

fn own_parts(graph: &LayerGraph, effects: &[EffectInstance], found: &mut [BridgeReacting]) {
    let whole = found.to_vec();
    let inside = |to: &InputRef| match to {
        InputRef::Param { node, port } => whole.iter().any(|r| match node {
            NodeRef::Driver(id) => r.parts.contains(id),
            node => {
                !r.parts.is_empty() && live::subject(r.effect) == *node && r.params.contains(port)
            }
        }),
        InputRef::Matte { .. } => false,
    };
    let used_outside = |id: &uuid::Uuid| {
        graph.edges.iter().any(|e| {
            matches!(&e.from, OutputRef::Driver { node, .. } if node == id) && !inside(&e.to)
        })
    };
    for r in found {
        r.parts.retain(|id| !used_outside(id));
        let moved = effects.iter().find(|e| e.id == r.effect);
        if r.reaction.is_some() && moved.is_some_and(only_moved) {
            r.parts.push(r.effect);
        }
    }
}

fn only_moved(e: &EffectInstance) -> bool {
    let centred = ["x", "y"].iter().all(|axis| {
        e.float_at(&format!("position_{axis}"), 0.0) == e.float_at(&format!("anchor_{axis}"), 0.0)
    });
    let placed = ["anchor_x", "anchor_y", "position_x", "position_y"];
    e.enabled
        && centred
        && !moves(e)
        && reactions::keeps_room(e)
        && lumit_core::fx::builtins::instantiate("transform").is_some_and(|new| {
            let mut rows = e.params.iter();
            rows.all(|p| placed.contains(&p.id.as_str()) || new.param(&p.id) == Some(&p.value))
        })
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeHeard {
    pub sounds: bool,
    pub curve: Vec<f32>,
    pub level: f64,
    pub open: bool,
}

const BAND_ROWS: [&str; 5] = ["from", "to", "floor", "ceiling", "threshold"];

fn band_at(n: &EffectInstance, lt: f64) -> BridgeBand {
    let [from, to, floor, ceiling, threshold] =
        BAND_ROWS.map(|row| n.float_at(row, lt).unwrap_or(0.0));
    BridgeBand {
        id: n.id,
        from,
        to,
        floor,
        ceiling,
        threshold,
    }
}

fn band_rows(band: &BridgeBand) -> [(&'static str, f64); 5] {
    [
        ("from", band.from),
        ("to", band.to),
        ("floor", band.floor),
        ("ceiling", band.ceiling),
        ("threshold", band.threshold),
    ]
}

fn is_band(e: &EffectInstance) -> bool {
    e.effect.match_name == lumit_core::fx::drivers::frequency_band::MATCH_NAME
}

impl LayerReference {
    #[frb(sync)]
    pub fn react(
        &self,
        effect: Option<uuid::Uuid>,
        params: Vec<String>,
        reaction: String,
        hearing: BridgeHearing,
        frame: i64,
    ) -> Result<uuid::Uuid, BridgeError> {
        let layer = self.graph_subject()?;
        let comp = self.composition()?;
        let time = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?;
        let ask = Ask {
            reaction: Reaction::from_id(&reaction).ok_or(BridgeError::UnknownEffectName)?,
            hearing: hearing_of(hearing),
            amount: None,
            at: lumit_core::time::layer_time(time.0.to_f64(), layer.start_offset.0),
        };
        let rows: Vec<&str> = params.iter().map(String::as_str).collect();
        let Some(id) = effect else {
            let (effects, graph) = reactions::react_transform(&comp, &layer, &rows, ask)
                .map_err(|_| BridgeError::InvalidItem)?;
            let moved = room(&effects).ok_or(BridgeError::InvalidItem)?;
            self.commit_both(effects, graph)?;
            return Ok(moved);
        };
        if id == shapes::SUBJECT {
            let graph = shapes::react(&comp, &layer, &rows, ask);
            self.commit_graph(graph.map_err(|_| BridgeError::InvalidItem)?, None)?;
            return Ok(id);
        }
        let target = layer
            .effects
            .iter()
            .find(|e| e.id == id)
            .ok_or(BridgeError::InvalidItem)?;
        let graph = reactions::react(&comp, &layer.graph, target, &rows, ask)
            .map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)?;
        Ok(id)
    }

    #[frb(sync)]
    pub fn frequency_bands(&self, frame: i64) -> Result<Vec<BridgeBand>, BridgeError> {
        let layer = self.graph_subject()?;
        let time = self
            .composition()?
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?;
        let lt = lumit_core::time::layer_time(time.0.to_f64(), layer.start_offset.0);
        let bands = layer.graph.nodes.iter().filter(|n| is_band(n));
        Ok(bands.map(|n| band_at(n, lt)).collect())
    }

    #[frb(sync)]
    pub fn paste_band(&self, band: BridgeBand, onto: Vec<uuid::Uuid>) -> Result<(), BridgeError> {
        let mut graph = self.graph_subject()?.graph;
        let picked = graph
            .nodes
            .iter_mut()
            .filter(|n| is_band(n) && onto.contains(&n.id));
        for node in picked {
            live::shape_band(node, &band_rows(&band), None);
        }
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn reaction_on(
        &self,
        effect: Option<uuid::Uuid>,
        param: String,
        frame: i64,
    ) -> Result<Option<BridgeReaction>, BridgeError> {
        let layer = self.graph_subject()?;
        let Some(effect) = effect.or_else(|| room(&layer.effects)) else {
            return Ok(None);
        };
        let retimed = effect == retime::SUBJECT;
        let graph = match self.retime_recipe()? {
            Some(recipe) if retimed => recipe.graph,
            _ => layer.graph,
        };
        let Some(now) = live::live(&graph, effect, &param) else {
            return Ok(None);
        };
        let Some(node) = graph.node(now.band) else {
            return Ok(None);
        };
        let lt = lumit_core::time::layer_time(self.seconds_at(frame)?, layer.start_offset.0);
        let source = source_of(node);
        Ok(Some(BridgeReaction {
            effect,
            reaction: now.reaction.map(|r| r.id().to_owned()),
            band: band_at(node, lt),
            decay: node.float_at("decay", lt).unwrap_or(0.0),
            hears: (source != lumit_core::fx::drivers::audio_level::SOURCE_THIS_COMP)
                .then(|| node.layer_ref("audio"))
                .flatten(),
            hears_clip: source == lumit_core::fx::drivers::audio_level::SOURCE_CLIP,
            keyed: !still(&graph, node),
            shape: shape_of(&now),
            colours: painted(&now.colours),
            shared: now.shared,
            params: now.rows,
            amount: now.amount,
            speed: now.speed,
            steps: now.steps,
            base: now.base,
            retime: retimed,
        }))
    }

    #[frb(sync)]
    pub fn tune_reaction(
        &self,
        effect: uuid::Uuid,
        param: String,
        dial: BridgeDial,
        value: f64,
    ) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let comp = self.composition()?;
        let graph = live::tune(&comp, &layer.graph, effect, &param, dial_of(dial), value)
            .map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn switch_reaction(
        &self,
        effect: uuid::Uuid,
        param: String,
        on: bool,
    ) -> Result<(), BridgeError> {
        let graph = self.graph_subject()?.graph;
        let graph =
            live::switch(&graph, effect, &param, on).map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn bend_reaction(
        &self,
        effect: uuid::Uuid,
        param: String,
        side: BridgeHitSide,
        curve: BridgeScalar,
    ) -> Result<(), BridgeError> {
        let curve = curve.property_at(lumit_core::time::Rational::ZERO)?;
        let graph = self.graph_subject()?.graph;
        let graph = live::bend(&graph, effect, &param, side_of(side), &curve)
            .map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn paint_reaction(
        &self,
        effect: uuid::Uuid,
        param: String,
        colours: Vec<BridgeListedColour>,
    ) -> Result<(), BridgeError> {
        let colours: Vec<[f64; 3]> = colours.iter().map(|c| [c.r, c.g, c.b]).collect();
        let graph = self.graph_subject()?.graph;
        let graph = reactions::colours::paint(&graph, effect, &param, &colours)
            .map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn swap_reaction(
        &self,
        effect: uuid::Uuid,
        param: String,
        reaction: String,
        frame: i64,
    ) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let comp = self.composition()?;
        let to = Reaction::from_id(&reaction).ok_or(BridgeError::UnknownEffectName)?;
        let at = lumit_core::time::layer_time(self.seconds_at(frame)?, layer.start_offset.0);
        let target = layer.effects.iter().find(|e| e.id == effect);
        let graph = live::swap(&comp, &layer.graph, (effect, target), &param, to, at)
            .map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn remove_reaction(&self, effect: uuid::Uuid, param: String) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let graph =
            live::remove(&layer.graph, effect, &param).map_err(|_| BridgeError::InvalidItem)?;
        let own = live::subject(effect);
        let driven = graph
            .edges
            .iter()
            .any(|e| matches!(&e.to, InputRef::Param { node, .. } if *node == own));
        let spent =
            |e: &EffectInstance| e.id == effect && !driven && reactions::keeps_room(e) && !moves(e);
        if !layer.effects.iter().any(spent) {
            return self.commit_graph(graph, None);
        }
        let mut effects = layer.effects.clone();
        effects.retain(|e| !spent(e));
        let mut graph = graph;
        graph.prune_to(&effects);
        self.commit_both(effects, graph)
    }

    #[frb(sync)]
    pub fn shape_band(&self, band: BridgeBand, decay: f64, frame: i64) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let lt = lumit_core::time::layer_time(self.seconds_at(frame)?, layer.start_offset.0);
        let graph = shaped(layer.graph, &band, decay, lt);
        self.commit_graph(graph, None)
    }

    #[frb(sync)]
    pub fn aim_band(&self, id: uuid::Uuid, at: Option<uuid::Uuid>) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let graph = live::aim(&layer.graph, id, at).map_err(|_| BridgeError::InvalidItem)?;
        self.commit_graph(graph, None)
    }

    pub fn hear_band(
        &self,
        band: BridgeBand,
        decay: f64,
        frame: i64,
        low: f64,
        high: f64,
        points: u32,
    ) -> Result<BridgeHeard, BridgeError> {
        let doc = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            proj.store.snapshot()
        };
        let layer = self.graph_subject()?;
        let recipe = self
            .retime_recipe()?
            .filter(|r| r.graph.node(band.id).is_some());
        let doc = match &recipe {
            Some(recipe) => recipe.unheard(&doc, self.comp_id, self.layer_id),
            None => doc,
        };
        let graph = recipe.map_or_else(|| layer.graph.clone(), |recipe| recipe.graph);
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let seconds = self.seconds_at(frame)?;
        let lt = lumit_core::time::layer_time(seconds, layer.start_offset.0);
        let mut graph = shaped(graph, &band, decay, lt);
        let row = self.item()?.start_offset.0;
        let since = layer.start_offset.0.checked_sub(row);
        let since = since.map_err(|_| BridgeError::InvalidTime)?;
        lumit_core::preset::shift_keys(&mut graph.nodes, since);
        let lt = lumit_core::time::layer_time(seconds, row);
        let node = graph.node(band.id).ok_or(BridgeError::InvalidItem)?;
        let source = source_of(node);
        let whole = source == lumit_core::fx::drivers::audio_level::SOURCE_THIS_COMP;
        let hears = node.layer_ref("audio").filter(|_| !whole);
        let clip = node
            .clip_ref("clip")
            .filter(|_| source == lumit_core::fx::drivers::audio_level::SOURCE_CLIP);
        let tap = lumit_render::audio_tap::DocumentAudio::new(&doc, comp, seconds);
        let silent = BridgeHeard {
            sounds: false,
            curve: vec![lumit_audio::bands::FLOOR_DB; points as usize],
            level: 0.0,
            open: false,
        };
        if !whole && hears.is_none() {
            return Ok(silent);
        }
        let Some(heard) = tap.heard(hears, clip) else {
            return Ok(silent);
        };
        let at = seconds - node.float_at("offset", lt).unwrap_or(0.0) - heard.first;
        let step = (at / heard.grid.step_seconds()).round();
        let curve = if step < 0.0 {
            silent.curve
        } else {
            heard
                .grid
                .curve_db(step as usize, points as usize, low, high)
        };
        let context = std::sync::Arc::new(lumit_core::expression::ExpressionContext {
            document: doc.clone(),
            comp: Some(self.comp_id),
            layer: Some(self.layer_id),
            comp_time: seconds,
            current_depth: 0,
            inputs: None,
        });
        let probe = uuid::Uuid::nil();
        for port in ["level", "gate"] {
            graph.edges.push(Edge {
                from: OutputRef::Driver {
                    node: band.id,
                    port: port.to_owned(),
                },
                to: InputRef::Param {
                    node: NodeRef::Effect(probe),
                    port: port.to_owned(),
                },
            });
        }
        let read = |port: &str| {
            lumit_core::fx::drivers::driven_param(
                &graph,
                probe,
                port,
                (lt, lt),
                context.clone(),
                Some(&tap),
            )
            .unwrap_or(0.0)
        };
        Ok(BridgeHeard {
            sounds: true,
            curve,
            level: read("level"),
            open: read("gate") > 0.5,
        })
    }

    #[frb(ignore)]
    pub(super) fn seconds_at(&self, frame: i64) -> Result<f64, BridgeError> {
        let rate = self.composition()?.frame_rate;
        let time = rate.time_of_frame(frame);
        Ok(time.map_err(|_| BridgeError::InvalidTime)?.0.to_f64())
    }

    #[frb(ignore)]
    fn commit_both(
        &self,
        effects: Vec<EffectInstance>,
        graph: LayerGraph,
    ) -> Result<(), BridgeError> {
        if self.graph_clip.is_some() {
            return self.commit_graph(graph, Some(effects));
        }
        let (comp, layer) = (self.comp_id, self.layer_id);
        let ops = vec![
            Op::SetLayerEffects {
                comp,
                layer,
                effects,
            },
            Op::SetLayerGraph {
                comp,
                layer,
                graph: Box::new(graph),
            },
        ];
        self.commit(Op::Batch { ops })
    }
}

fn hearing_of(hearing: BridgeHearing) -> Hearing {
    match hearing {
        BridgeHearing::Comp => Hearing::Comp,
        BridgeHearing::Layer(id) => Hearing::Layer(id),
        BridgeHearing::Band(id) => Hearing::Band(id),
    }
}

fn dial_of(dial: BridgeDial) -> Dial {
    match dial {
        BridgeDial::Amount => Dial::Amount,
        BridgeDial::Speed => Dial::Speed,
        BridgeDial::Steps => Dial::Steps,
        BridgeDial::Base => Dial::Base,
        BridgeDial::Attack => Dial::Attack,
        BridgeDial::Release => Dial::Release,
    }
}

fn room(effects: &[EffectInstance]) -> Option<uuid::Uuid> {
    effects
        .iter()
        .rfind(|e| e.enabled && reactions::keeps_room(e))
        .map(|e| e.id)
}

fn source_of(node: &EffectInstance) -> u32 {
    match node.param("source") {
        Some(lumit_core::model::EffectValue::Choice(source)) => *source,
        _ => 0,
    }
}

fn moves(e: &EffectInstance) -> bool {
    e.params.iter().any(|p| {
        matches!(&p.value, lumit_core::model::EffectValue::Float(v)
            if !matches!(v.animation, lumit_core::anim::Animation::Static(_)))
    })
}

fn held_still(graph: &LayerGraph, node: &EffectInstance, row: &str) -> bool {
    let to = InputRef::Param {
        node: NodeRef::Driver(node.id),
        port: row.to_owned(),
    };
    graph.wire_into(&to).is_none()
        && !matches!(node.param(row), Some(lumit_core::model::EffectValue::Float(p))
            if !matches!(p.animation, lumit_core::anim::Animation::Static(_)))
}

fn shaped(mut graph: LayerGraph, band: &BridgeBand, decay: f64, lt: f64) -> LayerGraph {
    for node in graph.nodes.iter_mut() {
        if node.id == band.id && is_band(node) {
            live::shape_band(node, &band_rows(band), Some(lt));
            live::shape_band(node, &[("decay", decay)], Some(lt));
        }
    }
    graph
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
