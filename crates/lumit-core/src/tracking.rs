use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::edits::comp_settings::through_lock;
use crate::group::retime::GroupClocks;
use crate::model::{Composition, Document, Layer, LayerKind, Placement, Read};
use crate::ops::Op;
use crate::pixels::nearest_frame;
use crate::retime::Interpolation;
use crate::sequence::{active_clip, Clip, ClipSource};
use crate::time::{layer_time, CompTime};

pub mod surface;

use surface::Quad;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Tracking {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<TrackPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<Follow>,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackPoint {
    pub id: Uuid,
    pub name: String,
    pub colour: u8,
    pub half: f64,
    pub reach: f64,
    pub source: Uuid,
    pub fps: f64,
    pub frames: i64,
    #[serde(flatten)]
    pub path: Path,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    pub points: Vec<Uuid>,
    pub was: Vec<Mark>,
    #[serde(default = "on")]
    pub position: bool,
    pub rotation: bool,
    pub scale: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<[f64; 6]>,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub at: [f64; 2],
    pub turn: f64,
    pub size: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quad: Option<Quad>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub mark: Mark,
    pub score: f64,
    pub hidden: bool,
    pub stale: bool,
    pub key: bool,
}

type Row = (i64, f64, f64, f64, f64, f64, u8);

#[derive(Serialize, Deserialize)]
struct Rows {
    path: Vec<Row>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    corners: Vec<(i64, Quad)>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(from = "Rows", into = "Rows")]
pub struct Path(Arc<BTreeMap<i64, Seen>>);

const HIDDEN: u8 = 1;
const STALE: u8 = 2;
const KEY: u8 = 4;

impl From<Rows> for Path {
    fn from(rows: Rows) -> Self {
        let quads: BTreeMap<i64, Quad> = rows.corners.into_iter().collect();
        let seen = rows
            .path
            .into_iter()
            .map(|(n, x, y, turn, size, score, is)| {
                let seen = Seen {
                    mark: Mark {
                        at: [x, y],
                        turn,
                        size,
                        quad: quads.get(&n).copied(),
                    },
                    score,
                    hidden: is & HIDDEN != 0,
                    stale: is & STALE != 0,
                    key: is & KEY != 0,
                };
                (n, seen)
            });
        Path(Arc::new(seen.collect()))
    }
}

impl From<Path> for Rows {
    fn from(path: Path) -> Self {
        let row = |(&n, s): (&i64, &Seen)| {
            let is = [(s.hidden, HIDDEN), (s.stale, STALE), (s.key, KEY)];
            let is = is.iter().filter(|f| f.0).map(|f| f.1).sum();
            let Mark { at, turn, size, .. } = s.mark;
            (n, at[0], at[1], turn, size, s.score, is)
        };
        let quads = path.0.iter();
        let quads = quads.filter_map(|(&n, s)| s.mark.quad.map(|quad| (n, quad)));
        Rows {
            path: path.0.iter().map(row).collect(),
            corners: quads.collect(),
        }
    }
}

impl Mark {
    #[must_use]
    pub fn at(at: [f64; 2]) -> Self {
        Mark {
            at,
            turn: 0.0,
            size: 1.0,
            quad: None,
        }
    }

    #[must_use]
    pub fn shifted(self, by: [f64; 2]) -> Self {
        let moved = |p: [f64; 2]| [p[0] + by[0], p[1] + by[1]];
        Mark {
            at: moved(self.at),
            quad: self.quad.map(|quad| quad.map(moved)),
            ..self
        }
    }

    fn between(&self, next: &Mark, part: f64) -> Mark {
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Mark {
            at: [0, 1].map(|i| mix(self.at[i], next.at[i])),
            quad: self.quad.zip(next.quad).map(|(a, b)| {
                let corner = |c: usize| [0, 1].map(|i| mix(a[c][i], b[c][i]));
                [0, 1, 2, 3].map(corner)
            }),
            turn: mix(self.turn, next.turn),
            size: mix(self.size, next.size),
        }
    }
}

impl Seen {
    #[must_use]
    pub fn key(mark: Mark) -> Self {
        Seen {
            mark,
            score: 1.0,
            hidden: false,
            stale: false,
            key: true,
        }
    }

    fn rounded(mut self) -> Self {
        let to = |v: f64, n: f64| (v * n).round() / n;
        self.mark.at = self.mark.at.map(|v| to(v, 1e3));
        self.mark.quad = (self.mark.quad).map(|quad| quad.map(|p| p.map(|v| to(v, 1e3))));
        self.mark.turn = to(self.mark.turn, 1e4);
        self.mark.size = to(self.mark.size, 1e6);
        self.score = to(self.score, 1e3);
        self
    }
}

impl Path {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (i64, &Seen)> {
        self.0.iter().map(|(n, s)| (*n, s))
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = i64> + '_ {
        self.iter().filter(|(_, s)| s.key).map(|(n, _)| n)
    }

    #[must_use]
    pub fn get(&self, frame: i64) -> Option<&Seen> {
        self.0.get(&frame)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, frame: i64, seen: Seen) {
        Arc::make_mut(&mut self.0).insert(frame, seen.rounded());
    }

    pub fn shift(&mut self, by: [f64; 2]) {
        for seen in Arc::make_mut(&mut self.0).values_mut() {
            seen.mark = seen.mark.shifted(by);
        }
    }

    fn resampled(&self, frames: i64, step: f64, old: impl Fn(i64) -> Option<f64>) -> Path {
        let mut out = Path::default();
        let mut keys: BTreeMap<i64, (f64, i64)> = BTreeMap::new();
        for n in 0..frames {
            let Some(at) = old(n) else { continue };
            let near = at.round() as i64;
            let (Some(mark), Some(seen)) = (self.at(at), self.get(near)) else {
                continue;
            };
            let key = false;
            if self.len() > 1 {
                out.set(n, Seen { mark, key, ..*seen });
            }
            let reach = near - step.ceil() as i64..=near + step.ceil() as i64;
            for (k, _) in self.0.range(reach).filter(|(_, s)| s.key) {
                let away = (at - *k as f64).abs();
                let best = keys.entry(*k).or_insert((away, n));
                if away < best.0 {
                    *best = (away, n);
                }
            }
        }
        for (k, (_, n)) in keys {
            if let Some(seen) = self.get(k) {
                out.set(n, *seen);
            }
        }
        out
    }

    pub fn retain(&mut self, keep: impl Fn(i64) -> bool) {
        Arc::make_mut(&mut self.0).retain(|n, _| keep(*n));
    }

    #[must_use]
    pub fn nearest(&self, frame: i64) -> Option<&Seen> {
        let (before, after) = (
            self.0.range(..=frame).next_back(),
            self.0.range(frame..).next(),
        );
        match (before, after) {
            (Some(a), Some(b)) if b.0 - frame < frame - a.0 => Some(b.1),
            (a, b) => a.or(b).map(|s| s.1),
        }
    }

    #[must_use]
    pub fn at(&self, frame: f64) -> Option<Mark> {
        let low = frame.floor();
        let (a, b) = (self.nearest(low as i64)?, self.nearest(low as i64 + 1)?);
        Some(a.mark.between(&b.mark, frame - low))
    }

    pub fn place(&mut self, frame: i64, mark: Mark) {
        let tracked = self.len() > 1;
        if !tracked {
            self.retain(|n| n == frame);
        }
        self.set(frame, Seen::key(mark));
        self.follow_again(frame);
    }

    pub fn follow_again(&mut self, frame: i64) {
        let from = self.keys().rfind(|k| *k < frame);
        let to = self.keys().find(|k| *k > frame);
        let inside = |n: i64| from.is_none_or(|k| n > k) && to.is_none_or(|k| n < k);
        for (n, seen) in Arc::make_mut(&mut self.0) {
            seen.stale |= inside(*n) && !seen.key;
        }
    }

    pub fn stale(&mut self) {
        let seen = Arc::make_mut(&mut self.0).values_mut();
        seen.for_each(|s| s.stale |= !s.key);
    }

    pub fn unkey(&mut self, frame: i64) {
        if self.keys().count() < 2 {
            return;
        }
        if let Some(seen) = Arc::make_mut(&mut self.0).get_mut(&frame) {
            (seen.key, seen.stale) = (false, true);
        }
        self.follow_again(frame);
    }

    pub fn clear_after(&mut self, frame: i64) {
        if self.keys().all(|k| k > frame) {
            if let Some(mark) = self.nearest(frame).map(|s| s.mark) {
                self.set(frame, Seen::key(mark));
            }
        }
        self.retain(|n| n <= frame);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub from: i64,
    pub to: i64,
}

impl TrackPoint {
    #[must_use]
    pub fn due(&self, span: (i64, i64)) -> bool {
        (span.0..=span.1).any(|n| self.path.get(n).is_none_or(|s| s.stale))
    }

    #[must_use]
    pub fn ahead(&self, frame: i64, forwards: bool, span: (i64, i64)) -> Vec<Stretch> {
        let mut keys: Vec<i64> = self.path.keys().collect();
        if !forwards {
            keys.reverse();
        }
        let past = |k: i64, n: i64| if forwards { k > n } else { k < n };
        let followed = self.path.get(frame).is_some_and(|s| !s.stale);
        let behind = || keys.iter().rfind(|k| !past(**k, frame)).copied();
        let start = followed.then_some(frame).or_else(behind);
        let Some(mut from) = start.or(keys.first().copied()) else {
            return Vec::new();
        };
        let end = if forwards { span.1 } else { span.0 };
        let mut out = Vec::new();
        for to in keys.iter().copied().filter(|k| !past(*k, end)).chain([end]) {
            if past(to, from) {
                out.push(Stretch { from, to });
                from = to;
            }
        }
        out
    }

    #[must_use]
    pub fn all(&self, span: (i64, i64)) -> Vec<Stretch> {
        let keys: Vec<i64> = self.path.keys().collect();
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return Vec::new();
        };
        let between = keys.windows(2).map(|k| (k[0], k[1]));
        let again = !self.due(span);
        between
            .chain([(*last, span.1.max(*last)), (*first, span.0.min(*first))])
            .filter(|(from, to)| {
                let old = |n| self.path.get(n).is_none_or(|s| s.stale);
                from != to && (again || (*from.min(to)..=*from.max(to)).any(old))
            })
            .map(|(from, to)| Stretch { from, to })
            .collect()
    }

    #[must_use]
    pub fn gaps(&self) -> Vec<i64> {
        let mut out = Vec::new();
        let mut last = None;
        for (n, _) in self.path.iter().filter(|(_, s)| s.hidden) {
            if last != Some(n - 1) {
                out.push(n);
            }
            last = Some(n);
        }
        out
    }

    #[must_use]
    pub fn match_(&self) -> Option<f64> {
        let (mut sum, mut n) = (0.0, 0.0);
        for (_, seen) in self.path.iter() {
            if seen.stale {
                return None;
            }
            if !seen.hidden {
                (sum, n) = (sum + seen.score, n + 1.0);
            }
        }
        (n > 1.0).then(|| sum / n)
    }
}

fn shot(clip: &Clip) -> Option<Uuid> {
    match clip.source {
        ClipSource::Footage(id) | ClipSource::Comp(id) => Some(id),
        ClipSource::Solid(_) | ClipSource::Adjustment => None,
    }
}

fn clips(layer: &Layer) -> &[Clip] {
    match &layer.kind {
        LayerKind::Sequence { clips } if !layer.audio_only => clips,
        _ => &[],
    }
}

#[must_use]
pub fn source_at(layer: &Layer, t: f64) -> Option<Uuid> {
    match &layer.kind {
        LayerKind::Footage { item: id } | LayerKind::Precomp { comp: id } => Some(*id),
        LayerKind::Sequence { clips } if !layer.audio_only => {
            shot(active_clip(clips, layer_time(t, layer.start_offset.0))?)
        }
        _ => None,
    }
}

#[must_use]
pub fn source_of(layer: &Layer, point: &TrackPoint) -> Uuid {
    match layer.kind {
        LayerKind::Footage { item: id } | LayerKind::Precomp { comp: id } => id,
        _ => point.source,
    }
}

#[derive(Clone, Copy)]
pub struct Showing<'a> {
    comp: &'a Composition,
    layer: &'a Layer,
    clip: Option<&'a Clip>,
    fps: f64,
    pub live: bool,
    pub found: bool,
}

