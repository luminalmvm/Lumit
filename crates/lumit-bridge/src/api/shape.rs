//! A shape layer's contents across the bridge.
//!
//! The engine keeps the contents as a tree: items, modifiers, and groups of
//! either (`lumit_core::shape::modifier`). The frontend gets it as **one flat
//! list**, each entry with how deep it sits, which is the shape of the
//! Timeline's rows and the shape a list edit wants. A group is the entry that
//! opens it; the entries after it that sit one deeper are inside it, and the
//! first entry no deeper than the group closes it. The whole list is written
//! back the same way, as a mask list or a paint list is.

use flutter_rust_bridge::frb;
use lumit_core::group::order::GroupOrder;
use lumit_core::shape::modifier::{
    self, ModifierKind, Offset, Repeater, ShapeEntry, ShapeGroup, ShapeModifier, Smooth, Trim,
};
use lumit_core::shape::primitive::{self, ShapePrimitive};
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::effect::BridgeScalar;
use crate::api::layer::{
    clamped_property, BridgeShapeDeform, BridgeShapeItem, BridgeShapeTwist, LayerReference,
};
use crate::api::BridgeError;

/// One entry of a shape layer's contents, and how deep it sits: 0 at the top
/// of the layer, one more inside each group.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapeEntry {
    pub depth: u32,
    pub kind: BridgeShapeEntryKind,
}

/// What an entry is.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeShapeEntryKind {
    Item(BridgeShapeItem),
    Modifier(BridgeShapeModifier),
    Group(BridgeShapeGroup),
}

/// A group: a name over the entries that follow it one deeper. Its
/// modifiers act inside it and nowhere else.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapeGroup {
    pub id: Uuid,
    pub name: String,
    /// Its eye is off: nothing in it is drawn.
    pub hidden: bool,
}

/// A modifier entry: it acts on every item above it in its group, in list
/// order, and two of one kind stack.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapeModifier {
    pub id: Uuid,
    pub name: String,
    pub kind: BridgeShapeModifierKind,
    /// Its eye is off: the art is drawn as if it were not there.
    pub hidden: bool,
    /// Acts on the item right above it alone, not on everything above it.
    pub own: bool,
}

/// The modifiers there are. An offset carries its amount in layer pixels
/// and a smooth its reach, so each is the one number.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeShapeModifierKind {
    Repeat(BridgeShapeRepeater),
    Trim(BridgeShapeTrim),
    Offset(BridgeScalar),
    Twist(BridgeShapeTwist),
    Deform(BridgeShapeDeform),
    Smooth(BridgeScalar),
    Morph(BridgeShapeMorph),
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapeMorph {
    pub mix: BridgeScalar,
    pub offset: BridgeScalar,
}

/// **The repeater**: how many copies are drawn, which copy the original is
/// (`offset`), and the step each copy is one more of: moved by `position_*`
/// layer pixels, turned by `rotation` degrees and scaled by `scale` per
/// cent, all about `anchor_*`. The copies fade evenly from `start_opacity`
/// to `end_opacity`.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapeRepeater {
    pub copies: BridgeScalar,
    pub offset: BridgeScalar,
    pub anchor_x: BridgeScalar,
    pub anchor_y: BridgeScalar,
    pub position_x: BridgeScalar,
    pub position_y: BridgeScalar,
    pub rotation: BridgeScalar,
    pub scale: BridgeScalar,
    pub start_opacity: BridgeScalar,
    pub end_opacity: BridgeScalar,
}

/// **Trim paths**: where along the path's own length the art begins and
/// ends, per cent, and how far the pair is slid along it in degrees.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapeTrim {
    pub start: BridgeScalar,
    pub end: BridgeScalar,
    pub offset: BridgeScalar,
}

/// A colour part way along a shape's gradient: where it sits as a per cent of
/// the ramp, and how opaque it is, 0..100. All three animate.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeGradientStop {
    pub position: BridgeScalar,
    pub colour: crate::api::effect::BridgeColour,
    pub opacity: BridgeScalar,
    pub midpoint: f64,
}

