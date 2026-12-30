pub mod frame;
pub mod links;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::anim::Property;
use crate::comp_graph::GraphNode;
use crate::fx::builtins::param_visible;
use crate::fx::enabled::param_enabled;
use crate::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour,
    ProjectItem, Swatch, TextDocument,
};
use crate::nesting::MOST_NESTED;
use crate::sequence::ClipSource;
use crate::shape::{colour, modifier, ShapeItem};

pub const MAX_COLOURS: usize = 64;

const CHANNEL_EFFECTS: [&str; 3] = ["correction", "chromatic_aberration", "rgb_split"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub colours: Vec<Swatch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub board: Vec<BoardRow>,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardRow {
    pub height: f32,
    pub widths: Vec<f32>,
}

#[must_use]
pub fn of_composition(doc: &Document, comp: Uuid, t: f64) -> Vec<[f32; 3]> {
    let mut found = Found {
        doc,
        colours: Vec::new(),
        met: HashSet::new(),
        comps: HashSet::new(),
        within: 0,
    };
    found.item(comp, t);
    found.colours
}

struct Found<'a> {
    doc: &'a Document,
    colours: Vec<[f32; 3]>,
    met: HashSet<[u8; 3]>,
    comps: HashSet<Uuid>,
    within: usize,
}

impl Found<'_> {
    fn linear(&mut self, LinearColour([r, g, b, a]): LinearColour) {
        if a <= 0.0 || self.colours.len() >= MAX_COLOURS || ![r, g, b].iter().all(|v| v.is_finite())
        {
            return;
        }
        let peak = r.max(g).max(b).max(1.0);
        let shown = [r, g, b].map(|v| screen(v / peak));
        if self.met.insert(shown.map(|v| (v * 255.0).round() as u8)) {
            self.colours.push(shown);
        }
    }

    fn keyed(&mut self, channels: &[Property; 4], t: f64) {
        self.linear(colour::mixed_at(channels, t, self.doc.colour_mixing));
    }

    fn item(&mut self, id: Uuid, t: f64) {
        match self.doc.item(id) {
            Some(ProjectItem::Solid(solid)) => self.linear(solid.colour),
            Some(ProjectItem::Composition(comp))
                if self.within < MOST_NESTED && self.comps.insert(id) =>
            {
                self.within += 1;
                self.comp(comp, t);
                self.within -= 1;
            }
            _ => {}
        }
    }

    fn comp(&mut self, comp: &Composition, t: f64) {
        for node in comp.graph.iter().flat_map(|graph| &graph.nodes) {
            match node {
                GraphNode::Fx(effect) => self.effect(effect, t),
                GraphNode::Read { item, .. } => self.item(*item, t),
                GraphNode::Input { .. } | GraphNode::Output { .. } => {}
            }
        }
        for layer in comp.layers.iter().filter(|layer| layer.switches.visible) {
            self.layer(layer, t - layer.start_offset.0.to_f64());
        }
        for effect in comp.groups.iter().flat_map(|group| &group.effects) {
            self.effect(effect, t);
        }
    }

    fn layer(&mut self, layer: &Layer, t: f64) {
        match &layer.kind {
            LayerKind::Solid { def } if layer.own_colour_is_plain() => self.item(*def, t),
            LayerKind::Solid { .. } => {
                if let Some(base) = layer.own_colour(self.doc) {
                    self.linear(layer.shaded(base, &|p| p.value_at(t)));
                }
            }
            LayerKind::Precomp { comp } => self.item(*comp, t),
            LayerKind::Text { document } => {
                self.text(document, layer.shaded(document.fill, &|p| p.value_at(t)));
            }
            LayerKind::Shape { contents } => {
                for item in modifier::items(contents) {
                    self.shape(item, t);
                }
            }
            LayerKind::Sequence { clips } => {
                for clip in clips.iter() {
                    match clip.source {
                        ClipSource::Solid(id) => {
                            if let Some(solid) = self.doc.solid(id) {
                                let read = |p: &crate::anim::Property| p.value_at(t);
                                self.linear(layer.clip_colour(self.doc, solid.colour, &read));
                            }
                        }
                        ClipSource::Comp(id) => self.item(id, t),
                        _ => {}
                    }
                    if clip.fx {
                        for effect in &clip.effects {
                            self.effect(effect, t);
                        }
                    }
                }
            }
            _ => {}
        }
        if layer.switches.fx {
            for effect in layer.effects.iter().chain(&layer.styles) {
                self.effect(effect, t);
            }
        }
    }

    fn text(&mut self, document: &TextDocument, fill: LinearColour) {
        let style = &document.style;
        for (on, colour) in [
            (style.fill_on, fill),
            (style.stroke_on, style.stroke),
            (style.plate_on, style.plate),
        ] {
            if on {
                self.linear(colour);
            }
        }
    }

    fn shape(&mut self, item: &ShapeItem, t: f64) {
        if item.hidden {
            return;
        }
        if let Some(fill) = item.fill_shown() {
            self.keyed(fill, t);
            if item.gradient != 0 {
                for stop in &item.gradient_stops {
                    self.keyed(&stop.colour, t);
                }
                self.far_end(item.gradient_colour.as_ref(), t);
            }
        }
        if let Some(stroke) = item.stroke_shown() {
            self.keyed(stroke, t);
            if let Some(ramp) = item.stroke_gradient.as_ref().filter(|ramp| ramp.kind != 0) {
                for stop in &ramp.stops {
                    self.keyed(&stop.colour, t);
                }
                self.far_end(ramp.colour.as_ref(), t);
            }
        }
    }

    fn far_end(&mut self, colour: Option<&[Property; 4]>, t: f64) {
        match colour {
            Some(colour) => self.keyed(colour, t),
            None => self.linear(LinearColour::BLACK),
        }
    }

    fn effect(&mut self, effect: &EffectInstance, t: f64) {
        if !effect.enabled || CHANNEL_EFFECTS.contains(&effect.effect.match_name.as_str()) {
            return;
        }
        for param in &effect.params {
            if !param_visible(effect, &param.id) || !param_enabled(effect, &param.id) {
                continue;
            }
            match &param.value {
                EffectValue::Colour(channels) => self.keyed(channels, t),
                EffectValue::Gradient(ramp) => {
                    for stop in &ramp.stops {
                        self.keyed(&stop.colour, t);
                    }
                }
                _ => {}
            }
        }
    }
}

fn screen(linear: f32) -> f32 {
    let v = linear.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests;
