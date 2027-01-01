use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::live::{self, Dial};
use super::{wire, Ask, Hearing, Reaction, ReactionError, Row};
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::expression::ExpressionContext;
use crate::fx::drivers::driven_param;
use crate::fx::drivers::hit_shape::Side;
use crate::fx::registry::AudioTap;
use crate::graph::LayerGraph;
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer, LayerKind};
use crate::time::{CompTime, FrameRate, Rational};

pub mod clip;

pub const SUBJECT: Uuid = Uuid::from_u128(0x7e71_3e00_0000_4000_8000_0000_0000_0001);
pub const SPEED: &str = "speed";

const KEY: &str = "reaction";
const NORMAL: f64 = 100.0;
const CLOSE: f64 = 5e-4;
const READS: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub graph: LayerGraph,
    pub was: Option<Property>,
}

pub enum Change<'a> {
    React(Reaction, Hearing),
    Swap(Reaction),
    Tune(Dial, f64),
    Bend(Side, &'a Property),
    Aim(Option<Uuid>),
    Shape(&'a [(&'a str, f64)]),
    Again,
}

#[must_use]
pub fn takes(layer: &Layer) -> bool {
    matches!(
        layer.kind,
        LayerKind::Footage { .. } | LayerKind::Precomp { .. }
    )
}

#[must_use]
pub fn reacts(layer: &Layer) -> bool {
    layer
        .retime
        .as_ref()
        .is_some_and(|map| map.extra.contains_key(KEY))
}

fn ask(reaction: Reaction, hearing: Hearing) -> Ask {
    Ask {
        reaction,
        hearing,
        amount: Some(NORMAL),
        at: 0.0,
    }
}

impl Recipe {
    #[must_use]
    pub fn of(layer: &Layer) -> Option<Self> {
        Self::read(layer.retime.as_ref()?)
    }

    #[must_use]
    pub fn read(map: &Property) -> Option<Self> {
        Self::deserialize(map.extra.get(KEY)?).ok()
    }

    fn written(&self) -> serde_json::Value {
        json!({ "graph": self.graph, "was": self.was })
    }

    pub fn band(&self) -> Option<Uuid> {
        live::live(&self.graph, SUBJECT, SPEED).map(|now| now.band)
    }

    pub fn changed(
        layer: &Layer,
        comp: &Composition,
        change: Change<'_>,
    ) -> Result<Self, ReactionError> {
        if !takes(layer) {
            return Err(ReactionError::NoControl);
        }
        let held = Self::of(layer);
        if let Change::React(reaction, hearing) = change {
            let rows = vec![Row {
                port: SPEED.to_owned(),
                base: NORMAL,
                amount: NORMAL,
                own: false,
            }];
            let fps = comp.frame_rate.fps();
            let ask = ask(reaction, hearing);
            return Ok(Self {
                graph: wire(fps, &LayerGraph::default(), SUBJECT, rows, ask)?,
                was: held.map_or_else(|| layer.retime.clone(), |held| held.was),
            });
        }
        let mut next = held.ok_or(ReactionError::NoControl)?;
        let graph = &next.graph;
        next.graph = match change {
            Change::Swap(to) => live::swap(comp, graph, (SUBJECT, None), SPEED, to, 0.0)?,
            Change::Tune(dial, value) => live::tune(comp, graph, SUBJECT, SPEED, dial, value)?,
            Change::Bend(side, to) => live::bend(graph, SUBJECT, SPEED, side, to)?,
            Change::Aim(at) => {
                let band = next.band().ok_or(ReactionError::NoBand)?;
                live::aim(graph, band, at)?
            }
            Change::Shape(rows) => {
                let band = next.band();
                let mut graph = next.graph;
                let ours = |n: &&mut EffectInstance| Some(n.id) == band;
                for node in graph.nodes.iter_mut().filter(ours) {
                    live::shape_band(node, rows, None);
                }
                graph
            }
            Change::React(..) | Change::Again => next.graph,
        };
        Ok(next)
    }

    #[must_use]
    pub fn unheard(&self, doc: &Document, comp: Uuid, layer: Uuid) -> Arc<Document> {
        let mut doc = doc.clone();
        let layers = doc.comp_mut(comp).map(|c| c.layers.iter_mut());
        for own in layers.into_iter().flatten().filter(|l| l.id == layer) {
            if takes(own) {
                own.retime.clone_from(&self.was);
            }
        }
        if let Some((comp, band)) = doc.comp_mut(comp).zip(self.band()) {
            clip::undo_all(comp, band);
        }
        Arc::new(doc)
    }