#[must_use]
pub fn showing<'a>(
    comp: &'a Composition,
    layer: &'a Layer,
    source: Uuid,
    fps: f64,
    t: f64,
) -> Showing<'a> {
    let source = Some(source);
    let lt = layer_time(t, layer.start_offset.0);
    let now = match &layer.kind {
        LayerKind::Sequence { clips } => active_clip(clips, lt).filter(|c| shot(c) == source),
        _ => None,
    };
    let away = |c: &&Clip| {
        let (from, to) = (c.place_start.to_f64(), c.place_end().to_f64());
        (from - lt).max(lt - to).max(0.0)
    };
    let ours = clips(layer).iter().filter(|c| shot(c) == source);
    let clip = now.or_else(|| ours.min_by(|a, b| away(a).total_cmp(&away(b))));
    let row = matches!(layer.kind, LayerKind::Sequence { .. });
    Showing {
        comp,
        layer,
        clip,
        fps,
        live: now.is_some() || !row,
        found: clip.is_some() || !row,
    }
}

impl Showing<'_> {
    #[must_use]
    pub fn frame(&self, t: f64) -> f64 {
        let lt = layer_time(t, self.layer.start_offset.0);
        let (shown, retimed, blend) = match self.clip {
            Some(c) => {
                let last = c.place_end().to_f64() - 1.0 / self.comp.frame_rate.fps();
                let held = lt.min(last).max(c.place_start.to_f64());
                (
                    c.held_source_time(held),
                    c.retime.is_some(),
                    &c.interpolation,
                )
            }
            None => {
                let l = self.layer;
                (l.source_time_at(lt), l.retime.is_some(), &l.interpolation)
            }
        };
        let nested = match self.clip {
            Some(c) => matches!(c.source, ClipSource::Comp(_)),
            None => matches!(self.layer.kind, LayerKind::Precomp { .. }),
        };
        let same_rate = (self.comp.frame_rate.fps() - self.fps).abs() < 1e-3 * self.fps;
        if nested || *blend != Interpolation::Nearest || (same_rate && !retimed) {
            let at = shown * self.fps;
            let whole = at.round();
            return if (at - whole).abs() < 1e-4 { whole } else { at };
        }
        nearest_frame(shown, self.fps)
    }

    #[must_use]
    pub fn placed(&self, t: f64, read: &Read<'_>) -> Option<Placement> {
        let clip = self.clip?;
        let own = &clip.placement.as_deref()?.transform;
        let mut on = self.layer.clone();
        on.start_offset = CompTime(on.start_offset.0.checked_add(clip.place_start).ok()?);
        let lt = layer_time(t, on.start_offset.0);
        let mut out = own.placement_at(lt, true, &|p| read(&on, p));
        let (x, y) = clip.sizing_factors();
        (out.scale.0, out.scale.1) = (out.scale.0 * x, out.scale.1 * y);
        Some(out)
    }
}

