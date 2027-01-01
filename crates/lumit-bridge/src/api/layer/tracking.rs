use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::camera::Place;
use lumit_core::group::retime::{stilled, GroupClocks};
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::ops::{apply, Op};
use lumit_core::tracking::surface::{half, over, Picture};
use lumit_core::tracking::{
    centre, set_through_lock, showing, shows, source_at, source_of, span, Follow, Mark, Seen,
    Showing, Stretch, TrackPoint, Tracking,
};
use lumit_render::build::attach::{attach_ops, follow_from, pin_ops, pinned, ride, without_points};
use lumit_render::track::points::{follow_points, is_running, length, live, Ask, Found, Live};
use lumit_render::track::{Progress, Requested};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use super::LayerReference;
use crate::api::track::{failure_of, BridgeTrackFailure};
use crate::api::BridgeError;

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTrackedPoint {
    pub id: Uuid,
    pub name: String,
    pub colour: u8,
    pub surface: bool,
    pub half: f64,
    pub reach: f64,
    pub tracked: bool,
    pub due: bool,
    pub gaps: u32,
    pub matched: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeFollow {
    pub points: Vec<Uuid>,
    pub names: Vec<String>,
    pub pinned: bool,
    pub position: bool,
    pub rotation: bool,
    pub scale: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTrackMark {
    pub id: Uuid,
    pub x: f64,
    pub y: f64,
    pub turn: f64,
    pub size: f64,
    pub followed: bool,
    pub hidden: bool,
    pub stale: bool,
    pub key: bool,
    pub before: bool,
    pub after: bool,
    pub corners: Vec<(f64, f64)>,
    pub trail: Vec<BridgeTrailDot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTrackPicture {
    pub width: u32,
    pub height: u32,
    pub place: Option<[f64; 6]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTrailDot {
    pub x: f64,
    pub y: f64,
    pub away: f64,
    pub hidden: bool,
    pub stale: bool,
    pub key: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgePointMove {
    pub id: Uuid,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTrackLane {
    pub id: Uuid,
    pub first: i64,
    pub frames: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeCarried {
    pub rows: Vec<f64>,
    pub whole: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgePinned {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub fill: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeAttach {
    pub layer: Uuid,
    pub picture: Option<BridgePinned>,
    pub position: bool,
    pub rotation: bool,
    pub scale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeTrackStart {
    Started,
    Nothing,
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeTrackWay {
    Both,
    Forwards,
    Backwards,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BridgePointRun {
    pub running: bool,
    pub done: u32,
    pub total: u32,
    pub frame: i64,
    pub failure: Option<BridgeTrackFailure>,
}

const TRAIL: i64 = 40;
const KEY: u8 = 128;
const STALE: u8 = 1;
const HIDDEN: u8 = 2;
const SEEN: u8 = 3;

pub(super) fn points(comp: &Composition, layer: &Layer) -> Vec<BridgeTrackedPoint> {
    let read = |p: &TrackPoint| BridgeTrackedPoint {
        id: p.id,
        name: p.name.clone(),
        colour: p.colour,
        surface: p.is_surface(),
        half: p.half,
        reach: p.reach,
        tracked: p.path.len() > 1,
        due: p.due(span(comp, layer, p)),
        gaps: u32::try_from(p.gaps().len()).unwrap_or(u32::MAX),
        matched: p.match_(),
    };
    layer.tracking.points.iter().map(read).collect()
}

pub(super) fn follow(comp: &Composition, layer: &Layer) -> Option<BridgeFollow> {
    let (follow, parent) = (layer.tracking.follows.as_ref()?, comp.parent_of(layer)?);
    let on = follow.points.iter();
    let names = on.filter_map(|id| parent.tracking.point(*id).map(|p| p.name.clone()));
    let names: Vec<String> = names.collect();
    (!names.is_empty()).then(|| BridgeFollow {
        points: follow.points.clone(),
        names,
        pinned: layer.pin_fit().is_some(),
        position: follow.position,
        rotation: follow.rotation,
        scale: follow.scale,
    })
}

impl LayerReference {
    #[frb(sync)]
    pub fn add_track_point(
        &self,
        frame: i64,
        name: String,
        colour: u8,
        at: (f64, f64),
        half: f64,
        reach: f64,
    ) -> Result<Uuid, BridgeError> {
        self.add_tracked(frame, (name, colour), Mark::at([at.0, at.1]), (half, reach))
    }

    #[frb(sync)]
    pub fn add_track_surface(
        &self,
        frame: i64,
        name: String,
        colour: u8,
        corners: Vec<(f64, f64)>,
        reach: f64,
    ) -> Result<Uuid, BridgeError> {
        let quad = quad_of(&corners).ok_or(BridgeError::InvalidItem)?;
        let half = half(&quad);
        let mark = Mark::on(quad, half, 0.0);
        self.add_tracked(frame, (name, colour), mark, (half, reach))
    }

    #[frb(sync)]
    pub fn move_track_surface(
        &self,
        frame: i64,
        id: Uuid,
        corners: Vec<(f64, f64)>,
    ) -> Result<(), BridgeError> {
        let quad = quad_of(&corners).ok_or(BridgeError::InvalidItem)?;
        self.edit_at(frame, |point, now| {
            if point.id == id {
                let last = point.path.at(now as f64).map_or(0.0, |m| m.turn);
                point.path.place(now, Mark::on(quad, point.half, last));
            }
        })
    }

    #[frb(ignore)]
    fn add_tracked(
        &self,
        frame: i64,
        (name, colour): (String, u8),
        mark: Mark,
        (half, reach): (f64, f64),
    ) -> Result<Uuid, BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let t = self.shown_at(&comp, &item, frame)?;
        let source = source_at(&item, t).ok_or(BridgeError::NotFootage)?;
        let (fps, frames) = self.rate_of(source)?;
        let now = showing(&comp, &item, source, fps, t).frame(t).round() as i64;
        let mut point = TrackPoint {
            id: Uuid::now_v7(),
            name,
            colour,
            half,
            reach,
            source,
            fps,
            frames,
            path: Default::default(),
            extra: Default::default(),
        };
        point.path.place(now, mark);
        let id = point.id;
        self.edit_points(|points| points.push(point))?;
        Ok(id)
    }

    #[frb(sync)]
    pub fn move_track_points(
        &self,
        frame: i64,
        moves: Vec<BridgePointMove>,
    ) -> Result<(), BridgeError> {
        self.edit_at(frame, |point, now| {
            let Some(to) = moves.iter().find(|m| m.id == point.id) else {
                return;
            };
            let was = point.path.at(now as f64).unwrap_or(Mark::at([0.0; 2]));
            let by = [to.x - was.at[0], to.y - was.at[1]];
            point.path.place(now, was.shifted(by));
        })
    }

    #[frb(sync)]
    pub fn set_track_box(&self, id: Uuid, half: f64, reach: f64) -> Result<(), BridgeError> {
        self.edit_points(|points| {
            for point in points.iter_mut().filter(|p| p.id == id) {
                if point.half != half {
                    point.path.stale();
                }
                (point.half, point.reach) = (half, reach);
            }
        })
    }

    #[frb(sync)]
    pub fn set_track_reach(&self, ids: Vec<Uuid>, reach: f64) -> Result<(), BridgeError> {
        self.edit_points(|points| {
            let chosen = points.iter_mut().filter(|p| ids.contains(&p.id));
            chosen.for_each(|p| p.reach = reach);
        })
    }

    #[frb(sync)]
    pub fn rename_track_point(&self, id: Uuid, name: String) -> Result<(), BridgeError> {
        self.edit_points(|points| {
            let named = points.iter_mut().filter(|p| p.id == id);
            named.for_each(|p| p.name.clone_from(&name));
        })
    }

    #[frb(sync)]
    pub fn remove_track_keys(&self, frame: i64, ids: Vec<Uuid>) -> Result<(), BridgeError> {
        self.edit_at(frame, |point, now| {
            if ids.contains(&point.id) {
                point.path.unkey(now);
            }
        })
    }

    #[frb(sync)]
    pub fn clear_tracks_after(&self, frame: i64, ids: Vec<Uuid>) -> Result<(), BridgeError> {
        self.edit_at(frame, |point, now| {
            if ids.contains(&point.id) {
                point.path.clear_after(now);
            }
        })
    }

    #[frb(sync)]
    pub fn delete_track_points(&self, frame: i64, ids: Vec<Uuid>) -> Result<(), BridgeError> {
        let (doc, t) = (self.document()?, self.seconds_at(frame)?);
        let ops = without_points(&doc, (self.comp_id, self.layer_id), &ids, t);
        self.commit(Op::Batch { ops })
    }

    #[frb(sync)]
    pub fn track_marks(
        &self,
        frame: i64,
        trails: Vec<Uuid>,
    ) -> Result<Vec<BridgeTrackMark>, BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let t = self.shown_at(&comp, &item, frame)?;
        let points = self.with_live(&item.tracking.points);
        let mut out = Vec::with_capacity(points.len());
        for point in &points {
            let shown = shows(&comp, &item, point, t);
            let (at, ends) = (shown.frame(t), span(&comp, &item, point));
            let (now, on) = (at.round() as i64, runs_on(&comp, shown, t));
            let Some(mark) = point.path.at(at).filter(|_| shown.live) else {
                continue;
            };
            let seen = point.path.get(now);
            let is = |flag: fn(&Seen) -> bool| seen.is_some_and(flag);
            let near = (now - TRAIL)..=(now + TRAIL);
            let trail = trails.contains(&point.id);
            let trail = trail.then(|| point.path.iter().filter(|(n, _)| near.contains(n)));
            let dot = |(n, s): (i64, &Seen)| BridgeTrailDot {
                x: s.mark.at[0],
                y: s.mark.at[1],
                away: (n - now).unsigned_abs() as f64 / TRAIL as f64,
                hidden: s.hidden,
                stale: s.stale,
                key: s.key,
            };
            out.push(BridgeTrackMark {
                id: point.id,
                x: mark.at[0],
                y: mark.at[1],
                turn: mark.turn,
                size: mark.size,
                followed: seen.is_some(),
                hidden: is(|s| s.hidden),
                stale: is(|s| s.stale),
                key: is(|s| s.key),
                before: !point.ahead(now, !on, ends).is_empty(),
                after: !point.ahead(now, on, ends).is_empty(),
                corners: mark.quad.iter().flatten().map(|c| (c[0], c[1])).collect(),
                trail: trail.into_iter().flatten().map(dot).collect(),
            });
        }
        Ok(out)
    }

    #[frb(sync)]
    pub fn track_picture(&self, frame: i64) -> Result<Option<BridgeTrackPicture>, BridgeError> {
        let (doc, t) = (self.document()?, self.seconds_at(frame)?);
        let comp = self.composition()?;
        let comp = stilled(&comp, t);
        let item = comp.layers.iter().find(|l| l.id == self.layer_id);
        let item = item.ok_or(BridgeError::InvalidLayer)?;
        let Some(source) = source_at(item, t) else {
            return Ok(None);
        };
        let (fps, _, (width, height)) = crate::api::roto::media_rate((self.project_id, source))?;
        let context = lumit_core::model::comp_context(&doc, &comp, t);
        let read = lumit_core::model::context_reader(&context, t);
        let placed = showing(&comp, item, source, fps, t).placed(t, &read);
        let place = placed.map(|own| flat(&own.place()));
        Ok(Some(BridgeTrackPicture {
            width,
            height,
            place,
        }))
    }

    #[frb(sync)]
    pub fn carried_by_points(&self, frame: i64) -> Result<Option<BridgeCarried>, BridgeError> {
        let (doc, t) = (self.document()?, self.seconds_at(frame)?);
        let on = (self.comp_id, self.layer_id);
        if let Some(rows) = pinned(&doc, on, t) {
            let rows = rows.to_vec();
            return Ok(Some(BridgeCarried { rows, whole: true }));
        }
        let place = ride(&doc, on, t).and_then(|r| r.place);
        Ok(place.map(|place| {
            let [a, b, c, d, x, y] = flat(&place);
            BridgeCarried {
                rows: vec![a, c, x, b, d, y, 0.0, 0.0, 1.0],
                whole: false,
            }
        }))
    }

    #[frb(sync)]
    pub fn pin_to_surface(
        &self,
        tracked: Uuid,
        surface: Uuid,
        picture: BridgePinned,
        frame: i64,
    ) -> Result<(), BridgeError> {
        let (doc, t) = (self.document()?, self.seconds_at(frame)?);
        let (to, on) = ((self.comp_id, self.layer_id), (tracked, surface));
        let ops = pin_ops(&doc, to, on, picture.into(), t).ok_or(BridgeError::InvalidLayer)?;
        self.commit(Op::Batch { ops })
    }

    #[frb(sync)]
    pub fn track_lanes(&self) -> Result<Vec<BridgeTrackLane>, BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let rate = comp.frame_rate;
        let (first, last) = (rate.frame_at(item.in_point), rate.frame_at(item.out_point));
        let clocks = GroupClocks::new(&comp);
        let frame_at = |point: &TrackPoint, n: i64| {
            let t = clocks.comp_time(item.id, n as f64 / rate.fps());
            let shown = shows(&comp, &item, point, t);
            shown.live.then(|| shown.frame(t).round() as i64)
        };
        let lane = |point: &TrackPoint| {
            let code = |n: Option<i64>| {
                let Some(seen) = n.and_then(|n| point.path.get(n)) else {
                    return 0;
                };
                let score = (seen.score.clamp(0.0, 1.0) * 100.0).round() as u8;
                let is = match (seen.stale, seen.hidden) {
                    (true, _) => STALE,
                    (_, true) => HIDDEN,
                    _ => SEEN + score,
                };
                is | if seen.key { KEY } else { 0 }
            };
            BridgeTrackLane {
                id: point.id,
                first,
                frames: (first..last).map(|n| code(frame_at(point, n))).collect(),
            }
        };
        Ok(self
            .with_live(&item.tracking.points)
            .iter()
            .map(lane)
            .collect())
    }

    pub fn track_points(
        &self,
        frame: i64,
        ids: Vec<Uuid>,
        way: BridgeTrackWay,
        attach: Option<BridgeAttach>,
    ) -> Result<BridgeTrackStart, BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let t = self.shown_at(&comp, &item, frame)?;
        let step = match way {
            BridgeTrackWay::Next => Some(frame + 1),
            BridgeTrackWay::Previous => Some(frame - 1),
            _ => None,
        };
        let beside = step.map(|n| self.shown_at(&comp, &item, n)).transpose()?;
        let mut shots: Vec<(Uuid, Vec<Ask>)> = Vec::new();
        let mut rates = HashMap::new();
        for point in item.tracking.points.iter().filter(|p| ids.contains(&p.id)) {
            let source = source_of(&item, point);
            if !shows(&comp, &item, point, t).found {
                continue;
            }
            let (fps, frames) = self.rate_of(source)?;
            let file = crate::api::track::media_source(self, source).ok();
            let frames = file.and_then(|f| length(&f.0)).unwrap_or(frames);
            let point = &TrackPoint {
                source,
                fps,
                frames,
                ..point.clone()
            };
            let (shown, ends) = (shows(&comp, &item, point, t), span(&comp, &item, point));
            let (now, on) = (shown.frame(t).round() as i64, runs_on(&comp, shown, t));
            let stretches = match (way, beside) {
                (BridgeTrackWay::Both, _) => point.all(ends),
                (BridgeTrackWay::Forwards, _) => point.ahead(now, on, ends),
                (BridgeTrackWay::Backwards, _) => point.ahead(now, !on, ends),
                (_, Some(beside)) => {
                    let to = shows(&comp, &item, point, beside).frame(beside).round() as i64;
                    let open = to != now && point.path.get(to).is_none_or(|s| !s.key);
                    let near = (ends.0..=ends.1).contains(&to);
                    let step = Stretch { from: now, to };
                    (open && near).then_some(step).into_iter().collect()
                }
                _ => Vec::new(),
            };
            if stretches.is_empty() {
                continue;
            }
            rates.insert(point.id, (source, fps, frames));
            let ask = Ask {
                id: point.id,
                half: point.half,
                reach: point.reach,
                path: point.path.clone(),
                stretches,
            };
            match shots.iter_mut().find(|(id, _)| *id == source) {
                Some((_, asked)) => asked.push(ask),
                None => shots.push((source, vec![ask])),
            }
        }
        if shots.is_empty() {
            return Ok(BridgeTrackStart::Nothing);
        }
        let doc = self.document()?;
        let mut asked = Vec::with_capacity(shots.len());
        for (source, points) in shots {
            let open = if doc.comp(source).is_some() {
                lumit_render::track::comp_frames(&doc, source)
            } else {
                let (path, _) = crate::api::track::media_source(self, source)?;
                lumit_render::track::file_frames(path)
            };
            asked.push((open, points));
        }
        let layer = self.clone();
        let keep = move |found: Found, stopped: bool| {
            let attach = attach.filter(|_| !stopped);
            let _ = layer.keep_tracked(&found, &ids, attach, &rates, frame);
        };
        match follow_points(self.layer_id, asked, keep) {
            Requested::Started => Ok(BridgeTrackStart::Started),
            _ => Ok(BridgeTrackStart::Busy),
        }
    }

    #[frb(sync)]
    pub fn stop_tracking(&self) {
        lumit_render::track::cancel(self.layer_id);
    }

    #[frb(sync)]
    pub fn track_run(&self) -> Result<BridgePointRun, BridgeError> {
        let progress = lumit_render::track::progress(self.layer_id);
        let gone = self.item().is_err();
        if gone {
            lumit_render::track::cancel(self.layer_id);
        }
        let mut run = BridgePointRun {
            running: is_running(self.layer_id),
            done: 0,
            total: 0,
            frame: 0,
            failure: None,
        };
        match progress {
            Some(Progress::Tracking { done, total }) => {
                run.done = u32::try_from(done).unwrap_or(u32::MAX);
                run.total = u32::try_from(total).unwrap_or(u32::MAX);
            }
            Some(Progress::Failed(why)) if !run.running => run.failure = Some(failure_of(&why)),
            _ => {}
        }
        if let (false, Some(at)) = (gone, live(self.layer_id, |live| self.comp_frame(live))) {
            run.frame = at?;
        }
        Ok(run)
    }

    #[frb(sync)]
    pub fn attach_to_points(
        &self,
        tracked: Uuid,
        points: Vec<Uuid>,
        position: bool,
        rotation: bool,
        scale: bool,
        frame: i64,
    ) -> Result<(), BridgeError> {
        let follow = Follow::on(points, [position, rotation, scale]);
        let (doc, t) = (self.document()?, self.seconds_at(frame)?);
        let to = (self.comp_id, self.layer_id);
        let ops = riding(&doc, to, tracked, follow, t).ok_or(BridgeError::InvalidLayer)?;
        self.commit(Op::Batch { ops })
    }

    #[frb(sync)]
    pub fn add_null_on_points(
        &self,
        frame: i64,
        points: Vec<Uuid>,
        position: bool,
        rotation: bool,
        scale: bool,
    ) -> Result<LayerReference, BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let t = self.seconds_at(frame)?;
        let follow = Follow::on(points, [position, rotation, scale]);
        let follow =
            follow_from(&comp, self.layer_id, follow, t).ok_or(BridgeError::InvalidItem)?;
        let at = centre(&follow.was).ok_or(BridgeError::InvalidItem)?;
        let mut null = crate::edits::null_layer(&comp);
        null.transform.position_x = Property::fixed(at.0);
        null.transform.position_y = Property::fixed(at.1);
        null.switches.three_d = item.switches.three_d;
        null.parent = Some(self.layer_id);
        null.tracking.follows = Some(follow);
        crate::edits::solo_on_arrival(&mut null, comp.layers.iter());
        let id = null.id;
        let index = comp.layers.iter().position(|l| l.id == self.layer_id);
        self.commit(Op::AddLayer {
            comp: self.comp_id,
            index: index.unwrap_or(0),
            layer: Box::new(null),
        })?;
        Ok(LayerReference::new(self.project_id, self.comp_id, id))
    }

    #[frb(ignore)]
    fn keep_tracked(
        &self,
        found: &Found,
        ids: &[Uuid],
        attach: Option<BridgeAttach>,
        rates: &HashMap<Uuid, (Uuid, f64, i64)>,
        frame: i64,
    ) -> Result<(), BridgeError> {
        let (doc, comp) = (self.document()?, self.composition()?);
        let item = self.item()?;
        let mut tracking = item.tracking.clone();
        for point in &mut tracking.points {
            let Some(seen) = found.get(&point.id) else {
                continue;
            };
            if let Some(rate) = rates.get(&point.id) {
                (point.source, point.fps, point.frames) = *rate;
            }
            for (n, seen) in seen {
                if point.path.get(*n).is_none_or(|s| !s.key) {
                    point.path.set(*n, *seen);
                }
            }
        }
        let whole = (tracking.points.iter())
            .filter(|p| ids.contains(&p.id))
            .all(|p| !p.due(span(&comp, &item, p)));
        let kept = Op::Batch {
            ops: set_through_lock(self.comp_id, &item, tracking),
        };
        let Some(attach) = attach.filter(|_| whole) else {
            return self.commit(kept);
        };
        let t = self.seconds_at(frame)?;
        let mut with = (*doc).clone();
        apply(&mut with, &kept).map_err(BridgeError::OpError)?;
        let follow = Follow::on(
            ids.to_vec(),
            [attach.position, attach.rotation, attach.scale],
        );
        let to = (self.comp_id, attach.layer);
        let with = Arc::new(with);
        let riding = match (attach.picture, ids) {
            (Some(picture), [surface]) => {
                pin_ops(&with, to, (self.layer_id, *surface), picture.into(), t)
            }
            _ => riding(&with, to, self.layer_id, follow, t),
        };
        let both = [vec![kept.clone()], riding.unwrap_or_default()].concat();
        let tried = self.commit(Op::Batch { ops: both });
        tried.or_else(|_| self.commit(kept))
    }

    #[frb(ignore)]
    fn with_live(&self, points: &[TrackPoint]) -> Vec<TrackPoint> {
        let mut points = points.to_vec();
        live(self.layer_id, |live| {
            for point in &mut points {
                for (n, seen) in live.found.get(&point.id).into_iter().flatten() {
                    point.path.set(*n, *seen);
                }
            }
        });
        points
    }

    #[frb(ignore)]
    fn tracking_op(&self, tracking: Tracking) -> Op {
        Op::SetLayerTracking {
            comp: self.comp_id,
            layer: self.layer_id,
            tracking: Box::new(tracking),
        }
    }

    #[frb(ignore)]
    fn edit_points(&self, edit: impl FnOnce(&mut Vec<TrackPoint>)) -> Result<(), BridgeError> {
        let mut tracking = self.item()?.tracking;
        edit(&mut tracking.points);
        self.commit(self.tracking_op(tracking))
    }

    #[frb(ignore)]
    fn edit_at(&self, frame: i64, edit: impl Fn(&mut TrackPoint, i64)) -> Result<(), BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let t = self.shown_at(&comp, &item, frame)?;
        let mut tracking = item.tracking.clone();
        for point in &mut tracking.points {
            let now = shows(&comp, &item, point, t).frame(t).round() as i64;
            edit(point, now);
        }
        self.commit(self.tracking_op(tracking))
    }

    #[frb(ignore)]
    fn rate_of(&self, source: Uuid) -> Result<(f64, i64), BridgeError> {
        let (fps, frames, _) = crate::api::roto::media_rate((self.project_id, source))?;
        Ok((fps, i64::try_from(frames).unwrap_or(i64::MAX)))
    }

    #[frb(ignore)]
    fn shown_at(&self, comp: &Composition, item: &Layer, frame: i64) -> Result<f64, BridgeError> {
        Ok(GroupClocks::new(comp).comp_time(item.id, self.seconds_at(frame)?))
    }

    #[frb(ignore)]
    fn comp_frame(&self, live: &Live) -> Result<i64, BridgeError> {
        let (comp, item) = (self.composition()?, self.item()?);
        let mut points = item.tracking.points.iter();
        let Some(point) = points.find(|p| live.found.contains_key(&p.id)) else {
            return Ok(0);
        };
        let rate = comp.frame_rate;
        let clocks = GroupClocks::new(&comp);
        let off = |n: &i64| {
            let t = clocks.comp_time(item.id, *n as f64 / rate.fps());
            let shown = shows(&comp, &item, point, t);
            let away = (shown.frame(t) - live.frame as f64).abs();
            away + if shown.live { 0.0 } else { 0.5 }
        };
        let frames = rate.frame_at(item.in_point)..rate.frame_at(item.out_point);
        let near = frames.min_by(|a, b| off(a).total_cmp(&off(b)));
        Ok(near.unwrap_or(0))
    }
}

impl From<BridgePinned> for Picture {
    fn from(p: BridgePinned) -> Self {
        Picture {
            rect: [p.x, p.y, p.width, p.height],
            fill: p.fill,
        }
    }
}

fn quad_of(corners: &[(f64, f64)]) -> Option<[[f64; 2]; 4]> {
    let &[a, b, c, d] = corners else {
        return None;
    };
    let quad = [a, b, c, d].map(|(x, y)| [x, y]);
    over(&quad).map(|_| quad)
}

fn flat(place: &Place) -> [f64; 6] {
    let on = |x: f64, y: f64| place.point((x, y, 0.0));
    let (o, x, y) = (on(0.0, 0.0), on(1.0, 0.0), on(0.0, 1.0));
    [x.0 - o.0, x.1 - o.1, y.0 - o.0, y.1 - o.1, o.0, o.1]
}

fn runs_on(comp: &Composition, shown: Showing<'_>, t: f64) -> bool {
    let one = 1.0 / comp.frame_rate.fps();
    shown.frame(t + one) >= shown.frame(t - one)
}

fn riding(
    doc: &Arc<Document>,
    (comp, layer): (Uuid, Uuid),
    tracked: Uuid,
    follow: Follow,
    t: f64,
) -> Option<Vec<Op>> {
    let follow = follow_from(doc.comp(comp)?, tracked, follow, t)?;
    Some(attach_ops(
        doc,
        (comp, layer),
        Some(tracked),
        Some(follow),
        t,
    ))
}
