use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{screen, Palette};
use crate::anim::{Animation, Property};
use crate::model::{Document, EffectValue, Layer, LayerKind, LinearColour};
use crate::ops::Op;
use crate::shape::modifier::ShapeEntry;
use crate::shape::ShapeItem;

const KEY: &str = "colour_links";
const SAME: f32 = 0.002;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColourLink {
    pub owner: Uuid,
    pub slot: String,
    pub palette: Uuid,
    pub colour: Uuid,
    #[serde(default)]
    pub mix: [f32; 3],
    #[serde(default)]
    pub amount: f32,
    #[serde(default)]
    pub shown: [f32; 3],
}

enum Held<'a> {
    Keyed(&'a mut [Property; 4]),
    Plain(&'a mut LinearColour),
}

impl Held<'_> {
    fn now(&self) -> Option<[f32; 3]> {
        match self {
            Self::Plain(LinearColour([r, g, b, _])) => Some([*r, *g, *b]),
            Self::Keyed([r, g, b, _]) => {
                let mut out = [0.0; 3];
                for (to, from) in out.iter_mut().zip([r, g, b]) {
                    let Animation::Static(v) = from.animation else {
                        return None;
                    };
                    *to = v as f32;
                }
                Some(out)
            }
        }
    }

    fn set(&mut self, rgb: [f32; 3]) {
        match self {
            Self::Plain(LinearColour(held)) => held[..3].copy_from_slice(&rgb),
            Self::Keyed(held) => {
                for (channel, v) in held.iter_mut().zip(rgb) {
                    channel.animation = Animation::Static(f64::from(v));
                }
            }
        }
    }
}

fn shape(entries: &mut [ShapeEntry], id: Uuid) -> Option<&mut ShapeItem> {
    entries.iter_mut().find_map(|entry| match entry {
        ShapeEntry::Item(item) => (item.id == id).then_some(item),
        ShapeEntry::Group(group) => shape(&mut group.entries, id),
        ShapeEntry::Modifier(_) => None,
    })
}

fn held<'a>(layer: &'a mut Layer, owner: Uuid, slot: &str) -> Option<Held<'a>> {
    if owner == layer.id {
        let LayerKind::Text { document } = &mut layer.kind else {
            return None;
        };
        return match slot {
            "fill" => Some(Held::Plain(&mut document.fill)),
            "stroke" => Some(Held::Plain(&mut document.style.stroke)),
            _ => None,
        };
    }
    if let LayerKind::Shape { contents } = &mut layer.kind {
        if let Some(item) = shape(contents, owner) {
            return match slot {
                "fill" => item.fill.as_mut(),
                "stroke" => item.stroke.as_mut(),
                "gradient" => item.gradient_colour.as_mut(),
                _ => None,
            }
            .map(Held::Keyed);
        }
    }
    let effect = layer
        .effects
        .iter_mut()
        .chain(&mut layer.styles)
        .find(|effect| effect.id == owner)?;
    let param = effect.params.iter_mut().find(|param| param.id == slot)?;
    match &mut param.value {
        EffectValue::Colour(channels) => Some(Held::Keyed(channels)),
        _ => None,
    }
}

fn light(shown: f32) -> f32 {
    if shown <= 0.040_45 {
        shown / 12.92
    } else {
        ((shown + 0.055) / 1.055).powf(2.4)
    }
}

fn alike(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (screen(*a) - screen(b)).abs() < SAME && (a - b).abs() < SAME.max(b * SAME))
}

fn resolved(link: &ColourLink, palettes: &[Palette]) -> Option<[f32; 3]> {
    let palette = palettes.iter().find(|p| p.id == link.palette)?;
    let swatch = palette.colours.iter().find(|c| c.id == Some(link.colour))?;
    let LinearColour([r, g, b, _]) = swatch.colour;
    let amount = link.amount.clamp(0.0, 1.0);
    let mut out = [r, g, b];
    for (channel, mix) in out.iter_mut().zip(link.mix) {
        *channel = light(*channel * (1.0 - amount) + mix * amount);
    }
    Some(out)
}

#[must_use]
pub fn of(layer: &Layer) -> Vec<ColourLink> {
    layer
        .extra
        .get(KEY)
        .and_then(|links| serde_json::from_value(links.clone()).ok())
        .unwrap_or_default()
}

pub(crate) fn put(layer: &mut Layer, links: &[ColourLink]) {
    match serde_json::to_value(links) {
        Ok(value) if !links.is_empty() => {
            layer.extra.insert(KEY.to_owned(), value);
        }
        _ => {
            layer.extra.remove(KEY);
        }
    }
}

pub(crate) fn renamed(layer: &mut Layer, rename: impl Fn(&mut Uuid)) {
    if !layer.extra.contains_key(KEY) {
        return;
    }
    let mut links = of(layer);
    for link in &mut links {
        rename(&mut link.owner);
    }
    put(layer, &links);
}