fn on_screen(comp: &Composition, layer: &Layer) -> (f64, f64) {
    let length = comp.duration.0.to_f64();
    let clocks = GroupClocks::new(comp);
    let (mut low, mut high) = (0.0, length);
    if !clocks.groups(layer.id).is_empty() {
        let at = |i: i32| clocks.comp_time(layer.id, length * f64::from(i) / 64.0);
        (low, high) = (0..=64).map(at).fold(NOWHERE, wider);
    }
    let (start, end) = (layer.in_point.0.to_f64(), layer.out_point.0.to_f64());
    if low.max(start) < high.min(end) {
        (low, high) = (low.max(start), high.min(end));
    } else {
        (low, high) = (start, end);
    }
    let offset = layer.start_offset.0.to_f64();
    (low - offset, high - offset)
}

const NOWHERE: (f64, f64) = (f64::MAX, f64::MIN);

fn wider((low, high): (f64, f64), v: f64) -> (f64, f64) {
    (low.min(v), high.max(v))
}

fn reach((from, to): (f64, f64), clip: &Clip) -> Option<(f64, f64)> {
    let from = from.max(clip.place_start.to_f64());
    let to = to.min(clip.place_end().to_f64());
    let steps = if clip.retime.is_some() { 256 } else { 1 };
    let at = |i: i32| clip.source_time(from + (to - from) * f64::from(i) / f64::from(steps));
    (from < to).then(|| (0..=steps).map(at).fold(NOWHERE, wider))
}

