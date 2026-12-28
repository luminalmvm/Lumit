//! Layer settings on a solid layer: one layer, or every layer using the solid.

use flutter_rust_bridge::frb;
use lumit_core::anim::Animation;
use lumit_core::model::own_colour::{own_solid_ops, set_solid_ops, solid_users, OWN_COLOUR};
use lumit_core::model::{Document, Layer, LayerKind, LinearColour, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::sequence::{Clip, ClipSource};
use uuid::Uuid;

use crate::api::{
    assets::{linear_of, BridgeColourRgba, BridgeSolidDef},
    composition::CompositionReference,
    effect::BridgeScalar,
    layer::{BridgeOwnColour, BridgeTransform, BridgeTransformProp, LayerReference},
    worker_thread::{preview::RenderCompRequestWithPreview, WorkerRequest},
    BridgeError,
};

#[allow(clippy::cast_possible_truncation)]
fn put_base(colour: &mut LinearColour, channel: usize, value: &BridgeScalar) {
    if let BridgeScalar::Static(v) = value.base_scalar() {
        if v.is_finite() {
            colour.0[channel] = (*v as f32).max(0.0);
        }
    }
}

#[frb(ignore)]
pub(crate) fn own_colour_of(doc: &Document, layer: &Layer) -> Option<BridgeOwnColour> {
    let LinearColour(base) = layer.own_colour(doc)?;
    let read = |channel: usize| {
        let mut p = layer.transform.own_colour[channel].clone();
        if let Animation::Static(v) = p.animation.base_mut() {
            *v = f64::from(base[channel]);
        }
        BridgeScalar::read_at(&p, layer.start_offset.0)
    };
    Some(BridgeOwnColour {
        r: read(0),
        g: read(1),
        b: read(2),
    })
}

#[frb(ignore)]
pub(crate) fn stage_own_colour(
    doc: &mut Document,
    layer: &LayerReference,
    transform: &BridgeTransform,
) {
    let Some(own) = &transform.own_colour else {
        return;
    };
    let held = doc
        .comp(layer.comp_id)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer.layer_id))
        .and_then(|l| l.own_colour(doc));
    let Some(was) = held else {
        return;
    };
    let mut now = was;
    for (i, value) in [&own.r, &own.g, &own.b].into_iter().enumerate() {
        put_base(&mut now, i, value);
    }
    if now == was {
        return;
    }
    let [r, g, b, a] = now.0.map(f64::from);
    stage_solid(doc, layer, BridgeColourRgba { r, g, b, a }, false);
    let staged = doc
        .comp_mut(layer.comp_id)
        .and_then(|c| c.layers.iter_mut().find(|l| l.id == layer.layer_id));
    if let Some(LayerKind::Text { document }) = staged.map(|l| &mut l.kind) {
        document.fill = now;
    }
}

fn solid_of(doc: &Document, layer: &Layer) -> Option<Uuid> {
    lumit_core::planes::sources::item(doc, layer).filter(|id| doc.solid(*id).is_some())
}

fn redrawn(clips: &[Clip], def: Uuid) -> Vec<Clip> {
    let mut clips = clips.to_vec();
    for clip in &mut clips {
        clip.source = ClipSource::Solid(def);
    }
    clips
}

impl LayerReference {
    /// How many layers draw this layer's solid, this one included. Zero for a
    /// layer that is not a solid. A duplicated layer shares its original's
    /// solid, as a solid dragged in from the Project panel does.
    #[frb(sync)]
    pub fn solid_layer_count(&self) -> Result<u32, BridgeError> {
        let doc = self.document()?;
        Ok(solid_of(&doc, &self.item()?).map_or(0, |def| solid_users(&doc, def) as u32))
    }