    pub fn bake(
        &self,
        doc: &Arc<Document>,
        rate: FrameRate,
        comp: Uuid,
        layer: &Layer,
        audio: &dyn AudioTap,
    ) -> Option<Property> {
        let offset = layer.start_offset.0;
        let row = doc
            .comp(comp)
            .and_then(|c| c.layers.iter().find(|l| l.id == layer.id))
            .map_or(offset, |l| l.start_offset.0);
        let mut context = Arc::new(ExpressionContext {
            document: Arc::clone(doc),
            comp: Some(comp),
            layer: Some(layer.id),
            comp_time: 0.0,
            current_depth: 0,
            inputs: None,
        });
        let mut speed = |lt: f64| {
            let time = lt + offset.to_f64();
            match Arc::get_mut(&mut context) {
                Some(own) => own.comp_time = time,
                None => {
                    let mut own = (*context).clone();
                    own.comp_time = time;
                    context = Arc::new(own);
                }
            }
            let read = driven_param(
                &self.graph,
                SUBJECT,
                SPEED,
                (time - row.to_f64(), time - row.to_f64()),
                Arc::clone(&context),
                Some(audio),
            );
            read.unwrap_or(NORMAL) / NORMAL
        };
        self.walk(rate, layer, &mut speed)
    }

    fn walk(
        &self,
        rate: FrameRate,
        layer: &Layer,
        speed: &mut dyn FnMut(f64) -> f64,
    ) -> Option<Property> {
        let mut before = layer.clone();
        before.retime.clone_from(&self.was);
        let offset = layer.start_offset.0;
        let first = rate.frame_at(layer.in_point);
        let mut last = rate.frame_at(layer.out_point);
        if rate.time_of_frame(last).ok()? < layer.out_point {
            last += 1;
        }
        let local = |frame: i64| {
            let CompTime(time) = rate.time_of_frame(frame).ok()?;
            time.checked_sub(offset).ok()
        };
        let mut time = local(first)?;
        let start = time.to_f64();
        let mut source = if reacts(layer) && covers(layer.retime.as_ref(), start) {
            layer.source_time_at(start)
        } else {
            before.source_time_at(start)
        };
        let mut was = before.source_time_at(start);
        let mut path = vec![(time, source)];
        for frame in first + 1..=last {
            let next = local(frame)?;
            let (from, span) = (time.to_f64(), next.to_f64() - time.to_f64());
            for i in 1..=READS {
                let share = |i: f64| from + span * i / f64::from(READS);
                let now = before.source_time_at(share(f64::from(i)));
                source += (now - was) * speed(share(f64::from(i) - 0.5));
                was = now;
            }
            source = source.max(0.0);
            time = next;
            path.push((time, source));
        }
        let keys: Vec<Keyframe> = thin(&path)
            .into_iter()
            .map(|(time, value)| Keyframe {
                time,
                value,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            })
            .collect();
        if keys.len() < 2 {
            return None;
        }
        let mut map = layer.retime.clone().unwrap_or_else(Property::zero);
        map.animation = Animation::Keyframed(keys);
        map.extra.insert(KEY.to_owned(), self.written());
        Some(map)
    }
}

pub(crate) fn relink(map: Option<&mut Property>, link: &mut dyn FnMut(&mut EffectValue)) {
    let Some(map) = map else {
        return;
    };
    let Some(mut told) = Recipe::read(map) else {
        return;
    };
    let before = told.clone();
    for row in told.graph.nodes.iter_mut().flat_map(|n| &mut n.params) {
        link(&mut row.value);
    }
    if told != before {
        map.extra.insert(KEY.to_owned(), told.written());
    }
}

pub(crate) fn relink_layer(layer: &mut Layer, link: &mut dyn FnMut(&mut EffectValue)) {
    relink(layer.retime.as_mut(), link);
    if let LayerKind::Sequence { clips } = &mut layer.kind {
        for clip in clips {
            relink(clip.retime.as_mut(), link);
        }
    }
}

pub fn stretch(
    map: &mut Property,
    (about, by): (Rational, Rational),
    plain: impl FnOnce() -> Option<Property>,
) {
    let Some(mut told) = Recipe::read(map) else {
        return;
    };
    let Some(mut was) = told.was.take().or_else(plain) else {
        return;
    };
    let Some(slower) = was.animation.stretched(about, by) else {
        return;
    };
    was.animation = slower;
    told.was = Some(was);
    map.extra.insert(KEY.to_owned(), told.written());
}

fn covers(map: Option<&Property>, at: f64) -> bool {
    matches!(map.map(|m| &m.animation), Some(Animation::Keyframed(keys))
        if keys.first().is_some_and(|k| k.time.to_f64() <= at + 1e-9)
            && keys.last().is_some_and(|k| k.time.to_f64() >= at))
}

fn thin(path: &[(Rational, f64)]) -> Vec<(Rational, f64)> {
    let Some(first) = path.first() else {
        return Vec::new();
    };
    let mut kept = vec![*first];
    let mut from = *first;
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for pair in path.windows(2) {
        let (before, now) = (pair[0], pair[1]);
        let slope = |from: (Rational, f64), by: f64| {
            (now.1 + by - from.1) / (now.0.to_f64() - from.0.to_f64())
        };
        if !(low..=high).contains(&slope(from, 0.0)) {
            kept.push(before);
            from = before;
            (low, high) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        low = low.max(slope(from, -CLOSE));
        high = high.min(slope(from, CLOSE));
    }
    if path.len() > 1 {
        kept.extend(path.last());
    }
    kept
}

#[cfg(test)]
mod tests;