#[must_use]
pub fn span(comp: &Composition, layer: &Layer, point: &TrackPoint) -> (i64, i64) {
    let last = (point.frames - 1).max(0);
    let frames = |(low, high): (f64, f64), plain: bool| {
        let n = |s: f64| nearest_frame(s, point.fps) as i64;
        let from = n(low).clamp(0, last);
        (from, (n(high) - i64::from(plain)).clamp(from, last))
    };
    let shown = on_screen(comp, layer);
    if !matches!(layer.kind, LayerKind::Sequence { .. }) {
        let reach = layer.source_between(shown.0, shown.1);
        return frames(reach, layer.retime.is_none());
    }
    let source = source_of(layer, point);
    let ours = clips(layer).iter().filter(|c| shot(c) == Some(source));
    let reaches: Vec<(i64, i64)> = ours
        .filter_map(|c| Some(frames(reach(shown, c)?, c.retime.is_none())))
        .collect();
    let mut keys = point.path.keys();
    let first = keys.next().unwrap_or(0);
    let mut out = (first, keys.next_back().unwrap_or(first));
    loop {
        let touching = reaches
            .iter()
            .filter(|r| r.0 <= out.1 + 1 && r.1 + 1 >= out.0);
        let wider = touching.fold(out, |o, r| (o.0.min(r.0), o.1.max(r.1)));
        if wider == out {
            return out;
        }
        out = wider;
    }
}

