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
