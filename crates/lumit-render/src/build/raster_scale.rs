use lumit_core::model::{CameraPose, Composition};
use lumit_gpu::composite::concat_place;

type Place = [[f32; 4]; 4];

const NEAR: f64 = 1e-4;
const OFF_GRID: f64 = 1.0 / 64.0;
const LENS_EDGE: f64 = 2.0;

pub(crate) type Part = [f64; 4];

/// How many comp pixels one of the layer's own pixels covers at most, read
/// off its world placement: the longest of the two axes' lengths, whichever
/// way round the matrix is laid out, so a turned or skewed layer is never
/// drawn short.
fn shape_raster_scale(m: [[f32; 4]; 4]) -> f32 {
    let len = |a: f32, b: f32| a.hypot(b);
    len(m[0][0], m[1][0])
        .max(len(m[0][1], m[1][1]))
        .max(len(m[0][0], m[0][1]))
        .max(len(m[1][0], m[1][1]))
}

fn leans(world: &Place) -> bool {
    (world[0][3], world[1][3], world[3][3]) != (0.0, 0.0, 1.0)
}

/// Where a comp's layers are finally seen: through the camera of the comp
/// they are drawn into, in its frame, inside the placement of any collapsed
/// precomps on the way.
#[derive(Clone, Copy)]
pub(crate) struct Seen {
    /// The camera the 3D layers are drawn through.
    pub(super) camera: CameraPose,
    /// The frame that camera draws into, comp pixels.
    frame: (f64, f64),
    /// The collapsed precomps' placement around this comp's own. `None` for
    /// a comp drawn on its own.
    outer: Option<Place>,
    /// One of those precomps is 3D, so a flat layer is seen by the camera too.
    on_plane: bool,
    gain: f32,
}

impl Seen {
    /// A comp drawn on its own, through `camera`.
    pub(crate) fn own(camera: CameraPose, comp: &Composition) -> Self {
        Seen {
            camera,
            frame: (f64::from(comp.width), f64::from(comp.height)),
            outer: None,
            on_plane: false,
            gain: 1.0,
        }
    }

    pub(super) fn placed_by(&self, place: Place) -> glam::DMat4 {
        let world = self.outer.map_or(place, |o| concat_place(o, place));
        glam::Mat4::from_cols_array_2d(&world).as_dmat4()
    }

    pub(super) fn eye(&self) -> glam::DVec3 {
        let (x, y, z) = self.camera.position;
        glam::dvec3(x, y, z)
    }

    pub(super) fn frame(&self) -> [f64; 2] {
        [self.frame.0, self.frame.1]
    }

    pub(super) fn gain(&self) -> f64 {
        f64::from(self.gain)
    }

