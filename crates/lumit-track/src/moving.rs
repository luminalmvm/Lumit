//! The region a planar or point track is confined to, moving with what is
//! followed.
//!
//! The shape is drawn on one frame, and the tracker ends any feature that
//! leaves its region. Held where it was drawn, the region would end every one
//! of them as soon as the surface had crossed it.

use crate::exclude::ExclusionMask;
use crate::planar::{
    point_outlines, quad_outline, PlanarSettings, PlaneSteps, PointSettings, PointSteps, Quad,
};
use crate::Tracker;

enum Shape {
    Surface(PlaneSteps),
    Points(PointSteps, f64),
}

/// Drives a [`Tracker`]'s region from its own answer so far: set the region,
/// push a frame, then [`Self::follow`] it.
pub struct MovingRegion {
    shape: Shape,
    reference: i64,
    /// Where the corners or points were on the last frame, and are expected to
    /// be on the next.
    last: Vec<[f64; 2]>,
    next: Vec<[f64; 2]>,
}

impl MovingRegion {
    /// The region of [`crate::planar::solve_planar`]'s surface.
    #[must_use]
    pub fn surface(
        reference: i64,
        quad: Quad,
        size: (usize, usize),
        settings: PlanarSettings,
    ) -> Self {
        MovingRegion {
            shape: Shape::Surface(PlaneSteps::new(reference, quad, size, settings)),
            reference,
            last: quad.to_vec(),
            next: quad.to_vec(),
        }
    }

    /// The region of [`crate::planar::solve_points`]' search boxes.
    #[must_use]
    pub fn points(
        reference: i64,
        points: &[[f64; 2]],
        quad: Quad,
        settings: PointSettings,
    ) -> Self {
        let steps = PointSteps::new(reference, points.to_vec(), quad, settings);
        MovingRegion {
            shape: Shape::Points(steps, settings.radius),
            reference,
            last: points.to_vec(),
            next: points.to_vec(),
        }
    }

    #[must_use]
    pub fn region(&self) -> ExclusionMask {
        let outlines = match (&self.shape, self.next.as_slice()) {
            (Shape::Surface(_), &[a, b, c, d]) => vec![quad_outline([a, b, c, d])],
            (Shape::Surface(_), _) => Vec::new(),
            (Shape::Points(_, radius), points) => point_outlines(points, *radius),
        };
        ExclusionMask::from_contours(outlines, true)
    }

    /// Move the region to where the shape should be on the frame after `frame`,
    /// which the tracker has just been given. `false` once it is lost.
    pub fn follow(&mut self, tracker: &Tracker, frame: i64) -> bool {
        if frame <= self.reference {
            return true;
        }
        let now = match &mut self.shape {
            Shape::Surface(steps) => steps
                .step(&tracker.tracks, frame)
                .map(|f| f.corners.to_vec()),
            Shape::Points(steps, _) => steps
                .step(&tracker.tracks, frame)
                .map(|_| steps.now().to_vec()),
        };
        let Some(now) = now else {
            return false;
        };
        let on = |(a, b): (&[f64; 2], &[f64; 2])| [2.0 * b[0] - a[0], 2.0 * b[1] - a[1]];
        self.next = self.last.iter().zip(&now).map(on).collect();
        self.last = now;
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::pairs::mix;
    use crate::planar::{points_quad, solve_planar, solve_points, PlanarTrack};
    use crate::{FramePlane, TrackSettings};

    const SIZE: (usize, usize) = (480, 240);
    const FRAMES: i64 = 40;
    const STEP: [f64; 2] = [8.0, 1.0];

    /// A textured card on a plain wall, crossing the frame.
    fn card(frame: i64) -> Vec<f32> {
        let hash = |i: i64, j: i64| {
            let h = mix((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (j as u64));
            (h >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut out = vec![0.5f32; SIZE.0 * SIZE.1];
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let u = x as f64 - STEP[0] * frame as f64;
                let v = y as f64 - STEP[1] * frame as f64;
                if (20.0..140.0).contains(&u) && (60.0..160.0).contains(&v) {
                    let (i, j) = ((u / 7.0).floor(), (v / 7.0).floor());
                    let (fx, fy) = (u / 7.0 - i, v / 7.0 - j);
                    let (i, j) = (i as i64, j as i64);
                    let top = hash(i, j) * (1.0 - fx) + hash(i + 1, j) * fx;
                    let low = hash(i, j + 1) * (1.0 - fx) + hash(i + 1, j + 1) * fx;
                    out[y * SIZE.0 + x] = (0.2 + 0.6 * (top * (1.0 - fy) + low * fy)) as f32;
                }
            }
        }
        out
    }

    fn check(mut region: MovingRegion, solve: &dyn Fn(&crate::TrackSet) -> PlanarTrack) {
        let mut tracker = Tracker::new(TrackSettings {
            per_bucket: 32,
            ..TrackSettings::default()
        });
        for frame in 0..FRAMES {
            tracker.set_masks(vec![region.region()]);
            let luma = card(frame);
            let plane = FramePlane::new(&luma, SIZE.0, SIZE.1).unwrap();
            tracker.push(frame, plane, None).unwrap();
            assert!(region.follow(&tracker, frame), "lost on frame {frame}");
        }
        let track = solve(&tracker.finish());
        assert_eq!(track.frames.len() as i64, FRAMES);
        for f in &track.frames {
            for (got, start) in f.corners.iter().zip(track.reference_quad) {
                let want = [0, 1].map(|i| start[i] + STEP[i] * f.frame as f64);
                let off = (got[0] - want[0]).hypot(got[1] - want[1]);
                assert!(off < 0.2, "frame {}: {got:?} against {want:?}", f.frame);
            }
        }
    }

    #[test]
    fn a_surface_is_followed_right_across_the_frame() {
        let quad = [[30.0, 70.0], [130.0, 70.0], [30.0, 150.0], [130.0, 150.0]];
        let s = PlanarSettings::default();
        check(MovingRegion::surface(0, quad, SIZE, s), &|set| {
            solve_planar(set, 0, quad, SIZE, &s).unwrap()
        });
    }

    #[test]
    fn two_points_close_together_are_followed_right_across_the_frame() {
        let points = [[70.0, 100.0], [90.0, 110.0]];
        let s = PointSettings {
            radius: 25.0,
            ..PointSettings::default()
        };
        let quad = points_quad(&points, s.radius);
        let both = MovingRegion::points(0, &points, quad, s);
        assert!(!both.region().excludes(80.0, 105.0), "where they overlap");
        check(both, &|set| {
            solve_points(set, 0, &points, quad, &s).unwrap()
        });
    }
}
