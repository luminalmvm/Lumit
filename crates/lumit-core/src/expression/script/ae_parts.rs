use crate::anim::Property;
use crate::model::{Layer, LayerKind};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tr {
    Position,
    Anchor,
    Scale,
    Rotation,
    RotationX,
    RotationY,
    Opacity,
    Orientation,
    PointOfInterest,
    Zoom,
}

pub(super) struct Parts<'a> {
    pub(super) props: [Option<&'a Property>; 4],
    pub(super) tail: [Option<f64>; 3],
}

impl<'a> Parts<'a> {
    pub(super) fn one(p: &'a Property) -> Self {
        Parts {
            props: [Some(p), None, None, None],
            tail: [None; 3],
        }
    }

    pub(super) fn two(x: &'a Property, y: &'a Property) -> Self {
        Parts {
            props: [Some(x), Some(y), None, None],
            tail: [None; 3],
        }
    }

    pub(super) fn fixed(value: f64) -> Self {
        Parts {
            props: [None; 4],
            tail: [Some(value), None, None],
        }
    }
}

/// The transform property After Effects calls `name`, where `layer` has it.
pub(super) fn transform_name(layer: &Layer, name: &str) -> Option<Tr> {
    let camera = matches!(layer.kind, LayerKind::Camera { .. });
    Some(match name {
        "position" => Tr::Position,
        "anchorPoint" => Tr::Anchor,
        "scale" => Tr::Scale,
        "rotation" | "zRotation" => Tr::Rotation,
        "xRotation" => Tr::RotationX,
        "yRotation" => Tr::RotationY,
        "opacity" => Tr::Opacity,
        "orientation" => Tr::Orientation,
        "pointOfInterest" if camera => Tr::PointOfInterest,
        "zoom" if camera => Tr::Zoom,
        _ => return None,
    })
}
