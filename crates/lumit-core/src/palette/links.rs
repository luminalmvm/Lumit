use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{screen, Palette};
use crate::anim::{Animation, Property};
use crate::model::own_colour::{own_solid_ops, set_solid_ops, solid_users};
use crate::model::{
    Document, EffectValue, Layer, LayerKind, LinearColour, SolidDef, TransformProp,
};
use crate::ops::{apply, Op};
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
    pub shown: [f32; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Coloured {
    pub layer: Layer,
    pub solid: Option<SolidDef>,
}

impl Coloured {
    #[must_use]
    pub fn of(doc: &Document, layer: &Layer) -> Self {
        let solid = match &layer.kind {
            LayerKind::Solid { def } => doc.solid(*def).cloned(),
            _ => None,
        };
        Self {
            layer: layer.clone(),
            solid,
        }
    }
}

enum Held<'a> {
    Keyed(&'a mut [Property]),
    Plain(&'a mut LinearColour),
}

impl Held<'_> {
    fn now(&self) -> Option<[f32; 3]> {
        match self {
            Self::Plain(LinearColour([r, g, b, _])) => Some([*r, *g, *b]),
            Self::Keyed(channels) => {
                let mut out = [0.0; 3];
                for (to, from) in out.iter_mut().zip(channels.iter()) {
                    let Animation::Static(v) = from.animation.base() else {
                        return None;
                    };
                    *to = *v as f32;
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
                    *channel.animation.base_mut() = Animation::Static(f64::from(v));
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

fn held<'a>(on: &'a mut Coloured, owner: Uuid, slot: &str) -> Option<Held<'a>> {
    let Coloured { layer, solid } = on;
    if owner == layer.id {
        let plain = layer
            .transform
            .own_colour
            .iter()
            .all(|p| matches!(p.animation.base(), Animation::Static(_)));
        return match &mut layer.kind {
            LayerKind::Text { document } => match slot {
                "fill" if plain => Some(Held::Plain(&mut document.fill)),
                "stroke" => Some(Held::Plain(&mut document.style.stroke)),
                _ => None,
            },
            LayerKind::Solid { .. } if plain && slot == "fill" => {
                solid.as_mut().map(|solid| Held::Plain(&mut solid.colour))
            }
            LayerKind::Light { light } => match slot {
                "light" => Some(Held::Keyed(&mut light.colour)),
                "haze" => Some(Held::Keyed(&mut light.haze.colour)),
                _ => None,
            },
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
            .map(|channels| Held::Keyed(channels));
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
    Some([r, g, b].map(light))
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

fn alive(on: &mut Coloured, link: &ColourLink) -> bool {
    held(on, link.owner, &link.slot)
        .and_then(|held| held.now())
        .is_some_and(|now| alike(now, link.shown))
}

#[must_use]
pub fn live(doc: &Document, layer: &Layer) -> Vec<ColourLink> {
    let links = of(layer);
    if links.is_empty() {
        return links;
    }
    let mut on = Coloured::of(doc, layer);
    links
        .into_iter()
        .filter(|link| alive(&mut on, link))
        .collect()
}

#[must_use]
pub fn tie(doc: &Document, layer: &Layer, wanted: Vec<ColourLink>) -> Option<Coloured> {
    let mut after = Coloured::of(doc, layer);
    let mut links = live(doc, layer);
    let mut tied = false;
    for mut link in wanted {
        let Some(rgb) = resolved(&link, &doc.palettes) else {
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
    put(&mut after.layer, &links);
    tied.then_some(after)
}

#[must_use]
pub fn paint(doc: &Document, layer: &Layer, spots: &[(Uuid, String)], rgb: [f32; 3]) -> Coloured {
    let mut after = Coloured::of(doc, layer);
    for (owner, slot) in spots {
        if let Some(mut held) = held(&mut after, *owner, slot).filter(|h| h.now().is_some()) {
            held.set(rgb);
        }
    }
    after
}

#[must_use]
pub fn untie(doc: &Document, layer: &Layer, spots: &[(Uuid, String)]) -> Coloured {
    let mut after = Coloured::of(doc, layer);
    let mut links = live(doc, layer);
    links.retain(|l| !spots.iter().any(|(o, s)| *o == l.owner && *s == l.slot));
    put(&mut after.layer, &links);
    after
}

fn follow(
    doc: &Document,
    layer: &Layer,
    mut links: Vec<ColourLink>,
    palettes: &[Palette],
) -> Coloured {
    let mut after = Coloured::of(doc, layer);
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
    put(&mut after.layer, &links);
    after
}

fn point(doc: &Document, layer: &Layer, to: &Palette) -> Coloured {
    let mut links = live(doc, layer);
    for link in &mut links {
        let place = doc
            .palettes
            .iter()
            .find(|p| p.id == link.palette)
            .and_then(|p| p.colours.iter().position(|c| c.id == Some(link.colour)));
        if let Some(id) = place.and_then(|i| to.colours.get(i)).and_then(|c| c.id) {
            link.palette = to.id;
            link.colour = id;
        }
    }
    follow(doc, layer, links, &doc.palettes)
}

fn linked_together(doc: &Document, def: Uuid) -> bool {
    let mut to = None;
    let mut layers = 0;
    for layer in doc.comps().flat_map(|comp| &comp.layers) {
        if !matches!(&layer.kind, LayerKind::Solid { def: d } if *d == def) {
            continue;
        }
        layers += 1;
        let links = live(doc, layer);
        let Some(link) = links
            .iter()
            .find(|l| l.owner == layer.id && l.slot == "fill")
        else {
            return false;
        };
        let this = (link.palette, link.colour);
        if layer.switches.locked || *to.get_or_insert(this) != this {
            return false;
        }
    }
    layers == solid_users(doc, def)
}

fn solid_ops(doc: &Document, comp: Uuid, after: &Coloured, together: bool) -> Vec<Op> {
    let Some(solid) = &after.solid else {
        return Vec::new();
    };
    match doc.solid(solid.id) {
        Some(now) if now.colour != solid.colour => {}
        _ => return Vec::new(),
    }
    if together || solid_users(doc, solid.id) <= 1 {
        set_solid_ops(solid.clone())
    } else {
        own_solid_ops(doc, comp, after.layer.id, solid.clone())
    }
}

fn light_ops(comp: Uuid, before: &Layer, after: &Layer) -> Vec<Op> {
    use TransformProp as P;
    [
        P::LightColourR,
        P::LightColourG,
        P::LightColourB,
        P::HazeColourR,
        P::HazeColourG,
        P::HazeColourB,
    ]
    .into_iter()
    .filter_map(|prop| {
        let now = after.prop(prop)?;
        (before.prop(prop)? != now).then(|| Op::SetTransformProperty {
            comp,
            layer: before.id,
            prop,
            animation: now.animation.clone(),
        })
    })
    .collect()
}

#[must_use]
pub fn ops_between(doc: &Document, comp: Uuid, before: &Layer, after: &Coloured) -> Vec<Op> {
    ops_to(doc, comp, before, after, false)
}

fn ops_to(doc: &Document, comp: Uuid, before: &Layer, after: &Coloured, together: bool) -> Vec<Op> {
    let layer = before.id;
    let mut ops = solid_ops(doc, comp, after, together);
    let after = &after.layer;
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
            LayerKind::Light { .. } => ops.extend(light_ops(comp, before, after)),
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

fn across(doc: &Document, change: impl Fn(&Layer) -> Coloured) -> Vec<Op> {
    let mut now = doc.clone();
    let mut all = Vec::new();
    let mut together = std::collections::HashMap::new();
    for (comp, layer) in doc
        .comps()
        .flat_map(|comp| comp.layers.iter().map(move |layer| (comp.id, layer)))
        .filter(|(_, layer)| layer.extra.contains_key(KEY) && !layer.switches.locked)
    {
        let after = change(layer);
        let as_one = after.solid.as_ref().is_some_and(|solid| {
            *together
                .entry(solid.id)
                .or_insert_with(|| linked_together(doc, solid.id))
        });
        for op in ops_to(&now, comp, layer, &after, as_one) {
            if apply(&mut now, &op).is_ok() {
                all.push(op);
            }
        }
    }
    all
}

#[must_use]
pub fn followed(doc: &Document, palettes: &[Palette]) -> Vec<Op> {
    across(doc, |layer| follow(doc, layer, live(doc, layer), palettes))
}

#[must_use]
pub fn pointed_at(doc: &Document, to: Uuid) -> Vec<Op> {
    let Some(to) = doc.palettes.iter().find(|p| p.id == to) else {
        return Vec::new();
    };
    across(doc, |layer| point(doc, layer, to))
}
