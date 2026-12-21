use crate::anim::Property;
use crate::model::{Layer, LayerKind, TransformProp};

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
    Row(TransformProp),
    Colour,
    HazeColour,
}

impl Tr {
    pub(super) fn key(self) -> u64 {
        match self {
            Tr::Position => 0,
            Tr::Anchor => 1,
            Tr::Scale => 2,
            Tr::Rotation => 3,
            Tr::RotationX => 4,
            Tr::RotationY => 5,
            Tr::Opacity => 6,
            Tr::Orientation => 7,
            Tr::PointOfInterest => 8,
            Tr::Row(TransformProp::Zoom) => 9,
            Tr::Colour => 10,
            Tr::HazeColour => 11,
            Tr::Row(row) => 100 + row as u64,
        }
    }
}

pub(super) struct Parts<'a> {
    pub(super) props: [Option<&'a Property>; 4],
    pub(super) tail: [Option<f64>; 3],
    pub(super) colour: Option<&'a [Property]>,
}

impl<'a> Parts<'a> {
    pub(super) fn colour(channels: &'a [Property]) -> Self {
        Parts {
            props: std::array::from_fn(|i| channels.get(i)),
            tail: [(channels.len() == 3).then_some(1.0), None, None],
            colour: Some(channels),
        }
    }

    pub(super) fn one(p: &'a Property) -> Self {
        Parts {
            props: [Some(p), None, None, None],
            tail: [None; 3],
            colour: None,
        }
    }

    pub(super) fn two(x: &'a Property, y: &'a Property) -> Self {
        Parts {
            props: [Some(x), Some(y), None, None],
            tail: [None; 3],
            colour: None,
        }
    }

    pub(super) fn fixed(value: f64) -> Self {
        Parts {
            props: [None; 4],
            tail: [Some(value), None, None],
            colour: None,
        }
    }
}

/// The transform property After Effects calls `name`, where `layer` has it.
pub(super) fn transform_name(layer: &Layer, name: &str) -> Option<Tr> {
    use TransformProp as P;
    let camera = matches!(layer.kind, LayerKind::Camera { .. });
    let light = matches!(layer.kind, LayerKind::Light { .. });
    Some(match name {
        "position" => Tr::Position,
        "anchorPoint" => Tr::Anchor,
        "scale" => Tr::Scale,
        "rotation" | "zRotation" => Tr::Rotation,
        "xRotation" => Tr::RotationX,
        "yRotation" => Tr::RotationY,
        "opacity" => Tr::Opacity,
        "orientation" => Tr::Orientation,
        "pointOfInterest" if camera || light => Tr::PointOfInterest,
        "zoom" if camera => Tr::Row(P::Zoom),
        "focusDistance" if camera => Tr::Row(P::FocusDistance),
        "aperture" if camera => Tr::Row(P::Aperture),
        "blurLevel" if camera => Tr::Row(P::BlurLevel),
        "intensity" if light => Tr::Row(P::LightIntensity),
        "color" | "colour" if light => Tr::Colour,
        "coneAngle" if light => Tr::Row(P::ConeAngle),
        "coneFeather" if light => Tr::Row(P::ConeFeather),
        "radius" if light => Tr::Row(P::LightRadius),
        "falloffDistance" if light => Tr::Row(P::FalloffDistance),
        "width" if light => Tr::Row(P::LightWidth),
        "height" if light => Tr::Row(P::LightHeight),
        "shadowDarkness" if light => Tr::Row(P::ShadowDarkness),
        "shadowDiffusion" if light => Tr::Row(P::ShadowDiffusion),
        "backgroundBlur" if light => Tr::Row(P::BackgroundBlur),
        "hazeAmount" if light => Tr::Row(P::HazeAmount),
        "hazeDensity" if light => Tr::Row(P::HazeDensity),
        "hazeColor" | "hazeColour" if light => Tr::HazeColour,
        "hazeFalloff" if light => Tr::Row(P::HazeFalloff),
        "hazeScatter" if light => Tr::Row(P::HazeScatter),
        "hazeNoise" if light => Tr::Row(P::HazeNoise),
        "hazeNoiseSize" if light => Tr::Row(P::HazeNoiseSize),
        "hazeNoiseSpeed" if light => Tr::Row(P::HazeNoiseSpeed),
        _ => return None,
    })
}