impl Tracking {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.follows.is_none() && self.extra.is_empty()
    }

    #[must_use]
    pub fn point(&self, id: Uuid) -> Option<&TrackPoint> {
        self.points.iter().find(|p| p.id == id)
    }
}

fn on() -> bool {
    true
}

impl Follow {
    #[must_use]
    pub fn on(points: Vec<Uuid>, [position, rotation, scale]: [bool; 3]) -> Self {
        Follow {
            points,
            was: Vec::new(),
            position,
            rotation,
            scale,
            fit: None,
            extra: Default::default(),
        }
    }

    #[must_use]
    pub fn anchored(mut self, comp: &Composition, parent: &Layer, t: f64) -> Option<Self> {
        let chosen = |id: &Uuid| parent.tracking.point(*id);
        let source = source_of(parent, self.points.iter().find_map(chosen)?);
        let mut held = Vec::new();
        for id in &self.points {
            let point = chosen(id).filter(|p| source_of(parent, p) == source);
            let mark = point.and_then(|p| p.path.at(shows(comp, parent, p, t).frame(t)));
            held.extend(mark.map(|mark| (*id, mark)));
        }
        (self.points, self.was) = held.into_iter().unzip();
        (!self.was.is_empty()).then_some(self)
    }

    fn held<'a>(&self, parent: &'a Layer) -> Vec<(&'a TrackPoint, Mark)> {
        let both = self.points.iter().zip(&self.was);
        let held = both.filter_map(|(id, was)| Some((parent.tracking.point(*id)?, *was)));
        held.collect()
    }

    fn carried(&self, was: &[Mark], now: &[Mark]) -> Option<Placement> {
        let (anchor, position) = (centre(was)?, centre(now)?);
        let (turn, size) = match (was, now) {
            ([a], [b]) => (b.turn - a.turn, b.size / a.size),
            _ => {
                let (mut across, mut along, mut spread) = (0.0, 0.0, 0.0);
                for (a, b) in was.iter().zip(now) {
                    let (x, y) = (a.at[0] - anchor.0, a.at[1] - anchor.1);
                    let (u, v) = (b.at[0] - position.0, b.at[1] - position.1);
                    along += x * u + y * v;
                    across += x * v - y * u;
                    spread += x * x + y * y;
                }
                if spread < 1e-6 {
                    (0.0, 1.0)
                } else {
                    let turn = across.atan2(along).to_degrees();
                    (turn, along.hypot(across) / spread)
                }
            }
        };
        let turn = if self.rotation { turn } else { 0.0 };
        let size = if self.scale && size.is_finite() && size > 0.0 {
            size * 100.0
        } else {
            100.0
        };
        Some(Placement {
            position,
            anchor,
            scale: (size, size, size),
            rotation_deg: (0.0, 0.0, turn),
            warp: None,
        })
    }
}

