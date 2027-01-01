use std::borrow::Cow;
use std::collections::HashMap;

use uuid::Uuid;

use super::{order::GroupOrder, LayerGroup};
use crate::anim::{Animation, Property};
use crate::model::{Composition, Layer};
use crate::time::{on_grid, CompTime, Rational};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    pub time: f64,
    pub on: Option<On>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct On {
    layer: Uuid,
    depth: usize,
    pub frame: f64,
    pub tag: f64,
}

impl Moment {
    #[must_use]
    pub const fn plain(time: f64) -> Self {
        Self { time, on: None }
    }

    #[must_use]
    pub fn beside(&self, t: f64) -> f64 {
        self.on.map_or(self.time, |on| t + (self.time - on.frame))
    }
}

#[derive(Default)]
pub struct GroupClocks<'a> {
    layers: HashMap<Uuid, Vec<&'a LayerGroup>>,
}

impl<'a> GroupClocks<'a> {
    pub fn new(comp: &'a Composition) -> Self {
        let retimed: HashMap<_, _> = comp
            .groups
            .iter()
            .filter(|group| active(group))
            .map(|group| (group.id, group))
            .collect();
        let mut clocks = Self::default();
        if retimed.is_empty() {
            return clocks;
        }
        for span in GroupOrder::spans(comp).unwrap_or_default() {
            if let Some(&group) = retimed.get(&span.id) {
                for layer in comp.layers.get(span.start..span.end).unwrap_or_default() {
                    clocks.layers.entry(layer.id).or_default().push(group);
                }
            }
        }
        clocks
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn groups(&self, layer: Uuid) -> &[&'a LayerGroup] {
        self.layers.get(&layer).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn groups_beyond(&self, reader: Option<Uuid>, layer: Uuid) -> Vec<&'a LayerGroup> {
        let read = reader.map_or(&[][..], |reader| self.groups(reader));
        let own = self.groups(layer).iter().copied();
        own.filter(|group| !read.iter().any(|r| r.id == group.id))
            .collect()
    }

    pub fn comp_time(&self, layer: Uuid, time: f64) -> f64 {
        through(self.groups(layer), time)
    }

    pub fn comp_time_from(&self, reader: Option<Uuid>, layer: Uuid, time: f64) -> f64 {
        let on = reader.and_then(|reader| self.on(reader, time));
        self.comp_time_at(layer, &Moment { time, on })
    }

    pub fn local_time(&self, layer: &Layer, time: f64) -> f64 {
        crate::time::layer_time(self.comp_time(layer.id, time), layer.start_offset.0)
    }

    pub fn local_step(&self, layer: &Layer, time: f64, frames: i32, dt: f64) -> f64 {
        let own = self.comp_time(layer.id, time) + f64::from(frames) * dt;
        crate::time::layer_time(own, layer.start_offset.0)
    }

    pub fn filed_at(&self, layer: Uuid, frame: f64, offset: i32) -> f64 {
        self.on(layer, frame).map_or(0.0, |on| on.tag) + f64::from(offset)
    }

    pub fn in_span(&self, layer: &Layer, time: f64) -> bool {
        self.in_span_at(layer, &Moment::plain(time))
    }

    fn taken_off(&self, on: Option<On>) -> &[&'a LayerGroup] {
        on.and_then(|on| self.groups(on.layer).get(..on.depth))
            .unwrap_or_default()
    }

    pub fn comp_time_at(&self, layer: Uuid, at: &Moment) -> f64 {
        let off = self.taken_off(at.on);
        self.groups(layer)
            .iter()
            .filter(|group| !off.iter().any(|o| o.id == group.id))
            .filter_map(|group| group.retime.as_ref())
            .fold(at.time, |time, curve| on_grid(curve.value_at(time)))
    }

    pub fn local_time_at(&self, layer: &Layer, at: &Moment) -> f64 {
        crate::time::layer_time(self.comp_time_at(layer.id, at), layer.start_offset.0)
    }

    pub fn in_span_at(&self, layer: &Layer, at: &Moment) -> bool {
        let time = self.comp_time_at(layer.id, at);
        layer.occupies_time(time)
    }

    pub fn on(&self, layer: Uuid, frame: f64) -> Option<On> {
        self.outermost(layer, self.groups(layer).len(), frame)
    }

    pub fn on_shared(&self, a: Uuid, b: Uuid, frame: f64) -> Option<On> {
        let both = self.groups(a).iter().zip(self.groups(b));
        let depth = both.take_while(|(a, b)| a.id == b.id).count();
        self.outermost(a, depth, frame)
    }

    fn outermost(&self, layer: Uuid, depth: usize, frame: f64) -> Option<On> {
        let groups = self.groups(layer).get(..depth)?;
        let id = groups.last()?.id;
        Some(On {
            layer,
            depth,
            frame: through(groups, frame),
            tag: (1.0 + (id.as_u128() & 0xffff) as f64) * f64::from(1 << 20),
        })
    }

    #[must_use]
    pub fn on_clock<'c>(&self, comp: &'c Composition, on: Option<On>) -> Cow<'c, Composition> {
        let off = self.taken_off(on);
        if off.is_empty() {
            return Cow::Borrowed(comp);
        }
        let mut comp = comp.clone();
        for group in &mut comp.groups {
            if off.iter().any(|o| o.id == group.id) {
                group.retime = None;
            }
        }
        for marker in &mut comp.markers {
            let own = through(off, marker.time.0.to_f64());
            if let Ok(own) = Rational::from_f64_on_grid(own, Rational::FLICK_DEN) {
                marker.time.0 = own;
            }
        }
        comp.markers.sort_by_key(|marker| marker.time.0);
        Cow::Owned(comp)
    }

    #[must_use]
    pub fn seen_then<'c>(
        &self,
        comp: &'c Composition,
        at: &Moment,
        t: f64,
    ) -> (Cow<'c, Composition>, f64) {
        let (off, beside) = (self.taken_off(at.on), at.beside(t));
        if off.is_empty() {
            return (Cow::Borrowed(comp), beside);
        }
        let seen = still_with(comp, beside, |layer| {
            let held = self.groups(layer);
            let along = |o: &&LayerGroup| held.iter().any(|group| group.id == o.id);
            if off.iter().all(along) {
                self.comp_time_at(layer, at)
            } else {
                self.comp_time(layer, beside)
            }
        });
        (Cow::Owned(seen), beside)
    }
}

