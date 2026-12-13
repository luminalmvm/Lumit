use crate::anim::{Animation, Property};
use crate::model::{Composition, Layer};
use crate::ops::{Op, OpError};
use crate::routes::AudioSend;
use crate::time::CompTime;
use std::collections::BTreeSet;
use uuid::Uuid;

pub struct Selection<'a> {
    pub composition: &'a Composition,
    pub rows: Vec<(usize, &'a Layer)>,
}

impl<'a> Selection<'a> {
    pub fn resolve(
        composition: &'a Composition,
        ids: &[Uuid],
        allow_locked: bool,
    ) -> Result<Self, OpError> {
        let asked: BTreeSet<_> = ids.iter().copied().collect();
        let rows: Vec<_> = composition
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| asked.contains(&l.id))
            .collect();
        if rows.len() != asked.len() || asked.len() != ids.len() {
            return Err(OpError::UnknownLayer);
        }
        if !allow_locked && rows.iter().any(|(_, l)| l.switches.locked) {
            return Err(OpError::LayerLocked);
        }
        Ok(Self { composition, rows })
    }

    pub fn removal(&self) -> Vec<Op> {
        let comp = self.composition.id;
        let mut ops = Vec::new();
        let removed: BTreeSet<_> = self.rows.iter().map(|(_, l)| l.id).collect();
        for row in &self.composition.layers {
            let layer = row.id;
            if removed.contains(&layer) {
                continue;
            }
            if row
                .matte
                .as_ref()
                .is_some_and(|matte| removed.contains(&matte.layer))
            {
                ops.push(Op::SetLayerMatte {
                    comp,
                    layer,
                    matte: None,
                });
            }
            if row.parent.is_some_and(|parent| removed.contains(&parent)) {
                ops.push(Op::SetLayerParent {
                    comp,
                    layer,
                    parent: None,
                });
            }
            if row.duck.is_some_and(|duck| removed.contains(&duck.behind)) {
                ops.push(Op::SetLayerDuck {
                    comp,
                    layer,
                    duck: None,
                });
            }
            let mut routes = row.audio_routes.clone();
            routes.output = routes.output.filter(|output| !removed.contains(output));
            routes.sends.retain(|send| !removed.contains(&send.bus));
            routes
                .sidechains
                .retain(|port| !removed.contains(&port.source));
            if routes != row.audio_routes {
                ops.push(Op::SetLayerRoutes {
                    comp,
                    layer,
                    routes,
                });
            }
        }
        ops.extend(
            self.rows
                .iter()
                .map(|(_, l)| Op::RemoveLayer { comp, layer: l.id }),
        );
        ops
    }
}

pub fn copies(
    originals: &[&Layer],
    target: &Composition,
    same_comp: bool,
    at: Option<CompTime>,
) -> Result<Vec<Layer>, OpError> {
    let mut copies = super::identity::layers(originals).ok_or(OpError::UnknownLayer)?;
    let mut local: BTreeSet<_> = copies.iter().map(|l| l.id).collect();
    if local.len() != originals.len() {
        return Err(OpError::UnknownLayer);
    }
    if same_comp {
        local.extend(target.layers.iter().map(|l| l.id));
    }
    let anchor = copies.iter().map(|l| l.in_point.0).min();
    let mut names: Vec<_> = target
        .layers
        .iter()
        .map(|l| l.name.to_lowercase())
        .collect();
    for layer in &mut copies {
        layer.audio_routes.output = layer.audio_routes.output.filter(|v| local.contains(v));
        layer.audio_routes.sends.retain(|s| local.contains(&s.bus));
        layer
            .audio_routes
            .sidechains
            .retain(|s| local.contains(&s.source));
        layer.duck = layer.duck.filter(|d| local.contains(&d.behind));
        layer.parent = layer.parent.filter(|id| local.contains(id));
        if layer
            .matte
            .as_ref()
            .is_some_and(|m| !local.contains(&m.layer))
        {
            layer.matte = None;
        }
        if let (Some(at), Some(anchor)) = (at, anchor) {
            let when = layer
                .in_point
                .0
                .checked_sub(anchor)
                .and_then(|d| d.checked_add(at.0))
                .map_err(|_| OpError::InvalidSpan)?;
            (layer.in_point, layer.out_point, layer.start_offset) = crate::ops::edit_layer_span(
                layer.in_point,
                layer.out_point,
                layer.start_offset,
                CompTime(when),
                crate::ops::SpanEdit::MoveIn,
            )
            .ok_or(OpError::InvalidSpan)?;
        }
        if let Some(name) = crate::fx::names::free_name(&layer.name, &names) {
            layer.name = name;
        }
        names.push(layer.name.to_lowercase());
    }
    Ok(copies)
}

#[derive(Clone, Copy)]
pub enum RouteEdit {
    Output(Option<Uuid>),
    Send { bus: Uuid, enabled: bool },
    Mute { bus: Uuid, muted: bool },
}

impl RouteEdit {
    pub fn operation(self, comp: Uuid, row: &Layer) -> Option<Op> {
        let mut routes = row.audio_routes.clone();
        match self {
            Self::Output(output) => routes.output = output,
            Self::Send { bus, enabled } => {
                if !enabled {
                    routes.sends.retain(|s| s.bus != bus);
                } else if !routes.sends.iter().any(|s| s.bus == bus) {
                    routes.sends.push(AudioSend {
                        bus,
                        level_db: Property::zero(),
                        pre: false,
                        muted: false,
                    });
                }
            }
            Self::Mute { bus, muted } => {
                routes.sends.iter_mut().find(|s| s.bus == bus)?.muted = muted
            }
        }
        (routes != row.audio_routes).then_some(Op::SetLayerRoutes {
            comp,
            layer: row.id,
            routes,
        })
    }
}

pub fn reset_level(
    comp: &Composition,
    row: &Layer,
    pan: bool,
    frame: i64,
) -> Result<Option<Op>, OpError> {
    let old = if pan { &row.pan } else { &row.volume_db };
    let animation = match &old.animation {
        Animation::Static(v) if *v == 0.0 => return Ok(None),
        Animation::Static(_) => Animation::Static(0.0),
        Animation::Keyframed(keys) => {
            let mut keys = keys.clone();
            let at = comp
                .frame_rate
                .time_of_frame(frame)
                .and_then(|t| t.0.checked_sub(row.start_offset.0))
                .map_err(|_| OpError::InvalidSpan)?;
            let index = keys.partition_point(|k| k.time < at);
            if let Some(key) = keys.get_mut(index).filter(|k| k.time == at) {
                if key.value == 0.0 {
                    return Ok(None);
                }
                key.value = 0.0;
            } else {
                keys.insert(
                    index,
                    crate::anim::Keyframe {
                        time: at,
                        value: 0.0,
                        interp_in: crate::anim::SideInterp::Linear,
                        interp_out: crate::anim::SideInterp::Linear,
                    },
                );
            }
            Animation::Keyframed(keys)
        }
        Animation::Expression(_) => return Err(OpError::PropNotOnLayer),
    };
    let comp = comp.id;
    let layer = row.id;
    Ok(Some(if pan {
        Op::SetLayerPan {
            comp,
            layer,
            animation,
        }
    } else {
        Op::SetLayerVolume {
            comp,
            layer,
            animation,
        }
    }))
}
