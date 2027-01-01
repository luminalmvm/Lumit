use super::*;
use std::collections::HashSet;

const POOR: f32 = 2.5;
const POOR_LEAST: f32 = 1.0;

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
            misfits: Vec::new(),
        })
    }

    pub(super) fn with_misfits(mut self, misfits: Vec<(u32, f32)>) -> Self {
        self.misfits = misfits;
        self
    }

    fn poor(&self) -> HashSet<u32> {
        let mut sizes: Vec<f32> = self.misfits.iter().map(|(_, off)| *off).collect();
        sizes.sort_by(f32::total_cmp);
        let Some(typical) = sizes.get(sizes.len() / 2) else {
            return HashSet::new();
        };
        let limit = (typical * POOR).max(POOR_LEAST);
        let over = self.misfits.iter().filter(|(_, off)| *off > limit);
        over.map(|(track, _)| *track).collect()
    }

    /// Whether the clip runs on past what was solved — a run that stopped at a
    /// tracking failure, or frames that stopped decoding.
    ///
    /// The span starts where the job started, the clip's first frame or the
    /// Frames row's, and can only ever stop early, never start late. So the one
    /// count below is the whole test, and there is no second range to keep in
    /// step with this one.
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

/// Turn one solved pose into Lumit's camera terms.
///
/// **Derived, not chosen.** The tracker puts a world point `P` at
/// `centre + f · p.xy / p.z`, where `p = R(P − C)`, `R` is the world-to-camera
/// rotation and `C` the camera centre. The compositor's own matrix
/// ([`lumit_gpu::composite::camera_matrix`]) puts it at
/// `centre + zoom · a.xy / a.z`, where `a = Rot⁻¹(P − position)`, the eye is
/// `position`, and `Rot = Ry·Rx·Rz` is built from the pose's Euler angles
/// (docs/impl/camera.md §3). Setting those equal for every `P` leaves no
/// freedom at all:
///
/// - `zoom = f`, because the two scale factors must agree;
/// - `Rot⁻¹ = R`, so the Euler angles are those of `Rᵀ`;
/// - `position = C`, the camera centre itself.
///
/// The rotation stays a rotation through the conversion: transposing an
/// orthonormal matrix inverts it, so nothing is fitted or normalised here.
fn to_camera_pose(p: &SolvedPose) -> CameraPose {
    let (rx, ry, rz) = euler_of_transpose(&p.rotation);
    CameraPose {
        zoom: p.focal_px,
        position: (p.position[0], p.position[1], p.position[2]),
        rotation_deg: (rx.to_degrees(), ry.to_degrees(), rz.to_degrees()),
        dof: None,
    }
}

/// The `(x, y, z)` Euler angles, in radians, of `Rᵀ` under the compositor's
/// `Ry·Rx·Rz` order.
///
/// Writing `M = Rᵀ` (so `M[i][j] = R[j][i]`) and multiplying the three
/// elementary rotations out gives `M[1][2] = −sin x`, `M[1][0] = cos x · sin z`,
/// `M[1][1] = cos x · cos z`, `M[0][2] = sin y · cos x` and
/// `M[2][2] = cos y · cos x`, which is where every line below comes from. At
/// `cos x = 0` the camera is looking straight along its own y axis, y and z name
/// the same turn, and the convention is to spend it all on y.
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
    /// Whether the clip runs on past what was followed — the surface was lost,
    /// or the frames stopped decoding. [`Solved::is_partial`]'s reasoning, and
    /// its arithmetic.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.track.frame_range().is_some_and(|(first, last)| {
            last - first + 1 < i64::try_from(self.clip_frames).unwrap_or(i64::MAX)
        })
    }
}

impl PlanarTrackStore for Store {
    fn planar_range(&self, track: Uuid) -> Option<SolvedRange> {
        let solved = planar(track)?;
        let (first_frame, last_frame) = solved.track.frame_range()?;
        Some(SolvedRange {
            fps: solved.fps,
            first_frame,
            last_frame,
        })
    }

    fn planar_corners(&self, track: Uuid, frame: i64) -> Option<Quad> {
        planar(track)?.track.corners_at(frame)
    }
}

pub(super) fn pose_near(solve: &CameraSolve, frame: i64) -> Option<&SolvedPose> {
    let exact = solve.poses.iter().find(|p| p.frame == frame);
    exact.or_else(|| solve.poses.first())
}

pub(super) fn projected_points(media: Uuid, frame: i64) -> Vec<ProjectedPoint> {
    let Some(solved) = solved(media, frame) else {
        return Vec::new();
    };
    let Some(pose) = pose_near(&solved.solve, frame) else {
        return Vec::new();
    };
    let r = pose.rotation;
    let c = pose.position;
    let poor = solved.poor();
    let mut out: Vec<ProjectedPoint> = Vec::with_capacity(solved.solve.points.len());
    // Only the points followed on this frame: the whole cloud at once buries
    // the picture, and a feature hidden here is not one to pick.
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
            poor: poor.contains(&point.track),
        });
    }
    // `depth` carries the camera-space distance until here; turn it into the
    // cue. A cloud all at one distance reads as one size rather than as an
    // arbitrary split — dividing by a zero spread would be inventing a
    // foreground.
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