pub(crate) fn feed_beyond(comp: &Composition, reader: Uuid, layer: Uuid, h: &mut blake3::Hasher) {
    let clocks = GroupClocks::new(comp);
    if clocks.is_empty() {
        return;
    }
    for id in std::iter::once(layer).chain(crate::model::layer_parent_chain(comp, layer)) {
        for group in clocks.groups_beyond(Some(reader), id) {
            crate::feed_json::feed_json(h, &(id, &group.retime));
        }
    }
}

#[must_use]
pub fn on_own_clock(comp: &Composition, layer: Uuid) -> Cow<'_, Composition> {
    let clocks = GroupClocks::new(comp);
    clocks.on_clock(comp, clocks.on(layer, 0.0))
}

#[must_use]
pub fn stilled(comp: &Composition, t: f64) -> Cow<'_, Composition> {
    let clocks = GroupClocks::new(comp);
    if clocks.is_empty() {
        return Cow::Borrowed(comp);
    }
    Cow::Owned(still_with(comp, t, |layer| clocks.comp_time(layer, t)))
}

fn still_with(comp: &Composition, t: f64, own_time: impl Fn(Uuid) -> f64) -> Composition {
    let grid = |s: f64| Rational::from_f64_on_grid(s, Rational::FLICK_DEN).ok();
    let mut still = comp.clone();
    for (layer, own) in still.layers.iter_mut().zip(&comp.layers) {
        let time = own_time(own.id);
        let shown = own.occupies_time(time);
        let by = t - time;
        let moved = |at: Rational| grid(by).and_then(|by| at.checked_add(by).ok());
        let (Some(start), Some(from), Some(to)) = (
            moved(own.start_offset.0),
            moved(own.in_point.0),
            moved(own.out_point.0),
        ) else {
            continue;
        };
        (layer.start_offset.0, layer.in_point.0, layer.out_point.0) = (start, from, to);
        if (from.to_f64() <= t && t < to.to_f64()) != shown {
            let (from, to) = if shown { (-1.0, 1.0) } else { (1.0, 2.0) };
            if let (Some(from), Some(to)) = (grid(t + from), grid(t + to)) {
                (layer.in_point.0, layer.out_point.0) = (from, to);
            }
        }
    }
    still.groups.iter_mut().for_each(|g| g.retime = None);
    still
}

