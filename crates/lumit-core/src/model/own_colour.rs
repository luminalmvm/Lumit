use super::{Document, Layer, LayerKind, LinearColour, TransformProp};
use crate::anim::{Animation, Property};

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