#[must_use]
pub fn centre(marks: &[Mark]) -> Option<(f64, f64, f64)> {
    let n = marks.len() as f64;
    let sum = |i: usize| marks.iter().map(|m| m.at[i]).sum::<f64>() / n;
    (!marks.is_empty()).then(|| (sum(0), sum(1), 0.0))
}

#[must_use]
pub fn shows<'a>(
    comp: &'a Composition,
    layer: &'a Layer,
    point: &TrackPoint,
    t: f64,
) -> Showing<'a> {
    showing(comp, layer, source_of(layer, point), point.fps, t)
}

pub fn carriers(
    comp: &Composition,
    parent: &Layer,
    child: &Layer,
    t: f64,
    read: &Read<'_>,
) -> impl Iterator<Item = Placement> {
    let both = child.tracking.follows.as_ref().and_then(|follow| {
        let held = follow.held(parent);
        let shown = shows(comp, parent, held.first()?.0, t);
        if !shown.found {
            return None;
        }
        let now = |(p, _): &(&TrackPoint, Mark)| p.path.at(shows(comp, parent, p, t).frame(t));
        let now = held.iter().map(now).collect::<Option<Vec<_>>>()?;
        let was: Vec<Mark> = held.iter().map(|h| h.1).collect();
        let mut on = follow.carried(&was, &now)?;
        if !follow.position {
            on.position = crate::model::placement(child, t, read).position;
            on.anchor = on.position;
        }
        Some([shown.placed(t, read), Some(on)])
    });
    both.into_iter().flatten().flatten()
}

pub(crate) fn largest(parent: &Layer, child: &Layer) -> f64 {
    let Some(follow) = &child.tracking.follows else {
        return 1.0;
    };
    let held = follow.held(parent);
    let was: Vec<Mark> = held.iter().map(|h| h.1).collect();
    let fit = child.pin_fit();
    let pinned = held.first().and_then(|h| surface::largest(fit?, h.0));
    let paths = held.first().filter(|_| follow.scale);
    let scale = |(n, _)| {
        let now = held.iter().map(|(p, _)| p.path.at(n as f64));
        let now = now.collect::<Option<Vec<_>>>();
        let on = now.and_then(|now| follow.carried(&was, &now));
        on.map_or(1.0, |p| p.scale.0 / 100.0)
    };
    let most = paths.into_iter().flat_map(|h| h.0.path.iter());
    let most = pinned.unwrap_or_else(|| most.map(scale).fold(1.0, f64::max));
    let placed = clips(parent).iter().filter_map(|c| {
        let (x, y) = c.sizing_factors();
        let own = crate::shown_size::most_of(&c.placement.as_deref()?.transform);
        Some(own * x.max(y))
    });
    most * placed.fold(1.0, f64::max)
}