    pub(super) fn project(&self, p: glam::DVec3) -> [f64; 3] {
        let (fw, fh) = self.frame;
        lumit_core::camera::projection(&self.camera, fw, fh)
            .map(|r| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3])
    }

    pub(crate) fn magnified(self, gain: f32) -> Self {
        Seen { gain, ..self }
    }

    /// As seen from inside a collapsed precomp layer placed by `place`.
    pub(crate) fn within(self, place: Place, three_d: bool) -> Self {
        Seen {
            outer: Some(self.outer.map_or(place, |o| concat_place(o, place))),
            on_plane: self.on_plane || three_d,
            ..self
        }
    }

    fn placed(&self, world: Place) -> f32 {
        shape_raster_scale(self.outer.map_or(world, |o| concat_place(o, world)))
    }

    /// Whether the camera sees a layer with this 3D switch: its own, or a
    /// collapsed 3D precomp's around it.
    pub(super) fn camera_sees(&self, three_d: bool) -> bool {
        three_d || self.on_plane
    }

    pub(super) fn blurs(&self, three_d: bool) -> bool {
        self.camera_sees(three_d) && self.camera.dof.is_some()
    }

    /// How many frame pixels one of a layer's own pixels covers at most:
    /// `world` places it in its own comp and `size` is its own size. A layer
    /// the camera sees counts the camera's magnification too, read only over
    /// the part of it in front of the eye and in frame. The camera never draws
    /// it smaller than its placement alone would, and its share goes up in
    /// steps of an eighth of a doubling, so a moving camera does not have the
    /// layer rasterised afresh on every frame.
    pub(super) fn scale(&self, world: Place, three_d: bool, size: (f64, f64)) -> f32 {
        let flat = self.placed(world);
        let world = self.outer.map_or(world, |o| concat_place(o, world));
        let seen = self.camera_sees(three_d);
        if !seen && !leans(&world) {
            return flat * self.gain;
        }
        let flat = if leans(&world) { 1e-3 } else { flat };
        let shown = match self.seen_through(&self.lens(seen), world, size) {
            Some((k, _)) if k > f64::from(flat) => stepped(k) as f32,
            _ => flat,
        };
        shown * self.gain
    }

    pub(super) fn view(
        &self,
        world: Place,
        three_d: bool,
        size: (f64, f64),
    ) -> (f32, Option<Part>) {
        let flat = self.placed(world);
        let placed = self.outer.map_or(world, |o| concat_place(o, world));
        if !self.camera_sees(three_d) && leans(&placed) {
            let seen = self.seen_through(&self.lens(false), placed, size);
            let shown = seen.as_ref().map_or(1e-3, |(k, _)| stepped(*k) as f32);
            return (shown * self.gain, seen.and_then(|s| bounds_of(&s.1)));
        }
        if !self.camera_sees(three_d) {
            let row = |r: usize| {
                [
                    f64::from(placed[3][r]),
                    f64::from(placed[0][r]),
                    f64::from(placed[1][r]),
                ]
            };
            let (x, y) = (row(0), row(1));
            let (fw, fh) = self.frame;
            let sides = [x, [fw - x[0], -x[1], -x[2]], y, [fh - y[0], -y[1], -y[2]]];
            return (flat * self.gain, part_of(size, &sides));
        }
        match self.seen_through(&self.lens(true), placed, size) {
            Some((k, part)) => {
                let shown = if k > f64::from(flat) {
                    stepped(k) as f32
                } else {
                    flat
                };
                (shown * self.gain, self.with_lens(placed, &part))
            }
            None => (flat * self.gain, None),
        }
    }

    fn lens(&self, seen: bool) -> [[f64; 4]; 3] {
        if seen {
            return lumit_core::camera::projection(&self.camera, self.frame.0, self.frame.1);
        }
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    fn rows(lens: &[[f64; 4]; 3], world: Place) -> [[f64; 3]; 3] {
        // Each projected coordinate is affine in the layer's own (u, v): its
        // value at the origin, then its change along u and along v.
        lens.map(|r| {
            let at = |c: [f32; 4]| (0..4).map(|i| r[i] * f64::from(c[i])).sum::<f64>();
            [at(world[3]), at(world[0]), at(world[1])]
        })
    }

    fn magnified_at([x, y, z]: [[f64; 3]; 3], (u, v): (f64, f64)) -> (f64, [f64; 2]) {
        let at = |a: [f64; 3]| a[0] + a[1] * u + a[2] * v;
        let (px, py, pw) = (at(x), at(y), at(z));
        let along = |k: usize| {
            let dx = (x[k] * pw - px * z[k]) / (pw * pw);
            let dy = (y[k] * pw - py * z[k]) / (pw * pw);
            dx.hypot(dy)
        };
        (pw, [along(1), along(2)])
    }

    fn with_lens(&self, world: Place, part: &[(f64, f64)]) -> Option<Part> {
        let [x0, y0, x1, y1] = bounds_of(part)?;
        let Some(dof) = self.camera.dof else {
            return Some([x0, y0, x1, y1]);
        };
        let zoom = self.camera.zoom.max(1.0);
        let k =
            lumit_core::camera::coc_per_zoom(&dof, zoom) / 2.0 * crate::realise::dof::DOF_SOFTNESS;
        let rows = Self::rows(&self.lens(true), world);
        let blurred = |axis: usize| {
            let wide = part.iter().map(|&(u, v)| {
                let (z, across) = Self::magnified_at(rows, (u, v));
                let depth = z * zoom;
                k * zoom * (depth - dof.focus_distance).abs() / depth / across[axis]
            });
            wide.fold(0.0, f64::max)
        };
        let (x, y) = (blurred(0) + LENS_EDGE, blurred(1) + LENS_EDGE);
        (x.is_finite() && y.is_finite()).then_some([x0 - x, y0 - y, x1 + x, y1 + y])
    }

    pub(super) fn still(
        &self,
        world: Place,
        three_d: bool,
        (w, h): (f64, f64),
    ) -> Option<(f64, [f64; 2])> {
        let placed = self.outer.map_or(world, |o| concat_place(o, world));
        let rows = self.lens(self.camera_sees(three_d));
        let at = |u: f64, v: f64| {
            let p: [f64; 4] = std::array::from_fn(|i| {
                f64::from(placed[3][i]) + f64::from(placed[0][i]) * u + f64::from(placed[1][i]) * v
            });
            let [x, y, z] = rows.map(|r| (0..4).map(|i| r[i] * p[i]).sum::<f64>());
            (z > NEAR).then(|| [x / z, y / z])
        };
        let (from, right, down, far) = (at(0.0, 0.0)?, at(w, 0.0)?, at(0.0, h)?, at(w, h)?);
        let k = (right[0] - from[0]) / w;
        let off = |p: [f64; 2], u: f64, v: f64| {
            (p[0] - from[0] - k * u)
                .abs()
                .max((p[1] - from[1] - k * v).abs())
        };
        let gain = f64::from(self.gain);
        let worst = off(right, w, 0.0)
            .max(off(down, 0.0, h))
            .max(off(far, w, h));
        (k.is_finite() && k > 0.0 && worst * gain <= OFF_GRID)
            .then(|| (k * gain, from.map(|c| c * gain)))
    }

    pub(crate) fn at_camera(self, camera: CameraPose) -> Self {
        Seen { camera, ..self }
    }

    pub(crate) fn spliced(&self) -> bool {
        self.outer.is_some()
    }

    pub(crate) fn nested(&self, world: Place, three_d: bool, nested: &Composition) -> (f32, f32) {
        if crate::plan::draft_scale().is_some() {
            return (1.0, 1.0);
        }
        let (w, h) = (f64::from(nested.width), f64::from(nested.height));
        let shown = f64::from(self.scale(world, three_d, (w, h)));
        let absolute = if shown <= 1.0 + 1e-4 {
            1.0
        } else {
            stepped(shown).min(most(nested.width, nested.height)) as f32
        };
        (absolute / self.gain, absolute)
    }

    /// The most frame pixels one of the layer's pixels covers through the
    /// camera, over the part of its `size` box in front of the eye and in
    /// frame. `None` when no part of it is.
    fn seen_through(
        &self,
        lens: &[[f64; 4]; 3],
        world: Place,
        (w, h): (f64, f64),
    ) -> Option<(f64, Vec<(f64, f64)>)> {
        let (fw, fh) = self.frame;
        let rows = Self::rows(lens, world);
        let [x, y, z] = rows;
        let less = |a: [f64; 3], k: f64, b: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|i| k * a[i] - b[i])
        };
        // In front of the eye, then inside the frame's four edges. The depth
        // over the zoom is kept just above nought, so a layer seen this close
        // is still seen; how large it is drawn is held by the pixels allowed.
        let sides = [
            [z[0] - NEAR, z[1], z[2]],
            x,
            less(z, fw, x),
            y,
            less(z, fh, y),
        ];
        let mut part = vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
        for side in sides {
            part = clip(&part, side);
        }
        let magnified = |&at: &(f64, f64)| {
            let (_, [across, down]) = Self::magnified_at(rows, at);
            across.max(down)
        };
        let k = part.iter().map(magnified).reduce(f64::max)?;
        Some((k, part))
    }
}

