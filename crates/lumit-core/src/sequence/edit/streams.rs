use super::{EditError, Row};
use crate::model::{AudioStreams, Composition, Layer};
use crate::sequence::{Clip, ClipSource};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Split,
    Merge,
}

impl Change {
    pub fn apply(
        self,
        comp: &Composition,
        rows: &mut Vec<Row>,
        gone: &mut Vec<Uuid>,
        requested: &[Uuid],
        mut describe: impl FnMut(Uuid) -> Vec<String>,
    ) -> Result<(), EditError> {
        let selected = super::select(rows, requested, true)?;
        let mut names = HashMap::new();
        let mut removed = HashSet::new();
        let mut protected = None;
        let mut changed = false;
        for (picked, peers) in &selected.targets {
            let parts = std::iter::once(picked)
                .chain(peers)
                .map(|id| selected.locate(id))
                .collect::<Result<Vec<_>, _>>()?;
            let Some(&(r, c)) = parts
                .iter()
                .filter(|&&(r, c)| rows[r].audible && rows[r].clips[c].audible)
                .min_by_key(|&&(r, c)| (rows[r].audio_only, rows[r].clips[c].id != *picked, r))
            else {
                continue;
            };
            if parts
                .iter()
                .any(|&(i, j)| !rows[i].audible && rows[i].clips[j].audible)
            {
                continue;
            }
            let clip = rows[r].clips[c].clone();
            let ClipSource::Footage(item) = clip.source else {
                continue;
            };
            let others = parts
                .into_iter()
                .filter(|&(i, j)| rows[i].audio_only && rows[i].clips[j].id != clip.id)
                .collect::<Vec<_>>();
            if others
                .iter()
                .any(|&(i, j)| !clip.same_stretch(&rows[i].clips[j]))
            {
                continue;
            }
            let mut places = others
                .iter()
                .flat_map(|&(i, j)| rows[i].clips[j].audio_streams.places().iter().copied())
                .collect::<Vec<_>>();
            match self {
                Self::Split => {
                    let streams = names.entry(item).or_insert_with(|| describe(item));
                    let chosen = to_split(&clip.audio_streams, streams.len());
                    let Some((&first, rest)) = chosen.split_first() else {
                        continue;
                    };
                    let rest: Vec<_> = rest
                        .iter()
                        .copied()
                        .filter(|p| !places.contains(p))
                        .collect();
                    if rest.is_empty() {
                        continue;
                    }
                    if clip.linked_by_user
                        && clip.link.is_some()
                        && rows.iter().flat_map(|row| &row.clips).any(|other| {
                            other.component_link() == clip.link && other.source == clip.source
                        })
                    {
                        continue;
                    }
                    let source = layer(comp, &rows[r])?;
                    let link = clip.link.unwrap_or_else(Uuid::now_v7);
                    let kept = &mut rows[r].clips[c];
                    kept.link = Some(link);
                    kept.linked_by_user = false;
                    kept.audio_streams = AudioStreams::only(first);
                    for place in rest {
                        let mut sound = clip.sound_copy(link);
                        sound.audio_streams = AudioStreams::only(place);
                        land(comp, rows, source, sound, &streams[place as usize])?;
                    }
                }
                Self::Merge => {
                    if others.is_empty() {
                        let streams = names.entry(item).or_insert_with(|| describe(item));
                        if streams.len() < 2 {
                            continue;
                        }
                        places.extend(0..streams.len() as u32);
                    } else {
                        let protected = protected.get_or_insert_with(|| referenced(comp));
                        let kept = layer(comp, &rows[r])?;
                        if others.iter().any(|&(i, j)| {
                            let other = &rows[i].clips[j];
                            !other.audible
                                || !same_level(&clip, other)
                                || protected.contains(&other.id)
                                || protected.contains(&rows[i].id)
                                || !layer(comp, &rows[i]).is_ok_and(|second| same_mix(kept, second))
                        }) {
                            continue;
                        }
                        places.extend_from_slice(clip.audio_streams.places());
                        removed.extend(others.iter().map(|&(i, j)| rows[i].clips[j].id));
                    }
                    let mixed = AudioStreams::of(&places);
                    if others.is_empty() && mixed == clip.audio_streams {
                        continue;
                    }
                    rows[r].clips[c].audio_streams = mixed;
                }
            }
            changed = true;
        }
        if !changed {
            return Err(EditError::Empty);
        }
        if !removed.is_empty() {
            for row in rows {
                if !row.audio_only || !row.clips.iter().any(|c| removed.contains(&c.id)) {
                    continue;
                }
                row.clips.retain(|clip| !removed.contains(&clip.id));
                if row.clips.is_empty() && plain(layer(comp, row)?) {
                    gone.push(row.id);
                }
            }
        }
        Ok(())
    }
}

fn layer<'a>(comp: &'a Composition, row: &Row) -> Result<&'a Layer, EditError> {
    comp.layers
        .iter()
        .find(|l| l.id == row.id)
        .ok_or(EditError::MissingLayer)
}