pub(crate) fn nested(
    comp: &Composition,
    row: &Layer,
    (inner, fps, frames): (Uuid, f64, i64),
    lead: f64,
) -> Vec<TrackPoint> {
    let mut bare = row.clone();
    bare.retime = None;
    let began = bare.start_offset.0.to_f64() - lead;
    let moved = |point: &TrackPoint| {
        let mut point = point.clone();
        let step = (point.fps / fps).max(1.0);
        let old = |n: i64| {
            let t = began + n as f64 / fps;
            let shown = shows(comp, &bare, &point, t);
            shown.live.then(|| shown.frame(t))
        };
        point.path = point.path.resampled(frames, step, old);
        (point.source, point.fps, point.frames) = (inner, fps, frames);
        point
    };
    row.tracking.points.iter().map(moved).collect()
}

#[must_use]
pub fn rate_ops(doc: &Document, rates: &[(Uuid, f64)]) -> Vec<Op> {
    let mut ops = Vec::new();
    for comp in doc.comps() {
        for layer in &comp.layers {
            let mut tracking = layer.tracking.clone();
            for point in &mut tracking.points {
                let source = source_of(layer, point);
                let new = rates.iter().find(|(id, _)| *id == source);
                point.fps = new.map_or(point.fps, |r| r.1);
            }
            if tracking != layer.tracking {
                ops.extend(set_through_lock(comp.id, layer, tracking));
            }
        }
    }
    ops
}

#[must_use]
pub fn set_through_lock(comp: Uuid, layer: &Layer, tracking: Tracking) -> Vec<Op> {
    let set = Op::SetLayerTracking {
        comp,
        layer: layer.id,
        tracking: Box::new(tracking),
    };
    through_lock(comp, layer, vec![set])
}

#[must_use]
pub fn links<'a>(comp: &'a Composition, layer: &'a Layer) -> Vec<(&'a Layer, &'a Layer)> {
    let mut child = layer;
    let mut out = Vec::new();
    for id in crate::model::layer_parent_chain(comp, layer.id) {
        let Some(parent) = comp.layers.iter().find(|l| l.id == id) else {
            break;
        };
        out.push((parent, child));
        child = parent;
    }
    out
}

pub(crate) fn feed(comp: &Composition, layer: &Layer, h: &mut blake3::Hasher) {
    for (parent, child) in links(comp, layer) {
        if let Some(follow) = &child.tracking.follows {
            crate::feed_json::feed_json(h, follow);
            let points: Vec<_> = follow.held(parent).into_iter().map(|h| h.0).collect();
            crate::feed_json::feed_json(h, &points);
            crate::feed_json::feed_json(h, &parent.retime);
            crate::feed_json::feed_json(h, &parent.interpolation);
            crate::feed_json::feed_json(h, &clips(parent));
            if child.pin_fit().is_some() && parent.is_3d() {
                feed_cameras(comp, h);
            }
        }
    }
}

fn feed_cameras(comp: &Composition, h: &mut blake3::Hasher) {
    crate::feed_json::feed_json(h, &(comp.width, comp.height));
    let eyes = comp.layers.iter();
    for eye in eyes.filter(|l| matches!(l.kind, LayerKind::Camera { .. })) {
        crate::feed_json::feed_json(h, eye);
        for id in crate::model::layer_parent_chain(comp, eye.id) {
            crate::feed_json::feed_json(h, &comp.layers.iter().find(|l| l.id == id));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