pub(crate) fn part_of((w, h): (f64, f64), sides: &[[f64; 3]]) -> Option<Part> {
    let mut part = vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
    for side in sides {
        part = clip(&part, *side);
    }
    bounds_of(&part)
}

fn bounds_of(part: &[(f64, f64)]) -> Option<Part> {
    let finite = part.iter().all(|p| p.0.is_finite() && p.1.is_finite());
    (finite && part.len() >= 3).then(|| {
        part.iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[x0, y0, x1, y1], &(u, v)| [x0.min(u), y0.min(v), x1.max(u), y1.max(v)],
        )
    })
}

pub(crate) fn most(width: u32, height: u32) -> f64 {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    (super::SHAPE_RASTER_PIXELS / (w * h))
        .sqrt()
        .min(f64::from(lumit_core::largest_picture::side()) / w.max(h))
        .max(1.0)
}

pub(super) fn stepped(k: f64) -> f64 {
    // A hair under a step stays on it, so rounding never adds one.
    2f64.powf((k.log2() * 8.0 - 1e-6).ceil() / 8.0)
}

/// The part of polygon `poly` where `side[0] + side[1] u + side[2] v` is not
/// below nought.
fn clip(poly: &[(f64, f64)], side: [f64; 3]) -> Vec<(f64, f64)> {
    let f = |(u, v): (f64, f64)| side[0] + side[1] * u + side[2] * v;
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (&a, &b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            out.push(a);
        }
        if (fa >= 0.0) != (fb >= 0.0) {
            let t = fa / (fa - fb);
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3D layer half way to the default camera is shown twice its size, so
    /// it is drawn twice its size. Out of frame, the camera adds nothing.
    #[test]
    fn the_camera_magnifies_only_what_it_sees() {
        let camera = lumit_core::camera::default_pose(1920.0, 1080.0);
        let seen = Seen {
            camera,
            frame: (1920.0, 1080.0),
            outer: None,
            on_plane: false,
            gain: 1.0,
        };
        let half = (camera.zoom * -0.5) as f32;
        let at = |x: f32| {
            lumit_gpu::composite::place_matrix_3d(
                (x, 540.0, half),
                (50.0, 50.0, 0.0),
                (100.0, 100.0, 100.0),
                (0.0, 0.0, 0.0),
            )
        };
        let size = (100.0, 100.0);
        assert!((seen.scale(at(960.0), true, size) - 2.0).abs() < 1e-4);
        assert_eq!(seen.scale(at(960.0), false, size), 1.0);
        assert_eq!(seen.scale(at(9000.0), true, size), 1.0);
    }

    #[test]
    fn a_nested_comp_is_drawn_as_large_as_it_is_shown() {
        let comp = crate::build::render_below_at_tests::comp_with(30, Vec::new());
        let seen = Seen::own(lumit_core::camera::default_pose(1920.0, 1080.0), &comp);
        let at = |k: f32| {
            lumit_gpu::composite::place_matrix_3d(
                (0.0, 0.0, 0.0),
                (0.0, 0.0, 0.0),
                (k * 100.0, k * 100.0, 100.0),
                (0.0, 0.0, 0.0),
            )
        };
        let (relative, gain) = seen.nested(at(3.0), false, &comp);
        assert!((3.0..3.2).contains(&relative) && relative == gain);
        assert_eq!(seen.nested(at(1.0), false, &comp), (1.0, 1.0));
        assert_eq!(seen.nested(at(0.5), false, &comp), (1.0, 1.0));
        let mut big = comp.clone();
        (big.width, big.height) = (8192, 4096);
        assert_eq!(seen.nested(at(3.0), false, &big), (1.0, 1.0));
        let within = seen.magnified(4.0);
        assert_eq!(within.nested(at(0.25), false, &comp), (0.25, 1.0));
    }
}
