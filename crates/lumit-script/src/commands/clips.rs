use lumit_core::anim::Property;
use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::sequence::geometry::PicturePlacement;
use lumit_core::sequence::{clips_span, transition, Clip, ClipSource, Fade, FadeShape};
use lumit_core::time::{CompTime, Rational};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::keys::{animation_json, defaulted, keyed, KeyArgs, Values};
use super::{bad, commit, exact, find_comp, find_layer, items, layers, present, Time};
use crate::{Host, ScriptError};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FadeArgs {
    duration: Time,
    #[serde(default)]
    shape: FadeShape,
}

impl FadeArgs {
    fn fade(self, comp: &Composition, length: Rational) -> Result<Fade, ScriptError> {
        let seconds = self.duration.at(comp.frame_rate)?;
        if seconds.is_negative() || seconds > length {
            return Err(bad("A fade runs from zero to the length of the clip."));
        }
        let shape = match self.shape {
            FadeShape::Custom { x1, y1, x2, y2 } => FadeShape::custom(x1, y1, x2, y2),
            other => other,
        };
        Ok(Fade { seconds, shape })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Args {
    comp: String,
    layer: String,
    clip: Option<Uuid>,
    item: Option<String>,
    source_in: Option<Time>,
    duration: Option<Time>,
    at: Option<Time>,
    trim_start: Option<Time>,
    trim_end: Option<Time>,
    gain_db: Option<f64>,
    gain_keys: Option<Vec<KeyArgs>>,
    fade_in: Option<FadeArgs>,
    fade_out: Option<FadeArgs>,
    #[serde(default, deserialize_with = "present")]
    transition: Option<Option<String>>,
}

fn source(doc: &Document, comp: &Composition, key: &str) -> Result<ClipSource, ScriptError> {
    match items::find_item(doc, key)? {
        ProjectItem::Footage(f) => Ok(ClipSource::Footage(f.id)),
        ProjectItem::Solid(s) => Ok(ClipSource::Solid(s.id)),
        ProjectItem::Composition(c) => {
            if c.id == comp.id || layers::holds(doc, c, comp.id, &mut Vec::new()) {
                return Err(bad("A clip cannot place a comp inside itself."));
            }
            Ok(ClipSource::Comp(c.id))
        }
        ProjectItem::Folder(_) => Err(bad("A clip needs footage, a solid or a comp.")),
    }
}

fn range() -> ScriptError {
    bad("That clip span is out of range.")
}

fn local(t: Time, comp: &Composition, layer: &Layer) -> Result<Rational, ScriptError> {
    let at = t
        .at(comp.frame_rate)?
        .checked_sub(layer.start_offset.0)
        .map_err(|_| range())?;
    if at.is_negative() {
        return Err(bad("A clip cannot start before its layer's zero."));
    }
    Ok(at)
}

fn clip_json(c: &Clip, layer: &Layer) -> Result<Value, ScriptError> {
    let at = layer
        .start_offset
        .0
        .checked_add(c.place_start)
        .map_err(|_| range())?;
    let fade = |f: Fade| json!({"duration": exact(f.seconds), "shape": f.shape});
    Ok(json!({
        "id": c.id, "item": c.source.id(), "at": exact(at), "duration": exact(c.place_duration),
        "source_in": exact(c.source_in), "source_out": exact(c.source_out),
        "gain_db": c.gain_level(),
        "gain_keys": if c.gain_keyed() { animation_json(&c.gain_db, at) } else { Value::Null },
        "fade_in": fade(c.fade_in), "fade_out": fade(c.fade_out),
        "transition": c.transition.as_ref().map(|e| &e.effect.match_name),
    }))
}

fn row(layer: &Layer) -> Result<&[Clip], ScriptError> {
    match &layer.kind {
        LayerKind::Sequence { clips } => Ok(clips),
        _ => Err(bad("Clips belong on a Sequence layer.")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListArgs {
    comp: String,
    layer: String,
}

pub(super) fn list(host: &dyn Host, a: ListArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let layer = find_layer(find_comp(&doc, &a.comp)?, &a.layer)?;
    let clips = row(layer)?
        .iter()
        .map(|c| clip_json(c, layer))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "clips": clips }))
}

fn save(
    host: &dyn Host,
    comp: &Composition,
    layer: &Layer,
    mut clips: Vec<Clip>,
    requested: Option<Uuid>,
) -> Result<(), ScriptError> {
    clips.sort_by_key(|c| c.place_start);
    let mut ends = [Rational::ZERO; 2];
    for c in &mut clips {
        if c.place_start < ends[0] {
            return Err(bad("Three clips cannot overlap on one Sequence layer."));
        }
        if c.place_start >= ends[1] && c.transition.is_some() {
            if Some(c.id) == requested {
                return Err(bad(
                    "A transition needs an overlap at the start of the clip.",
                ));
            }
            c.transition = None;
        }
        let end = c
            .place_start
            .checked_add(c.place_duration)
            .map_err(|_| range())?;
        ends = [end.min(ends[1]), end.max(ends[1])];
    }
    let span = clips_span(&clips);
    let mut ops = vec![Op::SetSequenceClips {
        comp: comp.id,
        layer: layer.id,
        clips,
    }];
    if let Some((start, end)) = span {
        let point = |t| {
            layer
                .start_offset
                .0
                .checked_add(t)
                .map(CompTime)
                .map_err(|_| range())
        };
        let (in_point, out_point) = (point(start)?, point(end)?);
        if (in_point, out_point) != (layer.in_point, layer.out_point) {
            ops.push(Op::SetLayerSpan {
                comp: comp.id,
                layer: layer.id,
                in_point,
                out_point,
                start_offset: layer.start_offset,
            });
        }
    }
    commit(host.store(), ops)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeleteArgs {
    comp: String,
    layer: String,
    clip: Uuid,
}

pub(super) fn delete(host: &dyn Host, a: DeleteArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let mut clips = row(layer)?.to_vec();
    let index = index_of(&clips, a.clip)?;
    clips.remove(index);
    save(host, comp, layer, clips, None)?;
    Ok(json!({"id": a.clip}))
}

fn index_of(clips: &[Clip], id: Uuid) -> Result<usize, ScriptError> {
    clips
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| ScriptError::NotFound(format!("There is no clip {id} on this layer.")))
}

pub(super) fn edit(host: &dyn Host, a: Args, add: bool) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let mut clips = row(layer)?.to_vec();
    let mut clip = if add {
        if a.clip.is_some() || a.trim_start.is_some() || a.trim_end.is_some() {
            return Err(bad("Only clip.set takes a clip or trims."));
        }
        let item = a
            .item
            .as_deref()
            .ok_or_else(|| bad("Give an item to place."))?;
        let source = source(&doc, comp, item)?;
        let start = a.source_in.unwrap_or(Time::Frame(0)).at(comp.frame_rate)?;
        let duration = a
            .duration
            .ok_or_else(|| bad("Give the clip's duration."))?
            .at(comp.frame_rate)?;
        if duration <= Rational::ZERO || start.is_negative() {
            return Err(range());
        }
        let end = start.checked_add(duration).map_err(|_| range())?;
        let at = local(
            a.at.ok_or_else(|| bad("Give the clip's start."))?,
            comp,
            layer,
        )?;
        let mut clip = Clip::new(source, start, end, at, duration);
        if !layer.audio_only {
            let canvas = (comp.width, comp.height);
            let size = match source {
                ClipSource::Comp(id) => doc.comp(id).map(|c| (c.width, c.height)),
                ClipSource::Solid(id) => doc.solid(id).map(|s| (s.width, s.height)),
                _ => host.footage_info(source.id()).map(|f| (f.width, f.height)),
            };
            let size = size.filter(|(w, h)| *w > 0 && *h > 0).unwrap_or(canvas);
            let [size, canvas] = [size, canvas].map(|(w, h)| (f64::from(w), f64::from(h)));
            clip.placement = PicturePlacement::arriving(source, size, canvas);
        }
        clip
    } else {
        if a.item.is_some() || a.source_in.is_some() || a.duration.is_some() {
            return Err(bad("Only clip.add takes item, source_in or duration."));
        }
        let id = a.clip.ok_or_else(|| bad("Give the clip's id."))?;
        let mut c = clips.remove(index_of(&clips, id)?);
        let edge = |t: Option<Time>| t.map(|t| local(t, comp, layer)).transpose();
        let (start, end) = (edge(a.trim_start)?, edge(a.trim_end)?);
        let start_first = end.is_some_and(|end| end <= c.place_start);
        for at_start in [start_first, !start_first] {
            let moved = if at_start {
                start
                    .filter(|t| *t != c.place_start)
                    .map(|t| c.trim_start(t).or_else(|| c.extend_start(t)))
            } else {
                end.filter(|t| *t != c.place_end())
                    .map(|t| c.trim_end(t).or_else(|| c.extend_end(t)))
            };
            if let Some(moved) = moved {
                c = moved.ok_or_else(range)?;
            }
        }
        if let Some(t) = a.at {
            let delta = local(t, comp, layer)?
                .checked_sub(c.place_start)
                .map_err(|_| range())?;
            c = c.slide(delta).ok_or_else(range)?;
        }
        c
    };
    match (a.gain_db, a.gain_keys) {
        (Some(_), Some(_)) => return Err(bad("Give gain_db or gain_keys, one at a time.")),
        (Some(db), None) => clip.gain_db = Property::fixed(db),
        (None, Some(keys)) => {
            let zero = layer
                .start_offset
                .0
                .checked_add(clip.place_start)
                .map_err(|_| range())?;
            let animation = keyed(
                defaulted(keys, host.new_key_side()),
                comp.frame_rate,
                zero,
                |value| match value {
                    Values::One(_) => Ok(1),
                    _ => Err(bad("Each gain key takes one level in dB.")),
                },
            )?
            .pop()
            .ok_or_else(|| bad("Give at least one gain key."))?;
            clip.gain_db = Property::zero();
            clip.gain_db.set_animation(animation);
        }
        (None, None) => {}
    }
    if let Some(f) = a.fade_in {
        clip.fade_in = f.fade(comp, clip.place_duration)?;
    }
    if let Some(f) = a.fade_out {
        clip.fade_out = f.fade(comp, clip.place_duration)?;
    }
    let mut requested = None;
    if let Some(name) = a.transition {
        clip.transition = match name {
            Some(_) if layer.audio_only => return Err(bad("A sound overlap is a crossfade.")),
            Some(name) => {
                requested = Some(clip.id);
                Some(
                    transition::fresh(&name, None, f64::from(comp.width), f64::from(comp.height))
                        .ok_or_else(|| bad(format!("There is no transition called {name}.")))?,
                )
            }
            None => None,
        };
    }
    let id = clip.id;
    clips.push(clip);
    save(host, comp, layer, clips, requested)?;
    let current = host.store().snapshot();
    let layer = find_layer(
        find_comp(&current, &comp.id.to_string())?,
        &layer.id.to_string(),
    )?;
    let clips = row(layer)?;
    clip_json(&clips[index_of(clips, id)?], layer)
}
