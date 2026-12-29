use uuid::Uuid;

use super::{Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef, TransformProp};
use crate::anim::{Animation, Property};
use crate::comp_graph::GraphNode;
use crate::ops::{AutoFolderKind, Op};
use crate::sequence::{Clip, ClipSource};

pub const OWN_COLOUR: [TransformProp; 3] = [
    TransformProp::OwnColourR,
    TransformProp::OwnColourG,
    TransformProp::OwnColourB,
];

pub(crate) fn unset() -> Box<[Property; 3]> {
    Box::new([Property::zero(), Property::zero(), Property::zero()])
}

#[allow(clippy::borrowed_box)]
pub(super) fn is_unset(p: &Box<[Property; 3]>) -> bool {
    p.iter().all(crate::paint::is_static_zero)
}

impl Layer {
    #[must_use]
    pub fn own_solid<'a>(&self, doc: &'a Document) -> Option<&'a SolidDef> {
        crate::planes::sources::item(doc, self).and_then(|id| doc.solid(id))
    }

    #[must_use]
    pub fn own_colour(&self, doc: &Document) -> Option<LinearColour> {
        match &self.kind {
            LayerKind::Text { document } => document.style.fill_on.then_some(document.fill),
            _ => self.own_solid(doc).map(|solid| solid.colour),
        }
    }

    #[must_use]
    pub fn clip_colour(
        &self,
        doc: &Document,
        base: LinearColour,
        read: &dyn Fn(&Property) -> f64,
    ) -> LinearColour {
        if self.own_colour_is_plain() || self.own_solid(doc).is_none() {
            return base;
        }
        self.shaded(base, read)
    }

    #[must_use]
    pub fn own_colour_is_plain(&self) -> bool {
        self.transform
            .own_colour
            .iter()
            .all(|p| matches!(p.animation, Animation::Static(_)))
    }

    #[must_use]
    pub fn shaded(&self, base: LinearColour, read: &dyn Fn(&Property) -> f64) -> LinearColour {
        let mut out = base;
        for (channel, p) in out.0.iter_mut().zip(self.transform.own_colour.iter()) {
            let now = match &p.animation {
                Animation::Static(_) => continue,
                Animation::Layered(stack) if matches!(stack.base, Animation::Static(_)) => {
                    let mut p = p.clone();
                    *p.animation.base_mut() = Animation::Static(f64::from(*channel));
                    read(&p)
                }
                _ => read(p),
            };
            #[allow(clippy::cast_possible_truncation)]
            if now.is_finite() {
                *channel = now.max(0.0) as f32;
            }
        }
        out
    }
}

fn draws(layer: &Layer, def: Uuid) -> usize {
    match &layer.kind {
        LayerKind::Solid { def: d } => usize::from(*d == def),
        LayerKind::Sequence { clips } => clips
            .iter()
            .filter(|c| c.sources().any(|s| s == ClipSource::Solid(def)))
            .count(),
        _ => 0,
    }
}

fn reads(doc: &Document, def: Uuid) -> usize {
    doc.comps()
        .filter_map(|comp| comp.graph.as_ref())
        .flat_map(|graph| &graph.nodes)
        .filter(|node| matches!(node, GraphNode::Read { item, .. } if *item == def))
        .count()
}

#[must_use]
pub fn solid_users(doc: &Document, def: Uuid) -> usize {
    let layers = doc.comps().flat_map(|comp| &comp.layers);
    layers.filter(|layer| draws(layer, def) > 0).count() + reads(doc, def)
}

#[must_use]
pub fn solid_is_shared(doc: &Document, def: Uuid, clip: Option<Uuid>) -> bool {
    if clip.is_none() {
        return solid_users(doc, def) > 1;
    }
    let layers = doc.comps().flat_map(|comp| &comp.layers);
    layers.map(|layer| draws(layer, def)).sum::<usize>() + reads(doc, def) > 1
}

#[must_use]
pub fn set_solid_ops(solid: SolidDef) -> Vec<Op> {
    vec![Op::SetSolidDef {
        def: solid.id,
        name: solid.name,
        colour: solid.colour,
        width: solid.width,
        height: solid.height,
    }]
}

#[must_use]
pub fn redrawn(clips: &[Clip], only: Option<Uuid>, def: Uuid) -> Vec<Clip> {
    let mut clips = clips.to_vec();
    for clip in &mut clips {
        if only.is_none_or(|id| clip.id == id) {
            clip.source = ClipSource::Solid(def);
        }
    }
    clips
}

#[must_use]
pub fn own_solid_ops(
    doc: &Document,
    comp: Uuid,
    layer: Uuid,
    clip: Option<Uuid>,
    mut own: SolidDef,
) -> Vec<Op> {
    let (folder, mut ops) = crate::edits::ensure_auto_folder_ops(doc, AutoFolderKind::Solids);
    let added = ops
        .iter()
        .filter(|o| matches!(o, Op::AddItem { .. }))
        .count();
    own.id = Uuid::now_v7();
    let id = own.id;
    ops.push(Op::AddItem {
        index: doc.items.len() + added,
        item: Box::new(ProjectItem::Solid(own)),
    });
    ops.push(crate::edits::file_into_folder_op(doc, folder, id));
    let held = doc
        .comp(comp)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer));
    ops.push(match held.map(|l| &l.kind) {
        Some(LayerKind::Sequence { clips }) => Op::SetSequenceClips {
            comp,
            layer,
            clips: redrawn(clips, clip, id),
        },
        _ => Op::SetLayerKind {
            comp,
            layer,
            kind: Box::new(LayerKind::Solid { def: id }),
        },
    });
    ops
}
