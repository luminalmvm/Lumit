use std::collections::HashSet;

use crate::solve::CameraSolve;
use crate::surface::{dot, sub};
use crate::{Track, TrackPoint, TrackSet, TrackState, TrackStep};

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Packed {
    size: [u32; 2],
    tracks: Vec<PackedTrack>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct PackedTrack {
    id: u32,
    first: i64,
    live: bool,
    at: Vec<[f32; 2]>,
    grown: Vec<f32>,
}

impl Packed {
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn of(set: &TrackSet) -> Self {
        let track = |t: &Track| PackedTrack {
            id: t.id,
            first: t.first_frame(),
            live: t.state == TrackState::Live,
            at: t.points.iter().map(|p| [p.x as f32, p.y as f32]).collect(),
            grown: t
                .steps
                .iter()
                .map(|s| s.log_scale().map_or(f32::NAN, |v| v as f32))
                .collect(),
        };
        Packed {
            size: [set.width as u32, set.height as u32],
            tracks: set.tracks.iter().map(track).collect(),
        }
    }

    #[must_use]
    pub fn unpack(&self) -> TrackSet {
        let track = |t: &PackedTrack| Track {
            id: t.id,
            points: (t.first..)
                .zip(&t.at)
                .map(|(frame, p)| TrackPoint {
                    frame,
                    x: f64::from(p[0]),
                    y: f64::from(p[1]),
                })
                .collect(),
            steps: t.grown.iter().map(|g| step(f64::from(*g))).collect(),
            state: if t.live {
                TrackState::Live
            } else {
                TrackState::Ended
            },
            parent: None,
        };
        TrackSet {
            tracks: self.tracks.iter().map(track).collect(),
            width: self.size[0] as usize,
            height: self.size[1] as usize,
        }
    }
}

fn step(grown: f64) -> TrackStep {
    let s = if grown.is_finite() { grown.exp() } else { 0.0 };
    TrackStep {
        a: [[s, 0.0], [0.0, s]],
        ncc: 1.0,
        fb: 0.0,
    }
}

impl TrackSet {
    #[must_use]
    pub fn nearest(
        &self,
        hint: u32,
        frame: i64,
        at: [f64; 2],
        own: f64,
        other: f64,
    ) -> Option<u32> {
        let away = |t: &Track| {
            let p = t.point_at(frame)?;
            Some((p.x - at[0]).hypot(p.y - at[1]))
        };
        if self.get(hint).and_then(away).is_some_and(|d| d <= own) {
            return Some(hint);
        }
        self.tracks
            .iter()
            .filter_map(|t| Some((away(t)?, t.id)))
            .filter(|(d, _)| *d <= other)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    pub fn drop_tracks(&mut self, ids: &HashSet<u32>) {
        self.tracks.retain(|t| !ids.contains(&t.id));
    }
}

#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn misfits(set: &TrackSet, solve: &CameraSolve) -> Vec<(u32, f32)> {
    let (w, h) = set.source_size();
    let centre = [w as f64 / 2.0, h as f64 / 2.0];
    let Some(first) = solve.poses.first().map(|p| p.frame) else {
        return Vec::new();
    };
    let off = |p: &TrackPoint, at: [f64; 3]| {
        let pose = solve.poses.get(usize::try_from(p.frame - first).ok()?)?;
        let d = sub(at, pose.position);
        let v = pose.rotation.map(|row| dot(row, d));
        let x = |k: usize| centre[k] + pose.focal_px * v[k] / v[2];
        (v[2] > 1e-6).then(|| (x(0) - p.x).hypot(x(1) - p.y))
    };
    let fit = |point: &crate::solve::ScenePoint| {
        let track = set.get(point.track)?;
        let offs: Vec<f64> = track
            .points
            .iter()
            .filter_map(|p| off(p, point.position))
            .collect();
        let mean = offs.iter().sum::<f64>() / offs.len().max(1) as f64;
        Some((point.track, mean as f32))
    };
    solve.points.iter().filter_map(fit).collect()
}
