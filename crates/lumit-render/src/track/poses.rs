use super::*;

impl Solved {
    pub(super) fn new(fps: f64, clip_frames: usize, solve: CameraSolve) -> Option<Self> {
        let first = solve.poses.first()?.frame;
        let last = solve.poses.last()?.frame;
        Some(Solved {
            fps,
            clip_frames,
            first_frame: first,
            last_frame: last,
            poses: solve.poses.iter().map(to_camera_pose).collect(),
            solve,
        })
    }

    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.last_frame - self.first_frame + 1 < i64::try_from(self.clip_frames).unwrap_or(i64::MAX)
    }

    #[must_use]
    pub fn pose(&self, frame: i64) -> Option<CameraPose> {
        let i = usize::try_from(frame.checked_sub(self.first_frame)?).ok()?;
        self.poses.get(i).copied()
    }
}

fn to_camera_pose(p: &SolvedPose) -> CameraPose {
    let (rx, ry, rz) = euler_of_transpose(&p.rotation);
    CameraPose {
        zoom: p.focal_px,
        position: (p.position[0], p.position[1], p.position[2]),
        rotation_deg: (rx.to_degrees(), ry.to_degrees(), rz.to_degrees()),
        dof: None,
    }
}

fn euler_of_transpose(r: &Mat3) -> (f64, f64, f64) {
    let sin_x = (-r[2][1]).clamp(-1.0, 1.0);
    let rx = sin_x.asin();
    let cos_x = (1.0 - sin_x * sin_x).max(0.0).sqrt();
    if cos_x < 1e-9 {
        return (rx, (-r[0][2]).atan2(r[0][0]), 0.0);
    }
    (rx, r[2][0].atan2(r[2][2]), r[0][1].atan2(r[1][1]))
}

impl PlanarSolved {
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.track.frame_range().is_some_and(|(first, last)| {
            last - first + 1 < i64::try_from(self.clip_frames).unwrap_or(i64::MAX)
        })
    }
}

impl PlanarTrackStore for Store {
    fn planar_range(&self, track: Uuid) -> Option<SolvedRange> {
        let held = planars().read().ok()?;
        let solved = held.get(&track)?;
        let (first_frame, last_frame) = solved.track.frame_range()?;
        Some(SolvedRange {
            fps: solved.fps,
            first_frame,
            last_frame,
        })
    }

    fn planar_corners(&self, track: Uuid, frame: i64) -> Option<Quad> {
        let held = planars().read().ok()?;
        held.get(&track)?.track.corners_at(frame)
    }
}

pub(super) fn projected_points(media: Uuid, frame: i64) -> Vec<ProjectedPoint> {
    let Some(solved) = solved(media, frame) else {
        return Vec::new();
    };
    let Some(pose) = solved
        .solve
        .poses
        .iter()
        .find(|p| p.frame == frame)
        .or_else(|| solved.solve.poses.first())
    else {
        return Vec::new();
    };
    let r = pose.rotation;
    let c = pose.position;
    let mut out: Vec<ProjectedPoint> = Vec::with_capacity(solved.solve.points.len());
    let seen =
        |p: &&lumit_track::solve::ScenePoint| (p.frames[0]..=p.frames[1]).contains(&pose.frame);
    for point in solved.solve.points.iter().filter(seen) {
        let d = [
            point.position[0] - c[0],
            point.position[1] - c[1],
            point.position[2] - c[2],
        ];
        let p = [
            r[0][0] * d[0] + r[0][1] * d[1] + r[0][2] * d[2],
            r[1][0] * d[0] + r[1][1] * d[1] + r[1][2] * d[2],
            r[2][0] * d[0] + r[2][1] * d[1] + r[2][2] * d[2],
        ];
        if p[2] <= 1e-6 || !p[2].is_finite() {
            continue;
        }
        out.push(ProjectedPoint {
            track: point.track,
            x: pose.focal_px * p[0] / p[2],
            y: pose.focal_px * p[1] / p[2],
            depth: p[2],
        });
    }
    let near = out.iter().map(|p| p.depth).fold(f64::INFINITY, f64::min);
    let far = out
        .iter()
        .map(|p| p.depth)
        .fold(f64::NEG_INFINITY, f64::max);
    let spread = far - near;
    for p in &mut out {
        p.depth = if spread > 1e-9 {
            ((far - p.depth) / spread).clamp(0.0, 1.0)
        } else {
            1.0
        };
    }
    out
}

pub(super) fn point_centroid(media: Uuid, frame: i64, tracks: &[u32]) -> Option<[f64; 3]> {
    let solved = solved(media, frame)?;
    let mut sum = [0.0f64; 3];
    let mut n = 0u32;
    for point in &solved.solve.points {
        if !tracks.contains(&point.track) {
            continue;
        }
        for (s, v) in sum.iter_mut().zip(point.position) {
            *s += v;
        }
        n += 1;
    }
    (n > 0).then(|| sum.map(|s| s / f64::from(n)))
}