pub fn land(
    comp: &Composition,
    rows: &mut Vec<Row>,
    source: &Layer,
    sound: Clip,
    name: &str,
) -> Result<(), EditError> {
    let unprocessed = plain(source);
    let group = |id| comp.groups.iter().position(|g| g.members.contains(&id));
    let home = group(source.id);
    if let Some(row) = rows.iter_mut().find(|row| {
        row.audio_only
            && row.audible
            && !row.locked
            && group(row.under.unwrap_or(row.id)) == home
            && match &row.fresh {
                Some(fresh) => fresh.name == name && same_mix(source, fresh),
                None => unprocessed && layer(comp, row).is_ok_and(plain),
            }
            && !row.clips.iter().any(|clip| {
                clip.place_start < sound.place_end() && sound.place_start < clip.place_end()
            })
    }) {
        row.clips.push(sound);
        return Ok(());
    }
    let fresh = crate::edits::layers::copy_audio(source, name.to_owned());
    let mut row = Row::of(&fresh)?.ok_or(EditError::NotSequence)?;
    row.at = comp.layers.len()
        + rows
            .iter()
            .filter(|row| row.fresh.is_some() && row.audio_only)
            .count();
    row.clips.push(sound);
    row.fresh = Some(fresh);
    row.under = Some(source.id);
    rows.push(row);
    Ok(())
}

fn same_level(kept: &Clip, other: &Clip) -> bool {
    kept.gain_db == other.gain_db
        && kept.fade_in == other.fade_in
        && kept.fade_out == other.fade_out
        && kept.fx == other.fx
        && other.transition.is_none()
        && other.takes == kept.takes
        && same_effects(&kept.effects, &other.effects)
}

fn same_effects(a: &[crate::model::EffectInstance], b: &[crate::model::EffectInstance]) -> bool {
    let audio = |fx: &&crate::model::EffectInstance| {
        crate::fx::builtins::is_audio_effect(&fx.effect.match_name)
    };
    let mut left = a.iter().filter(audio);
    for effect in b {
        let Some(original) = left.next() else {
            return false;
        };
        let mut compare = effect.clone();
        compare.id = original.id;
        if compare != *original {
            return false;
        }
    }
    left.next().is_none()
}

fn same_mix(a: &Layer, b: &Layer) -> bool {
    a.audio_routes == b.audio_routes
        && a.audio_gain_db == b.audio_gain_db
        && (a.start_offset == b.start_offset || plain(a) && plain(b))
        && a.volume_db == b.volume_db
        && a.pan == b.pan
        && a.pitch_follows_speed == b.pitch_follows_speed
        && a.duck == b.duck
        && a.switches.fx == b.switches.fx
        && a.switches.solo == b.switches.solo
        && a.switches.solo_safe == b.switches.solo_safe
        && same_effects(&a.effects, &b.effects)
}

fn plain(layer: &Layer) -> bool {
    layer.audio_routes == Default::default()
        && layer.audio_gain_db == 0.0
        && layer.volume_db == crate::anim::Property::zero()
        && layer.pan == crate::anim::Property::zero()
        && layer.automation == Default::default()
        && !layer.pitch_follows_speed
        && layer.duck.is_none()
        && layer.effects.is_empty()
        && layer.markers.is_empty()
        && !layer.switches.solo
        && !layer.switches.solo_safe
        && layer.switches.fx
        && !layer.switches.exclude_from_ripple
}

fn to_split(chosen: &AudioStreams, count: usize) -> Vec<u32> {
    let there = |place: &u32| (*place as usize) < count;
    let sounded: Vec<u32> = chosen.places().iter().copied().filter(there).collect();
    if sounded.len() < 2 && chosen.is_first() {
        return (0..count as u32).collect();
    }
    sounded
}

pub fn referenced(comp: &Composition) -> HashSet<Uuid> {
    use crate::model::{EffectValue, LayerKind};

    let mut ids = HashSet::new();
    for layer in &comp.layers {
        ids.extend(layer.parent);
        ids.extend(layer.matte.iter().map(|matte| matte.layer));
        ids.extend(layer.duck.iter().map(|duck| duck.behind));
        ids.extend(
            layer
                .audio_routes
                .sidechains
                .iter()
                .map(|route| route.source),
        );
    }
    if let Some(angles) = comp.multicam() {
        ids.extend(angles.picture);
        ids.extend(angles.sound);
    }
    if let Some(template) = comp.template() {
        for control in &template.controls {
            ids.insert(control.target.layer());
            ids.extend(
                control
                    .looks
                    .iter()
                    .flatten()
                    .map(|look| look.target.layer()),
            );
        }
    }
    for group in &comp.groups {
        ids.extend(group.members.iter().copied());
    }
    let effects = comp
        .layers
        .iter()
        .flat_map(|layer| {
            let clips: &[Clip] = match &layer.kind {
                LayerKind::Sequence { clips } => clips,
                _ => &[],
            };
            layer
                .stored_effects()
                .chain(clips.iter().flat_map(|clip| clip.stored_effects()))
        })
        .chain(comp.groups.iter().flat_map(|group| &group.effects));
    for param in effects.flat_map(|fx| &fx.params) {
        if let EffectValue::Layer(Some(id)) | EffectValue::Clip(Some(id)) = &param.value {
            ids.insert(*id);
        }
    }
    ids
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