/// **A gradient outline**: the stroke colour at the start of the ramp,
/// running through the stops to `colour` at its end. `kind` 1 is linear, 2
/// radial, 3 along the outline's own line and 4 round the start point; 0 draws
/// the flat stroke colour and keeps the rest. The numbers mean what a gradient
/// fill's do, and along the line has no use for the two points.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeStrokeGradient {
    pub kind: u32,
    pub colour: Option<crate::api::effect::BridgeColour>,
    pub start_x: BridgeScalar,
    pub start_y: BridgeScalar,
    pub end_x: BridgeScalar,
    pub end_y: BridgeScalar,
    pub start_opacity: BridgeScalar,
    pub end_opacity: BridgeScalar,
    pub start_position: BridgeScalar,
    pub end_position: BridgeScalar,
    pub midpoints: Vec<f64>,
    pub highlight: BridgeScalar,
    pub highlight_angle: BridgeScalar,
    pub stops: Vec<BridgeGradientStop>,
    pub mixing: u32,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeStrokeEnds {
    pub cap: u32,
    pub join: u32,
    pub cap_roundness: BridgeScalar,
    pub mitre_limit: BridgeScalar,
}

/// **A parametric shape**: `kind` 0 is a rectangle, 1 an ellipse, 2 a polygon
/// and 3 a star. The position is its middle in the art's own coordinates. A
/// rectangle and an ellipse use the width and height, the rectangle its
/// corner roundness in pixels; a polygon and a star the points, the turn in
/// degrees, the radii and the roundness of their corners per cent.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeShapePrimitive {
    pub kind: u32,
    pub position_x: BridgeScalar,
    pub position_y: BridgeScalar,
    pub width: BridgeScalar,
    pub height: BridgeScalar,
    pub roundness: BridgeScalar,
    pub points: BridgeScalar,
    pub rotation: BridgeScalar,
    pub outer_radius: BridgeScalar,
    pub inner_radius: BridgeScalar,
    pub outer_roundness: BridgeScalar,
    pub inner_roundness: BridgeScalar,
}

impl BridgeShapePrimitive {
    #[frb(ignore)]
    pub(crate) fn read_at(p: &ShapePrimitive, offset: Rational) -> Self {
        let at = |p| BridgeScalar::read_at(p, offset);
        Self {
            kind: p.kind,
            position_x: at(&p.position_x),
            position_y: at(&p.position_y),
            width: at(&p.width),
            height: at(&p.height),
            roundness: at(&p.roundness),
            points: at(&p.points),
            rotation: at(&p.rotation),
            outer_radius: at(&p.outer_radius),
            inner_radius: at(&p.inner_radius),
            outer_roundness: at(&p.outer_roundness),
            inner_roundness: at(&p.inner_roundness),
        }
    }

    /// The engine's primitive, every number held to a range it can draw.
    #[frb(ignore)]
    pub(crate) fn write(&self, offset: Rational) -> Result<ShapePrimitive, BridgeError> {
        let held = |p, lo, hi| clamped_property(p, offset, lo, hi);
        let reach = 100_000.0;
        Ok(ShapePrimitive {
            kind: if self.kind <= 3 { self.kind } else { 0 },
            position_x: held(&self.position_x, -reach, reach)?,
            position_y: held(&self.position_y, -reach, reach)?,
            width: held(&self.width, 0.0, reach)?,
            height: held(&self.height, 0.0, reach)?,
            roundness: held(&self.roundness, 0.0, reach)?,
            points: held(&self.points, 3.0, primitive::MAX_POINTS)?,
            rotation: held(&self.rotation, -360_000.0, 360_000.0)?,
            outer_radius: held(&self.outer_radius, 0.0, reach)?,
            inner_radius: held(&self.inner_radius, 0.0, reach)?,
            outer_roundness: held(&self.outer_roundness, -1000.0, 1000.0)?,
            inner_roundness: held(&self.inner_roundness, -1000.0, 1000.0)?,
            extra: serde_json::Map::new(),
        })
    }
}