fn alive(layer: &mut Layer, link: &ColourLink) -> bool {
    held(layer, link.owner, &link.slot)
        .and_then(|held| held.now())
        .is_some_and(|now| alike(now, link.shown))
}

#[must_use]
pub fn live(layer: &Layer) -> Vec<ColourLink> {
    let links = of(layer);
    if links.is_empty() {
        return links;
    }
    let mut layer = layer.clone();
    links
        .into_iter()
        .filter(|link| alive(&mut layer, link))
        .collect()
}

#[must_use]
pub fn tie(layer: &Layer, wanted: Vec<ColourLink>, palettes: &[Palette]) -> Option<Layer> {
    let mut after = layer.clone();
    let mut links = live(layer);
    let mut tied = false;
    for mut link in wanted {
        let Some(rgb) = resolved(&link, palettes) else {
            continue;
        };
        let Some(mut held) = held(&mut after, link.owner, &link.slot) else {
            continue;
        };
        if held.now().is_none() {
            continue;
        }
        held.set(rgb);
        link.shown = rgb;
        links.retain(|l| l.owner != link.owner || l.slot != link.slot);
        links.push(link);
        tied = true;
    }
    put(&mut after, &links);
    tied.then_some(after)
}

#[must_use]
pub fn paint(layer: &Layer, spots: &[(Uuid, String)], rgb: [f32; 3]) -> Layer {
    let mut after = layer.clone();
    for (owner, slot) in spots {
        if let Some(mut held) = held(&mut after, *owner, slot).filter(|h| h.now().is_some()) {
            held.set(rgb);
        }
    }
    after
}

#[must_use]
pub fn untie(layer: &Layer, spots: &[(Uuid, String)]) -> Layer {
    let mut after = layer.clone();
    let mut links = live(layer);
    links.retain(|l| !spots.iter().any(|(o, s)| *o == l.owner && *s == l.slot));
    put(&mut after, &links);
    after
}

fn follow(layer: &Layer, palettes: &[Palette]) -> Layer {
    let mut after = layer.clone();
    let mut links = live(layer);
    links.retain_mut(|link| {
        let Some(rgb) = resolved(link, palettes) else {
            return false;
        };
        if let Some(mut held) = held(&mut after, link.owner, &link.slot) {
            held.set(rgb);
        }
        link.shown = rgb;
        true
    });
    put(&mut after, &links);
    after
}

fn point(layer: &Layer, palettes: &[Palette], to: &Palette) -> Layer {
    let mut turned = layer.clone();
    let mut links = live(layer);
    for link in &mut links {
        let place = palettes
            .iter()
            .find(|p| p.id == link.palette)
            .and_then(|p| p.colours.iter().position(|c| c.id == Some(link.colour)));
        if let Some(id) = place.and_then(|i| to.colours.get(i)).and_then(|c| c.id) {
            link.palette = to.id;
            link.colour = id;
        }
    }
    put(&mut turned, &links);
    follow(&turned, palettes)
}

#[must_use]
pub fn ops_between(comp: Uuid, before: &Layer, after: &Layer) -> Vec<Op> {
    let layer = before.id;
    let mut ops = Vec::new();
    if before.kind != after.kind {
        match &after.kind {
            LayerKind::Shape { contents } => ops.push(Op::SetShapeContents {
                comp,
                layer,
                contents: contents.clone(),
            }),
            LayerKind::Text { document } => ops.push(Op::SetTextDocument {
                comp,
                layer,
                document: document.clone(),
                graph: None,
            }),
            _ => {}
        }
    }
    if before.effects != after.effects {
        ops.push(Op::SetLayerEffects {
            comp,
            layer,
            effects: after.effects.clone(),
        });
    }
    if before.styles != after.styles {
        ops.push(Op::SetLayerStyles {
            comp,
            layer,
            styles: after.styles.clone(),
        });
    }
    let links = of(after);
    if of(before) != links {
        ops.push(Op::SetLayerColourLinks { comp, layer, links });
    }
    ops
}

fn across(doc: &Document, change: impl Fn(&Layer) -> Layer) -> Vec<Op> {
    doc.comps()
        .flat_map(|comp| comp.layers.iter().map(move |layer| (comp.id, layer)))
        .filter(|(_, layer)| layer.extra.contains_key(KEY) && !layer.switches.locked)
        .flat_map(|(comp, layer)| ops_between(comp, layer, &change(layer)))
        .collect()
}

#[must_use]
pub fn followed(doc: &Document, palettes: &[Palette]) -> Vec<Op> {
    across(doc, |layer| follow(layer, palettes))
}

#[must_use]
pub fn pointed_at(doc: &Document, to: Uuid) -> Vec<Op> {
    let Some(to) = doc.palettes.iter().find(|p| p.id == to) else {
        return Vec::new();
    };
    across(doc, |layer| point(layer, &doc.palettes, to))
}
