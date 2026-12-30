use super::comp_settings::through_lock;
use crate::anim::{Animation, Property};
use crate::group::retime::{moment_shown, GroupClocks};
use crate::model::{Composition, Document, Layer};
use crate::ops::{Op, OpError};
use crate::routes::AudioSend;
use crate::time::CompTime;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

pub struct Selection<'a> {
    pub composition: &'a Composition,
    pub rows: Vec<(usize, &'a Layer)>,
}

impl<'a> Selection<'a> {
    pub fn resolve(composition: &'a Composition, ids: &[Uuid]) -> Result<Self, OpError> {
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
        Ok(Self { composition, rows })
    }

    pub fn removal(&self) -> Vec<Op> {
        let comp = self.composition.id;
        let removed: BTreeSet<_> = self.rows.iter().map(|(_, l)| l.id).collect();
        let kept = self.composition.layers.iter();
        kept.filter(|l| !removed.contains(&l.id))
            .flat_map(|l| cut_links(comp, l, &removed))
            .chain(
                self.rows
                    .iter()
                    .map(|(_, l)| Op::RemoveLayer { comp, layer: l.id }),
            )
            .collect()
    }
}

pub fn let_go(comp: &Composition, removed: &BTreeSet<Uuid>) -> Vec<Op> {
    let kept = comp.layers.iter().filter(|l| !removed.contains(&l.id));
    kept.flat_map(|l| through_lock(comp.id, l, cut_links(comp.id, l, removed)))
        .collect()
}

pub fn duck_behind(comp: &Composition, removed: &BTreeSet<Uuid>, behind: Uuid) -> Vec<Op> {
    let kept = comp.layers.iter().filter(|l| !removed.contains(&l.id));
    let ducked = kept.filter_map(|l| l.duck.map(|duck| (l, duck)));
    let moved = ducked.filter(|(_, duck)| removed.contains(&duck.behind));
    moved
        .flat_map(|(layer, duck)| {
            let op = Op::SetLayerDuck {
                comp: comp.id,
                layer: layer.id,
                duck: Some(crate::mixer::Duck { behind, ..duck }),
            };
            through_lock(comp.id, layer, vec![op])
        })
        .collect()
}

pub type Freed<'a> = &'a dyn Fn(&Arc<Document>, Uuid, Uuid) -> Vec<Op>;

pub fn stay_put(doc: &Arc<Document>, op: Op, freed: Freed<'_>) -> Op {
    let mut gone = BTreeSet::new();
    let mut parents = BTreeMap::new();
    let mut edits = Vec::new();
    op.each(&mut |op| match op {
        Op::RemoveLayer { comp, layer } => {
            gone.insert((*comp, *layer));
        }
        Op::SetLayerParent {
            comp,
            layer,
            parent,
        } => {
            parents.insert((*comp, *layer), *parent);
        }
        op if op.sets_a_layer() => edits.push(op.clone()),
        _ => {}
    });
    let row = |comp, layer| doc.comp(comp)?.layers.iter().find(|l| l.id == layer);
    parents.retain(|&(comp, layer), parent| {
        let was = row(comp, layer).and_then(|l| l.parent);
        parent.is_none()
            && !gone.contains(&(comp, layer))
            && was.is_some_and(|was| gone.contains(&(comp, was)))
    });
    if parents.is_empty() {
        return op;
    }
    let mut then = doc.clone();
    if !edits.is_empty() {
        let next = Arc::make_mut(&mut then);
        for edit in edits {
            let _ = crate::ops::apply(next, &edit);
        }
    }
    let mut ops = vec![op];
    for (comp, layer) in parents.into_keys() {
        let mut kept = freed(&then, comp, layer);
        kept.retain(|op| !matches!(op, Op::SetLayerParent { .. }));
        if let Some(row) = row(comp, layer) {
            ops.extend(through_lock(comp, row, kept));
        }
    }
    match ops.remove(0) {
        Op::Batch { ops: mut first } => {
            first.append(&mut ops);
            Op::Batch { ops: first }
        }
        first => {
            ops.insert(0, first);
            Op::Batch { ops }
        }
    }
}

fn cut_links(comp: Uuid, row: &Layer, removed: &BTreeSet<Uuid>) -> Vec<Op> {
    let layer = row.id;
    let mut ops = Vec::new();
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
    ops
}

pub fn link_only(layer: &mut Layer, local: &BTreeSet<Uuid>) {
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
}