#[must_use]
pub fn moment_shown(
    comp: &Composition,
    clocks: &GroupClocks,
    layer: Uuid,
    frame: i64,
) -> Option<CompTime> {
    let rate = comp.frame_rate;
    let t = rate.time_of_frame(frame).ok()?;
    if clocks.groups(layer).is_empty() {
        return Some(t);
    }
    on_frame_grid(rate, clocks.comp_time(layer, t.0.to_f64()))
}

pub(crate) fn on_frame_grid(rate: crate::time::FrameRate, shown: f64) -> Option<CompTime> {
    let shown = CompTime(Rational::from_f64_on_grid(shown, Rational::FLICK_DEN).ok()?);
    let whole = rate.time_of_frame(rate.nearest_frame_at(shown)).ok()?;
    let off = (whole.0.to_f64() - shown.0.to_f64()).abs();
    Some(if off < 1e-6 { whole } else { shown })
}

#[must_use]
pub fn shown_frame(comp: &Composition, layer: Uuid, frame: i64) -> i64 {
    moment_shown(comp, &GroupClocks::new(comp), layer, frame)
        .map_or(frame, |t| comp.frame_rate.frame_at(t))
}

#[must_use]
pub fn shown_at(comp: &Composition, layer: &Layer, t: f64) -> f64 {
    GroupClocks::new(comp).local_time(layer, t)
}

pub(crate) fn through(groups: &[&LayerGroup], time: f64) -> f64 {
    groups
        .iter()
        .filter_map(|group| group.retime.as_ref())
        .fold(time, |time, curve| on_grid(curve.value_at(time)))
}

#[must_use]
pub fn arrival_time(comp: &Composition, index: usize, time: CompTime) -> CompTime {
    let Some(layer) = comp
        .layers
        .first()
        .filter(|_| comp.groups.iter().any(active))
    else {
        return time;
    };
    let (mut joined, mut layer) = (comp.clone(), layer.clone());
    layer.id = Uuid::now_v7();
    if crate::ops::groups::add_layer(&mut joined, index, &layer).is_err() {
        return time;
    }
    let clocks = GroupClocks::new(&joined);
    if clocks.groups(layer.id).is_empty() {
        return time;
    }
    let own = clocks.comp_time(layer.id, time.0.to_f64());
    Rational::from_f64_on_grid(own, Rational::FLICK_DEN).map_or(time, CompTime)
}

pub fn active(group: &LayerGroup) -> bool {
    group
        .retime
        .as_ref()
        .is_some_and(|curve| !Layer::is_identity_retime(curve))
}

pub(crate) fn valid(curve: &Property) -> bool {
    valid_animation(&curve.animation)
}

fn valid_animation(animation: &Animation) -> bool {
    match animation {
        Animation::Layered(stack) => {
            valid_animation(&stack.base)
                && stack.lanes.iter().all(|lane| {
                    valid_animation(&lane.value.animation)
                        && valid_animation(&lane.weight.animation)
                })
        }
        Animation::Static(value) => value.is_finite(),
        Animation::Keyframed(keys) => {
            !keys.is_empty()
                && keys.iter().all(|key| key.value.is_finite())
                && keys.windows(2).all(|pair| pair[0].time < pair[1].time)
        }
        Animation::Expression(_) => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_sped_up_layer_group_or_clip_shows_whole_frames() {
        let at = |frame| Rational::new(frame, 30).unwrap();
        let mut twice = Layer::identity_retime(at(0), at(300));
        if let Animation::Keyframed(keys) = &mut twice.animation {
            keys[1].value = 20.0;
        }
        let group: LayerGroup = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "name": "", "members": [], "retime": twice,
        }))
        .unwrap();
        let kind = crate::model::LayerKind::Null;
        let mut layer = crate::edits::base_layer(String::new(), kind, at(300), Default::default());
        let source = crate::sequence::ClipSource::Footage(Uuid::nil());
        let mut clip = crate::sequence::Clip::new(source, at(0), at(600), at(0), at(300));
        clip.retime = Some(twice.clone());
        layer.retime = Some(twice);
        for frame in 0..300 {
            let (t, shown) = (at(frame).to_f64(), at(frame * 2).to_f64());
            assert_eq!(through(&[&group], t), shown);
            assert_eq!(layer.source_time_at(t), shown);
            assert_eq!(clip.source_time(t), shown);
        }
    }
}
