use crate::anim::{Animation, Property};
use crate::model::{Composition, Layer, LayerKind};
use crate::routes::{AudioRoutes, RouteError};

pub(super) fn boundary(
    comp: &Composition,
    packed: &[Layer],
    leave: bool,
) -> Result<AudioRoutes, RouteError> {
    let moves = |id| packed.iter().any(|l| l.id == id);
    let mut common = None;
    for layer in &comp.layers {
        let moving = moves(layer.id);
        let routes = &layer.audio_routes;
        if routes.sidechains.iter().any(|r| moving != moves(r.source))
            || (moving
                && !leave
                && layer.duck.is_some_and(|duck| !moves(duck.behind))
                && !packed.iter().all(|other| other.duck == layer.duck))
        {
            return Err(RouteError::CompositionBoundary);
        }
        if !moving {
            if routes.output.is_some_and(moves) {
                return Err(RouteError::CompositionBoundary);
            }
            if routes.sends.iter().any(|s| moves(s.bus)) {
                return Err(RouteError::CompositionBoundary);
            }
            continue;
        }
        if leave {
            common = Some(routes.clone());
            continue;
        }
        if routes.output.is_some_and(moves) {
            if routes.sends.iter().any(|s| !moves(s.bus)) {
                return Err(RouteError::CompositionBoundary);
            }
            continue;
        }
        let sends: Vec<_> = routes
            .sends
            .iter()
            .filter(|s| !moves(s.bus))
            .cloned()
            .collect();
        if sends
            .iter()
            .any(|s| s.pre || !matches!(s.level_db.animation, Animation::Static(_)))
        {
            return Err(RouteError::CompositionBoundary);
        }
        if !layer.audio_only
            && routes.output.is_none()
            && sends.is_empty()
            && !matches!(
                &layer.kind,
                LayerKind::Footage { .. } | LayerKind::Precomp { .. }
            )
            && !matches!(&layer.kind,LayerKind::Sequence{clips} if clips.iter().any(|c|c.audible))
        {
            continue;
        }
        let external = AudioRoutes {
            output: routes.output,
            sends,
            ..Default::default()
        };
        if common.as_ref().is_some_and(|current| current != &external) {
            return Err(RouteError::CompositionBoundary);
        }
        common = Some(external);
    }
    Ok(common.unwrap_or_default())
}

pub(super) fn inside(layer: &mut Layer, packed: &[Layer], leave: bool) {
    if leave {
        layer.graph = Default::default();
        layer.volume_db = Property::zero();
        layer.pan = Property::zero();
        layer.audio_routes = Default::default();
        layer.audio_gain_db = 0.;
        layer.pitch_follows_speed = false;
    } else {
        let moves = |id| packed.iter().any(|l| l.id == id);
        layer.audio_routes.output = layer.audio_routes.output.filter(|id| moves(*id));
        layer.audio_routes.sends.retain(|s| moves(s.bus));
    }
}