impl BridgeShapeModifier {
    #[frb(ignore)]
    fn read_at(m: &ShapeModifier, offset: Rational) -> Self {
        let at = |p| BridgeScalar::read_at(p, offset);
        Self {
            id: m.id,
            name: m.name.clone(),
            hidden: m.hidden,
            own: m.own,
            kind: match &m.kind {
                ModifierKind::Repeat(r) => BridgeShapeModifierKind::Repeat(BridgeShapeRepeater {
                    copies: at(&r.copies),
                    offset: at(&r.offset),
                    anchor_x: at(&r.anchor_x),
                    anchor_y: at(&r.anchor_y),
                    position_x: at(&r.position_x),
                    position_y: at(&r.position_y),
                    rotation: at(&r.rotation),
                    scale: at(&r.scale),
                    start_opacity: at(&r.start_opacity),
                    end_opacity: at(&r.end_opacity),
                }),
                ModifierKind::Trim(t) => BridgeShapeModifierKind::Trim(BridgeShapeTrim {
                    start: at(&t.start),
                    end: at(&t.end),
                    offset: at(&t.offset),
                }),
                ModifierKind::Offset(o) => BridgeShapeModifierKind::Offset(at(&o.amount)),
                ModifierKind::Twist(w) => BridgeShapeModifierKind::Twist(BridgeShapeTwist {
                    angle: at(&w.angle),
                    rotation: at(&w.rotation),
                    axis: at(&w.axis),
                    centre_x: at(&w.centre_x),
                    centre_y: at(&w.centre_y),
                }),
                ModifierKind::Deform(d) => BridgeShapeModifierKind::Deform(BridgeShapeDeform {
                    mode: d.mode,
                    amount: at(&d.amount),
                    scale: at(&d.scale),
                    evolution: at(&d.evolution),
                    seed: at(&d.seed),
                    detail: at(&d.detail),
                }),
                ModifierKind::Smooth(s) => BridgeShapeModifierKind::Smooth(at(&s.amount)),
                ModifierKind::Morph(m) => BridgeShapeModifierKind::Morph(BridgeShapeMorph {
                    mix: at(&m.mix),
                    offset: at(&m.offset),
                }),
            },
        }
    }