pub fn copies(
    originals: &[&Layer],
    target: &Composition,
    same_comp: bool,
    at: Option<CompTime>,
) -> Result<Vec<Layer>, OpError> {
    let mut copies = super::identity::layers(originals);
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
        link_only(layer, &local);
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
        Animation::Layered(_) => old.animation.with_base(Animation::Static(0.0)),
        Animation::Static(v) if *v == 0.0 => return Ok(None),
        Animation::Static(_) => Animation::Static(0.0),
        Animation::Keyframed(keys) => {
            let mut keys = keys.clone();
            let at = moment_shown(comp, &GroupClocks::new(comp), row.id, frame)
                .and_then(|t| t.0.checked_sub(row.start_offset.0).ok())
                .ok_or(OpError::InvalidSpan)?;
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
            slot: old.extra.get(crate::expression::script::SLOT_KEY).cloned(),
        }
    } else {
        Op::SetLayerVolume {
            comp,
            layer,
            animation,
            slot: old.extra.get(crate::expression::script::SLOT_KEY).cloned(),
        }
    }))
}

fn track_prefix(audio_only: bool) -> &'static str {
    if audio_only {
        "Audio Track "
    } else {
        "Video Track "
    }
}

pub fn has_default_track_name(layer: &Layer) -> bool {
    matches!(layer.kind, crate::model::LayerKind::Sequence { .. })
        && layer
            .name
            .strip_prefix(track_prefix(layer.audio_only))
            .is_some_and(|n| {
                !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
            })
}

pub fn track_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
    audio_only: bool,
) -> impl Iterator<Item = String> + 'a {
    let prefix = track_prefix(audio_only);
    let taken: std::collections::HashSet<_> = names.into_iter().collect();
    (1..=usize::MAX)
        .map(move |n| format!("{prefix}{n}"))
        .filter(move |name| !taken.contains(name.as_str()))
}

pub fn track_name<'a>(names: impl IntoIterator<Item = &'a str>, audio_only: bool) -> String {
    track_names(names, audio_only).next().unwrap_or_default()
}

pub fn split_precomp_sound(picture: &mut Layer, audio_name: String) -> Result<Layer, OpError> {
    use crate::model::LayerKind;
    use crate::sequence::placement;
    let mut picture_clip = placement::from_layer(picture)
        .map_err(|_| OpError::InvalidSpan)?
        .ok_or(OpError::InvalidSpan)?;
    let sound_clip = picture_clip.detach_audio();
    let mut sound = take_audio(picture, audio_name);
    for (layer, clip) in [(picture, picture_clip), (&mut sound, sound_clip)] {
        layer.kind = LayerKind::Sequence {
            clips: vec![clip].into(),
        };
        layer.graph_inputs = None;
        layer.retime = None;
    }
    Ok(sound)
}

fn take_audio(picture: &mut Layer, audio_name: String) -> Layer {
    use crate::model::LayerKind;
    let mut sound = crate::edits::base_layer(
        audio_name,
        LayerKind::Sequence {
            clips: Default::default(),
        },
        picture.out_point.0,
        Default::default(),
    );
    sound.in_point = picture.in_point;
    sound.start_offset = picture.start_offset;
    sound.switches.solo = picture.switches.solo;
    sound.switches.solo_safe = picture.switches.solo_safe;
    sound.switches.exclude_from_ripple = picture.switches.exclude_from_ripple;
    sound.switches.locked = picture.switches.locked;
    sound.switches.audible = picture.switches.audible;
    sound.audio_only = true;
    sound.label = 1;
    sound.automation = picture.automation;
    sound.switches.fx = picture.switches.fx;
    sound.volume_db = std::mem::replace(&mut picture.volume_db, Property::zero());
    sound.pan = std::mem::replace(&mut picture.pan, Property::zero());
    sound.audio_routes = std::mem::take(&mut picture.audio_routes);
    sound.duck = picture.duck.take();
    let (rack, visual) = std::mem::take(&mut picture.effects)
        .into_iter()
        .partition(|fx| crate::fx::builtins::is_audio_effect(&fx.effect.match_name));
    sound.effects = rack;
    picture.effects = visual;
    if !sound.effects.is_empty() {
        sound.graph = picture.graph.clone();
        sound.graph.prune_rows(&sound.effects);
        picture.graph.prune_rows(&picture.effects);
    }
    sound.audio_gain_db = std::mem::take(&mut picture.audio_gain_db);
    sound.pitch_follows_speed = std::mem::take(&mut picture.pitch_follows_speed);
    sound
}

pub fn copy_audio(source: &Layer, name: String) -> Layer {
    let mut sound = take_audio(&mut source.clone(), name);
    sound.id = source.id;
    crate::edits::identity::renew_layer(&mut sound);
    sound
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
