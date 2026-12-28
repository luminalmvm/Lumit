use uuid::Uuid;

use super::{Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef, TransformProp};
use crate::anim::{Animation, Property};
use crate::ops::{AutoFolderKind, Op};
use crate::sequence::ClipSource;

pub const OWN_COLOUR: [TransformProp; 3] = [
    TransformProp::OwnColourR,
    TransformProp::OwnColourG,
    TransformProp::OwnColourB,
];

pub(super) fn unset() -> Box<[Property; 3]> {
    Box::new([Property::zero(), Property::zero(), Property::zero()])
}

#[allow(clippy::borrowed_box)]
pub(super) fn is_unset(p: &Box<[Property; 3]>) -> bool {
    p.iter().all(crate::paint::is_static_zero)
}

impl Layer {
    #[must_use]
    pub fn own_colour(&self, doc: &Document) -> Option<LinearColour> {
        match &self.kind {
            LayerKind::Text { document } => document.style.fill_on.then_some(document.fill),
            LayerKind::Solid { def } => doc.solid(*def).map(|solid| solid.colour),
            _ => None,
        }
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

#[must_use]
pub fn solid_users(doc: &Document, def: Uuid) -> usize {
    doc.comps()
        .flat_map(|comp| &comp.layers)
        .map(|layer| match &layer.kind {
            LayerKind::Solid { def: d } => usize::from(*d == def),
            LayerKind::Sequence { clips } => clips
                .iter()
                .flat_map(|c| c.sources())
                .filter(|s| matches!(s, ClipSource::Solid(d) if *d == def))
                .count(),
            _ => 0,
        })
        .sum()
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
pub fn own_solid_ops(doc: &Document, comp: Uuid, layer: Uuid, mut own: SolidDef) -> Vec<Op> {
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
    ops.push(Op::SetLayerKind {
        comp,
        layer,
        kind: Box::new(LayerKind::Solid { def: id }),
    });
    ops
}