    /// The engine's entry this describes, every number held to its range as
    /// an item's are. `previous` is the entry it replaces, whose
    /// forward-compatibility `extra` is kept when the kind is the same.
    #[frb(ignore)]
    fn write(
        &self,
        previous: Option<&ShapeModifier>,
        offset: Rational,
    ) -> Result<ShapeModifier, BridgeError> {
        let held = |p, lo, hi| clamped_property(p, offset, lo, hi);
        let kept = |same: bool, extra: &serde_json::Map<String, serde_json::Value>| {
            if same {
                extra.clone()
            } else {
                serde_json::Map::new()
            }
        };
        let was = previous.map(|p| &p.kind);
        let kind = match &self.kind {
            BridgeShapeModifierKind::Repeat(r) => ModifierKind::Repeat(Repeater {
                // The count is what the engine holds to 1..MAX_COPIES as it
                // draws; the offset is a copy index and may be negative.
                copies: held(&r.copies, 1.0, modifier::MAX_COPIES as f64)?,
                offset: held(
                    &r.offset,
                    -(modifier::MAX_COPIES as f64),
                    modifier::MAX_COPIES as f64,
                )?,
                anchor_x: held(&r.anchor_x, -100_000.0, 100_000.0)?,
                anchor_y: held(&r.anchor_y, -100_000.0, 100_000.0)?,
                position_x: held(&r.position_x, -100_000.0, 100_000.0)?,
                position_y: held(&r.position_y, -100_000.0, 100_000.0)?,
                // Degrees wrap; a scale of zero collapses a copy to nothing
                // and a negative one mirrors it, both of which are drawings.
                rotation: held(&r.rotation, -360_000.0, 360_000.0)?,
                scale: held(&r.scale, -10_000.0, 10_000.0)?,
                start_opacity: held(&r.start_opacity, 0.0, 100.0)?,
                end_opacity: held(&r.end_opacity, 0.0, 100.0)?,
                extra: match was {
                    Some(ModifierKind::Repeat(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
            // Per cent of the path's own length, so anything outside 0..100
            // could only ever draw wrongly. The offset is degrees and wraps.
            BridgeShapeModifierKind::Trim(t) => ModifierKind::Trim(Trim {
                start: held(&t.start, 0.0, 100.0)?,
                end: held(&t.end, 0.0, 100.0)?,
                offset: held(&t.offset, -360_000.0, 360_000.0)?,
                extra: match was {
                    Some(ModifierKind::Trim(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
            // Layer pixels, out or in: both directions mean something.
            BridgeShapeModifierKind::Offset(amount) => ModifierKind::Offset(Offset {
                amount: held(amount, -100_000.0, 100_000.0)?,
                extra: match was {
                    Some(ModifierKind::Offset(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
            BridgeShapeModifierKind::Twist(w) => ModifierKind::Twist(modifier::Twist {
                angle: held(&w.angle, -360_000.0, 360_000.0)?,
                rotation: held(&w.rotation, -360_000.0, 360_000.0)?,
                axis: held(&w.axis, -360_000.0, 360_000.0)?,
                centre_x: held(&w.centre_x, -100_000.0, 100_000.0)?,
                centre_y: held(&w.centre_y, -100_000.0, 100_000.0)?,
                extra: match was {
                    Some(ModifierKind::Twist(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
            // Two readings and no third; the feature size and the detail
            // stay above nothing, as a field read nowhere is no field.
            BridgeShapeModifierKind::Deform(d) => ModifierKind::Deform(modifier::Deform {
                mode: if d.mode <= 1 { d.mode } else { 0 },
                amount: held(&d.amount, -100_000.0, 100_000.0)?,
                scale: held(&d.scale, 1.0, 100_000.0)?,
                evolution: held(&d.evolution, -360_000.0, 360_000.0)?,
                seed: held(&d.seed, 0.0, 1_000_000.0)?,
                detail: held(&d.detail, 0.1, 100.0)?,
                extra: match was {
                    Some(ModifierKind::Deform(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
            BridgeShapeModifierKind::Smooth(amount) => ModifierKind::Smooth(Smooth {
                amount: held(amount, 0.0, 10_000.0)?,
                extra: match was {
                    Some(ModifierKind::Smooth(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
            BridgeShapeModifierKind::Morph(m) => ModifierKind::Morph(modifier::Morph {
                mix: held(&m.mix, 0.0, 10_000.0)?,
                offset: held(&m.offset, -360_000.0, 360_000.0)?,
                extra: match was {
                    Some(ModifierKind::Morph(p)) => kept(true, &p.extra),
                    _ => serde_json::Map::new(),
                },
            }),
        };
        Ok(ShapeModifier {
            id: self.id,
            name: self.name.clone(),
            kind,
            hidden: self.hidden,
            own: self.own,
        })
    }
}

/// `entries` as the flat list the frontend holds, keys carried out by the
/// layer's `offset` as every item's are.
#[frb(ignore)]
pub(crate) fn read_entries(entries: &[ShapeEntry], offset: Rational) -> Vec<BridgeShapeEntry> {
    fn flatten(
        entries: &[ShapeEntry],
        depth: u32,
        offset: Rational,
        out: &mut Vec<BridgeShapeEntry>,
    ) {
        for entry in entries {
            let kind = match entry {
                ShapeEntry::Item(item) => {
                    BridgeShapeEntryKind::Item(BridgeShapeItem::read_at(item, offset))
                }
                ShapeEntry::Modifier(m) => {
                    BridgeShapeEntryKind::Modifier(BridgeShapeModifier::read_at(m, offset))
                }
                ShapeEntry::Group(g) => BridgeShapeEntryKind::Group(BridgeShapeGroup {
                    id: g.id,
                    name: g.name.clone(),
                    hidden: g.hidden,
                }),
            };
            out.push(BridgeShapeEntry { depth, kind });
            if let ShapeEntry::Group(g) = entry {
                flatten(&g.entries, depth + 1, offset, out);
            }
        }
    }
    let mut out = Vec::new();
    flatten(entries, 0, offset, &mut out);
    out
}

/// Every modifier in `entries`, groups opened.
fn modifiers(entries: &[ShapeEntry]) -> Vec<&ShapeModifier> {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            ShapeEntry::Modifier(m) => out.push(m),
            ShapeEntry::Group(g) => out.extend(modifiers(&g.entries)),
            ShapeEntry::Item(_) => {}
        }
    }
    out
}

/// Every group in `entries`, the ones inside groups included.
fn groups(entries: &[ShapeEntry]) -> Vec<&ShapeGroup> {
    let mut out = Vec::new();
    for entry in entries {
        if let ShapeEntry::Group(g) = entry {
            out.push(g);
            out.extend(groups(&g.entries));
        }
    }
    out
}

/// The flat list back as the engine's tree, with everything an entry keeps
/// that the bridge does not carry taken from `before` by id: an item's shape
/// keys and `extra`, a modifier's and a group's `extra`. A path of fewer than
/// two vertices is refused, as a mask's is. `at` is the playhead, for an item
/// whose shape is keyed (see `LayerReference::set_shape_contents`).
#[frb(ignore)]
pub(crate) fn write_entries(
    flat: &[BridgeShapeEntry],
    before: &[ShapeEntry],
    offset: Rational,
    at: Option<Rational>,
) -> Result<Vec<ShapeEntry>, BridgeError> {
    let items = modifier::items(before);
    let mods = modifiers(before);
    let was_groups = groups(before);
    let mut root: Vec<ShapeEntry> = Vec::new();
    // The groups still open, innermost last, each with the depth it sits at.
    let mut open: Vec<(ShapeGroup, u32)> = Vec::new();
    fn push(open: &mut [(ShapeGroup, u32)], root: &mut Vec<ShapeEntry>, entry: ShapeEntry) {
        match open.last_mut() {
            Some((group, _)) => group.entries.push(entry),
            None => root.push(entry),
        }
    }
    for entry in flat {
        // An entry no deeper than an open group is outside it.
        while open.last().is_some_and(|(_, depth)| entry.depth <= *depth) {
            if let Some((group, _)) = open.pop() {
                push(&mut open, &mut root, ShapeEntry::Group(group));
            }
        }
        let written = match &entry.kind {
            BridgeShapeEntryKind::Item(item) => {
                // A path keeps going while any point is left on it.
                if item.vertices.is_empty() {
                    return Err(BridgeError::EmptyPath);
                }
                ShapeEntry::Item(match items.iter().find(|p| p.id == item.id) {
                    Some(previous) => item.write_item_over(previous, offset, at)?,
                    None => item.write_item(offset)?,
                })
            }
            BridgeShapeEntryKind::Modifier(m) => {
                let previous = mods.iter().find(|p| p.id == m.id).copied();
                let written = m.write(previous, offset)?;
                ShapeEntry::Modifier(match previous {
                    Some(previous) => crate::expr_notes::keep(previous, written),
                    None => written,
                })
            }
            BridgeShapeEntryKind::Group(g) => {
                open.push((
                    ShapeGroup {
                        id: g.id,
                        name: g.name.clone(),
                        entries: Vec::new(),
                        hidden: g.hidden,
                        extra: was_groups
                            .iter()
                            .find(|p| p.id == g.id)
                            .map(|p| p.extra.clone())
                            .unwrap_or_default(),
                    },
                    entry.depth,
                ));
                continue;
            }
        };
        push(&mut open, &mut root, written);
    }
    while let Some((group, _)) = open.pop() {
        push(&mut open, &mut root, ShapeEntry::Group(group));
    }
    Ok(root)
}

impl LayerReference {
    /// Close a mask's path or a shape item's, or open it, at every key it
    /// has. `id` names either.
    #[frb(sync)]
    pub fn set_path_closed(&self, id: Uuid, closed: bool) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let mut masks = layer.masks.clone();
        if let Some(mask) = masks.iter_mut().find(|m| m.id == id) {
            mask.path.closed = closed;
            for key in &mut mask.path_keys {
                key.path.closed = closed;
            }
            return self.commit(lumit_core::ops::Op::SetLayerMasks {
                comp: self.comp_id,
                layer: self.layer_id,
                masks,
            });
        }
        let lumit_core::model::LayerKind::Shape { contents: before } = &layer.kind else {
            return Err(BridgeError::NoSuchMask);
        };
        let mut items = before.clone();
        let item = lumit_core::shape::modifier::item_mut(&mut items, id)
            .ok_or(BridgeError::InvalidItem)?;
        item.path.closed = closed;
        for key in &mut item.path_keys {
            key.path.closed = closed;
        }
        self.commit_shape_items(&layer, before, items)
    }

    /// Turn a parametric shape into a drawn path, the shape it shows at
    /// `time` (composition time), so its points can be moved one by one.
    #[frb(sync)]
    pub fn convert_shape_to_path(
        &self,
        id: Uuid,
        time: crate::api::effect::BridgeRational,
    ) -> Result<(), BridgeError> {
        self.edit_shape_item(id, time, |item, time| {
            item.path = item.path_at(time.to_f64()).into_owned();
            item.path_keys.clear();
            item.primitive = None;
        })
    }

    /// Make a repeater's copies real: `repeater`'s, or every repeater's on
    /// the layer when `None`. Each copy becomes a shape of its own, placed
    /// where the copy was drawn and faded as it was faded, and the repeater
    /// goes. `time` is composition time, the playhead, where keyed numbers
    /// are read.
    ///
    /// Into this layer, the copies take the repeater's place in the
    /// contents. Into layers, the first copy stays here and each further
    /// copy becomes a shape layer of its own directly below this one, a copy
    /// of this layer holding only the repeated art and what acted on it
    /// after the repeater. Either way one `Batch`, so one undo step.
    #[frb(sync)]
    pub fn expand_shape_copies(
        &self,
        repeater: Option<Uuid>,
        time: crate::api::effect::BridgeRational,
        into_layers: bool,
    ) -> Result<(), BridgeError> {
        use lumit_core::shape::expand;
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Shape { contents: before } = &layer.kind else {
            return Err(BridgeError::NotShape);
        };
        let t = Rational::new(time.num, time.den)
            .map_err(|_| BridgeError::InvalidKeyframes)?
            .checked_sub(layer.start_offset.0)
            .map_err(|_| BridgeError::InvalidKeyframes)?
            .to_f64();
        let context = std::sync::Arc::new(lumit_core::expression::ExpressionContext {
            document: self.document()?,
            comp: Some(self.comp_id),
            layer: Some(self.layer_id),
            comp_time: t + layer.start_offset.0.to_f64(),
            current_depth: 0,
            inputs: None,
        });
        let _on = lumit_core::expression::OnLayer::at(context.clone(), t);
        let mut settled = before.clone();
        lumit_core::shape::settle_path_expressions(&mut settled, t, &context);
        if !expand::fits(&settled, repeater, t) {
            return Err(BridgeError::InvalidItem);
        }
        let was = modifier::items(before);
        let now = modifier::items(&settled);
        let unmoved = |entries: &mut Vec<ShapeEntry>| {
            modifier::items_mut(entries, &mut |item| {
                if let Some((_, was)) = now.iter().zip(&was).find(|(n, _)| ***n == *item) {
                    item.clone_from(was);
                }
            });
        };
        if !into_layers {
            let mut after = match repeater {
                Some(id) => expand::expanded(&settled, id, t).ok_or(BridgeError::InvalidItem)?,
                None => expand::all_expanded(&settled, t),
            };
            unmoved(&mut after);
            return self.commit_shape_items(&layer, before, after);
        }
        let mut parts = match repeater {
            Some(id) => expand::split(&settled, id, t).ok_or(BridgeError::InvalidItem)?,
            None => expand::split_all(&settled, t),
        };
        parts.iter_mut().for_each(unmoved);
        let comp = self.composition()?;
        let mut parts = parts.into_iter();
        let kept = parts.next().unwrap_or_default();
        let mut ops = self.shape_ops(&layer, before, kept);
        let mut blank = layer.clone();
        blank.kind = lumit_core::model::LayerKind::Shape { contents: vec![] };
        let mut copies = Vec::new();
        for (n, part) in parts.enumerate() {
            let mut copy =
                lumit_core::edits::layer_copy(&blank).ok_or(BridgeError::InvalidLayer)?;
            copy.name = format!("{} {}", layer.name, n + 2);
            // The new layer's picture is its own art's box, so its anchor
            // follows that box's corner from the one the art was drawn in,
            // and its masks stay on the art.
            let shift = lumit_core::shape::corner_shift(before, &part);
            for (property, delta) in [
                (&mut copy.transform.anchor_x, shift.0),
                (&mut copy.transform.anchor_y, shift.1),
            ] {
                lumit_text::restyle::nudge(property, -delta);
            }
            if let Some(masks) = lumit_core::shape::masks_on_art(&copy.masks, shift) {
                copy.masks = masks;
            }
            if let Some(paint) = lumit_core::shape::paint_on_art(&copy.paint, shift) {
                copy.paint = paint;
            }
            if let Some(puppet) = lumit_core::shape::puppet_on_art(copy.puppet.as_ref(), shift) {
                copy.puppet = Some(puppet);
            }
            copy.kind = lumit_core::model::LayerKind::Shape { contents: part };
            copies.push(copy);
        }
        if !copies.is_empty() {
            let below = GroupOrder::add_beside(&comp, self.layer_id, copies, 1);
            ops.push(below.map_err(BridgeError::OpError)?);
        }
        self.commit(lumit_core::ops::Op::Batch { ops })
    }

    /// **Create ▸ Shapes from text, Shapes from vector layer and Split into
    /// shape layers**: this layer's art as a shape layer directly above it,
    /// or one for each letter or group when `apart`, with this layer switched
    /// off as After Effects does. A Type layer gives its letters at `frame`,
    /// a layer of an Illustrator file its paths, and a shape layer its own
    /// groups. One undo step. Hands back the topmost new layer.
    ///
    /// Not sync: a large Illustrator file can take seconds to read.
    pub fn create_shapes(&self, frame: i64, apart: bool) -> Result<LayerReference, BridgeError> {
        use lumit_core::model::LayerKind;
        let comp = self.composition()?;
        let layer = self.item()?;
        let t = comp
            .frame_rate
            .time_of_frame(frame)
            .map_err(|_| BridgeError::InvalidTime)?
            .0
            .to_f64();
        let t = lumit_core::group::retime::GroupClocks::new(&comp).comp_time(layer.id, t);
        let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
        let mut on = None;
        let (contents, origin) = match &layer.kind {
            LayerKind::Text { document } => {
                crate::outlines::text_art(self, &layer, document, t, lt)?
            }
            LayerKind::Shape { contents } => {
                on = self.at_head(&layer);
                let corner = lumit_core::shape::contents_bounds(contents, 0.0);
                let (x0, y0, ..) = corner.ok_or(BridgeError::NothingToConvert)?;
                (contents.clone(), (x0, y0))
            }
            #[cfg(feature = "media")]
            LayerKind::Footage { .. } => {
                let (path, artboard, index, run) = crate::outlines::vector_source(self, &layer)
                    .ok_or(BridgeError::NothingToConvert)?;
                let paths = lumit_media::ai::read_paths(&path, artboard, index, run)
                    .map_err(|_| BridgeError::NothingToConvert)?;
                let corner = match (index, run) {
                    (Some(index), Some(run)) if lumit_media::ai::is_piece(run) => {
                        let [left, top, ..] =
                            lumit_media::ai::piece_box(&path, artboard, index, run)
                                .map_err(|_| BridgeError::NothingToConvert)?;
                        (f64::from(left), f64::from(top))
                    }
                    _ => (0.0, 0.0),
                };
                (crate::outlines::vector_art(paths), corner)
            }
            _ => return Err(BridgeError::NothingToConvert),
        };
        if contents.is_empty() {
            return Err(BridgeError::NothingToConvert);
        }
        let made = crate::outlines::add_above(self, contents, origin, apart);
        drop(on);
        made
    }

    /// Whether this layer reads an Illustrator file, so Shapes from vector
    /// layer can be offered.
    #[frb(sync)]
    pub fn is_vector_layer(&self) -> bool {
        #[cfg(feature = "media")]
        if let Ok(layer) = self.item() {
            return crate::outlines::vector_source(self, &layer).is_some();
        }
        false
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lumit_core::model::LinearColour;

    #[test]
    fn more_copies_than_are_drawn_are_refused_and_change_nothing() {
        let project = crate::api::state::LumitBridgeState::new_project(None).unwrap();
        let comp = project.new_composition("Scene".into(), None).unwrap();
        let square = lumit_core::mask::Mask::rectangle(0.0, 0.0, 4.0, 4.0).path;
        let art = lumit_core::shape::ShapeItem::filled("Square", square, LinearColour::BLACK);
        let art = read_entries(&[ShapeEntry::Item(art)], Rational::ZERO);
        let items = art.iter().filter_map(|entry| match &entry.kind {
            BridgeShapeEntryKind::Item(item) => Some(item.clone()),
            _ => None,
        });
        let layer = comp.add_shape_layer("Art".into(), items.collect()).unwrap();
        let repeaters = [1, 2].map(|n| {
            let numbers = serde_json::json!({ "copies": 40, "position_x": 5.0 });
            ShapeEntry::Modifier(ShapeModifier {
                id: Uuid::from_u128(n),
                name: "Repeater".into(),
                hidden: false,
                own: false,
                kind: ModifierKind::Repeat(serde_json::from_value(numbers).unwrap()),
            })
        });
        let mut contents = art;
        contents.extend(read_entries(&repeaters, Rational::ZERO));
        layer.set_shape_contents(contents, None).unwrap();

        let held = || {
            let contents = layer.get_shape_contents().unwrap().len();
            (contents, comp.get_layers().unwrap().len())
        };
        let at = crate::api::effect::BridgeRational { num: 0, den: 1 };
        for into_layers in [false, true] {
            assert!(layer.expand_shape_copies(None, at, into_layers).is_err());
            assert_eq!(held(), (3, 1));
        }
        let first = Some(Uuid::from_u128(1));
        layer.expand_shape_copies(first, at, false).unwrap();
        assert_eq!(held(), (41, 1));
        project.close().unwrap();
    }
}