    /// Change this solid layer's colour and size. With `all_layers`, or when
    /// no other layer uses the solid, the solid itself is edited. Otherwise
    /// the layer gets a solid of its own with the new settings and the others
    /// keep theirs. On a shared solid the name stays the layer's own and never
    /// renames it. One undo step.
    #[frb(sync)]
    pub fn set_solid_settings(
        &self,
        definition: BridgeSolidDef,
        all_layers: bool,
    ) -> Result<(), BridgeError> {
        let (doc, layer) = (self.document()?, self.item()?);
        let def = solid_of(&doc, &layer).ok_or(BridgeError::NotConvertible)?;
        let Some(ProjectItem::Solid(old)) = doc.item(def) else {
            return Err(BridgeError::InvalidItem);
        };
        let name = definition.name.trim().to_owned();
        if name.is_empty() {
            return Err(BridgeError::EmptyName);
        }
        let colour = linear_of(definition.colour);
        let (width, height) = (definition.width.max(1), definition.height.max(1));

        let shared = solid_users(&doc, def) > 1;
        if all_layers || !shared {
            // The name in this window is the layer's, so it never renames a
            // shared solid.
            let name = if shared { old.name.clone() } else { name };
            if (&name, colour, width, height) == (&old.name, old.colour, old.width, old.height) {
                return Ok(());
            }
            return self.commit(Op::SetSolidDef {
                def,
                name,
                colour,
                width,
                height,
            });
        }
        if (colour, width, height) == (old.colour, old.width, old.height) {
            return Ok(());
        }
        let mut own = old.clone();
        own.name = name;
        own.colour = colour;
        own.width = width;
        own.height = height;
        let mut ops = own_solid_ops(&doc, self.comp_id, self.layer_id, own);
        if let LayerKind::Sequence { clips } = &layer.kind {
            let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
            let canvas = (f64::from(comp.width), f64::from(comp.height));
            let size = |w, h| (f64::from(w), f64::from(h));
            for op in &mut ops {
                let id = match op {
                    Op::SetLayerKind { kind, .. } => match **kind {
                        LayerKind::Solid { def } => def,
                        _ => continue,
                    },
                    _ => continue,
                };
                let mut clips = redrawn(clips, id);
                for clip in &mut clips {
                    clip.resize_shown(size(old.width, old.height), size(width, height), canvas);
                }
                *op = Op::SetSequenceClips {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    clips,
                };
            }
        }
        self.commit(Op::Batch { ops })
    }

    #[frb(ignore)]
    pub(crate) fn own_colour_ops(
        &self,
        layer: &Layer,
        written: &[(BridgeTransformProp, BridgeScalar)],
    ) -> Result<Vec<Op>, BridgeError> {
        let doc = self.document()?;
        let Some(was) = layer.own_colour(&doc) else {
            return Ok(Vec::new());
        };
        let mut now = was;
        for (prop, value) in written {
            if let Some(i) = OWN_COLOUR.iter().position(|p| *p == prop.core()) {
                put_base(&mut now, i, value);
            }
        }
        if now == was {
            return Ok(Vec::new());
        }
        Ok(match &layer.kind {
            LayerKind::Text { document } => {
                let mut document = document.clone();
                document.fill = now;
                vec![Op::SetTextDocument {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    document,
                    graph: None,
                }]
            }
            LayerKind::Solid { def } => {
                let mut own = doc.solid(*def).ok_or(BridgeError::InvalidItem)?.clone();
                own.colour = now;
                if solid_users(&doc, *def) > 1 {
                    own_solid_ops(&doc, self.comp_id, self.layer_id, own)
                } else {
                    set_solid_ops(own)
                }
            }
            _ => Vec::new(),
        })
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn render_frame_with_solid_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        colour: BridgeColourRgba,
        all_layers: bool,
    ) -> Result<(), BridgeError> {
        self.dispatch(WorkerRequest::RenderCompWithPreview(
            RenderCompRequestWithPreview {
                comp: self.clone(),
                frame,
                scale,
                layer: Some(layer),
                occurrence: None,
                graph_instances: None,
                effects: None,
                drivers: None,
                transform: None,
                text: None,
                paint: None,
                contents: None,
                masks: None,
                clip_retime: None,
                solid: Some((colour, all_layers)),
                retime: None,
            },
        ))
    }
}

#[frb(ignore)]
pub(crate) fn stage_solid(
    doc: &mut Document,
    layer: &LayerReference,
    colour: BridgeColourRgba,
    all_layers: bool,
) {
    let shown = doc
        .comp(layer.comp_id)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer.layer_id))
        .and_then(|l| solid_of(doc, l));
    let Some(def) = shown else {
        return;
    };
    let shared = solid_users(doc, def) > 1;
    let Some(ProjectItem::Solid(solid)) = doc.item_mut(def) else {
        return;
    };
    if all_layers || !shared {
        solid.colour = linear_of(colour);
        return;
    }
    let mut own = solid.clone();
    own.id = Uuid::now_v7();
    own.colour = linear_of(colour);
    let id = own.id;
    doc.items.push(ProjectItem::Solid(own));
    if let Some(l) = doc
        .comp_mut(layer.comp_id)
        .and_then(|c| c.layers.iter_mut().find(|l| l.id == layer.layer_id))
    {
        l.kind = match &l.kind {
            LayerKind::Sequence { clips } => LayerKind::Sequence {
                clips: redrawn(clips, id).into(),
            },
            _ => LayerKind::Solid { def: id },
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::api::effect::{BridgeAnimationLane, BridgeLaneBlend};

    const PROPS: [BridgeTransformProp; 3] = [
        BridgeTransformProp::OwnColourR,
        BridgeTransformProp::OwnColourG,
        BridgeTransformProp::OwnColourB,
    ];

    fn drawn(layer: &LayerReference) -> [f32; 4] {
        let held = layer.item().unwrap();
        let base = held.own_colour(&layer.document().unwrap()).unwrap();
        held.shaded(base, &|p| p.value_at(0.0)).0
    }

    #[test]
    fn a_shaded_layer_keeps_its_shade_when_its_own_colour_changes() {
        let project = crate::api::state::LumitBridgeState::new_project(None).unwrap();
        let comp = project.new_composition("Scene".into(), None).unwrap();
        let shaded = comp.add_solid_layer(None).unwrap();
        let LayerKind::Solid { def } = shaded.item().unwrap().kind else {
            panic!("a solid layer")
        };
        let other = comp.add_solid_layer(None).unwrap();
        other
            .commit(Op::SetLayerKind {
                comp: other.comp_id,
                layer: other.layer_id,
                kind: Box::new(LayerKind::Solid { def }),
            })
            .unwrap();
        let text = comp.add_text_layer(None).unwrap();
        for layer in [&shaded, &text] {
            let own = layer.get_transform().unwrap().own_colour.unwrap();
            let lane = BridgeAnimationLane {
                id: Uuid::from_u128(7),
                name: String::new(),
                enabled: true,
                linked: false,
                blend: BridgeLaneBlend::Multiply,
                value: BridgeScalar::Static(0.0),
                weight: BridgeScalar::Static(50.0),
            };
            let lit = [own.r, own.g, own.b]
                .map(|base| BridgeScalar::Layered(Box::new(base), vec![lane.clone()]));
            let plain = drawn(layer);
            layer
                .set_transforms(PROPS.to_vec(), lit.to_vec(), None)
                .unwrap();
            assert_eq!(drawn(layer)[0], plain[0] * 0.5);

            let before = drawn(layer);
            let green = [0.0, 0.5, 0.0].map(BridgeScalar::Static);
            layer
                .set_transforms(PROPS.to_vec(), green.to_vec(), None)
                .unwrap();
            assert_eq!(drawn(layer), [0.0, 0.25, 0.0, 1.0]);
            assert_eq!(drawn(&other), [1.0; 4]);
            project.undo().unwrap();
            assert_eq!(drawn(layer), before);
        }
    }
}
