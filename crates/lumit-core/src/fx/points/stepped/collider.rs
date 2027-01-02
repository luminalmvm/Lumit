use crate::camera::Place;
use crate::expression::{space, ExpressionContext, OnLayer};
use crate::mask::MaskPolyline;
use crate::model::{Composition, Document, Layer, LayerKind};

#[derive(Debug, Clone)]
pub struct Collider {
    /// Each edge's two ends: in this layer's pixels for walls, in the
    /// collider's own for a surface.
    edges: Vec<[[f32; 2]; 2]>,
    /// The collider layer's own pixels to this layer's, in 3D.
    to_layer: Place,
    from_layer: Place,
    surface: bool,
    grid: Grid,
}

impl Collider {
    /// `target`'s shapes and masks at comp time `t`, seen from `owner`'s
    /// pixels. A layer with neither collides with its rectangle. Two 3D layers
    /// meet at a surface even where they face the same way.
    #[must_use]
    pub fn of_in_3d(
        doc: &Document,
        comp: &Composition,
        owner: &Layer,
        target: &Layer,
        t: f64,
        context: &ExpressionContext,
    ) -> Self {
        use crate::fx::drivers::measure;
        let at = space::clock(comp, context.layer, t);
        let shown = at(target);
        let lt = crate::time::layer_time(shown, target.start_offset.0);
        let own = ExpressionContext {
            comp: Some(comp.id),
            ..context.clone()
        };
        let _on = OnLayer::reading(own, target, shown);
        let mut lines: Vec<MaskPolyline> = target
            .masks
            .iter()
            .map(|m| crate::mask::flatten_path(&m.path_at(lt), crate::mask::MASK_PATH_TOLERANCE_PX))
            .collect();
        if let LayerKind::Shape { contents } = &target.kind {
            lines.push(crate::shape::outline_at(contents, lt));
        }
        if lines.iter().all(MaskPolyline::is_empty) {
            if let Some([l, t0, r, b]) = measure::layer_rect(doc, comp, target, shown, context) {
                let points = [[l, t0], [r, t0], [r, b], [l, b], [l, t0]];
                let points: Vec<[f32; 2]> =
                    points.iter().map(|p| [p[0] as f32, p[1] as f32]).collect();
                let arc = (0..points.len()).map(|i| i as f32).collect();
                lines.push(MaskPolyline {
                    points,
                    arc,
                    closed: true,
                    ..MaskPolyline::default()
                });
            }
        }
        let in_3d = owner.switches.three_d && target.switches.three_d;
        let read = space::reader(context, comp.id, &at);
        let world = |l: &Layer| space::space(context, comp, l, &at, &read).world;
        let owner = world(owner);
        let Some(back) = owner.invert() else {
            return Collider::new(Vec::new(), owner, false);
        };
        let to_layer = world(target).within(&back);
        // The card's normal here. Along this layer's z, it is walls.
        let m = &to_layer.m;
        let n = [
            m[1][0] * m[2][1] - m[2][0] * m[1][1],
            m[2][0] * m[0][1] - m[0][0] * m[2][1],
            m[0][0] * m[1][1] - m[1][0] * m[0][1],
        ];
        let surface = in_3d || n[0].hypot(n[1]) > 1e-6 * n[2].abs();
        let place = |p: [f32; 2]| {
            if surface {
                return p;
            }
            let (x, y, _) = to_layer.point((f64::from(p[0]), f64::from(p[1]), 0.0));
            [x as f32, y as f32]
        };
        let mut edges = Vec::new();
        let mut push = |a: [f32; 2], b: [f32; 2]| {
            let edge = [place(a), place(b)];
            if a != b && edge.iter().flatten().all(|v| v.is_finite()) {
                edges.push(edge);
            }
        };
        for line in &lines {
            let mut start = 0;
            for i in 0..line.points.len().saturating_sub(1) {
                // Two paths of one run are joined by a step with no length,
                // which is a jump between them and not an edge. A surface is
                // filled, so there each path closes.
                if line.starts_path(i + 1) {
                    if surface {
                        push(line.points[i], line.points[start]);
                    }
                    start = i + 1;
                    continue;
                }
                push(line.points[i], line.points[i + 1]);
            }
            if let Some(&last) = line.points.last().filter(|_| surface) {
                push(last, line.points[start]);
            }
        }
        Collider::new(edges, to_layer, surface)
    }

    #[must_use]
    pub fn new(edges: Vec<[[f32; 2]; 2]>, to_layer: Place, surface: bool) -> Self {
        let n = edges.len().max(1) as f64;
        let middle = |i: usize| edges.iter().map(|e| f64::from(e[0][i])).sum::<f64>() / n;
        let to_layer = to_layer.level_at((middle(0), middle(1), 0.0));
        let (edges, from_layer) = match to_layer.invert() {
            Some(back) => (edges, back),
            None => (Vec::new(), to_layer),
        };
        Collider {
            grid: Grid::of(&edges),
            edges,
            to_layer,
            from_layer,
            surface,
        }
    }

    #[must_use]
    pub fn carried(self, by: &Place) -> Self {
        let put = |p: [f32; 2]| {
            let (x, y, _) = by.point((f64::from(p[0]), f64::from(p[1]), 0.0));
            [x as f32, y as f32]
        };
        let edges = if self.surface {
            self.edges
        } else {
            self.edges.into_iter().map(|e| e.map(put)).collect()
        };
        Self::new(edges, self.to_layer.within(by), self.surface)
    }

    /// The floor at height `y` in comp pixels, seen from `owner`'s pixels. In
    /// its own pixels the floor is where z is nought, and z grows upwards.
    #[must_use]
    pub fn ground(
        comp: &Composition,
        owner: &Layer,
        t: f64,
        context: &ExpressionContext,
        y: f64,
    ) -> Self {
        let at = space::clock(comp, context.layer, t);
        let read = space::reader(context, comp.id, &at);
        let world = space::space(context, comp, owner, &at, &read).world;
        let floor = Place {
            m: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            t: (0.0, y, 0.0),
            lean: crate::camera::UPRIGHT,
        };
        let to_layer = match world.invert() {
            Some(back) => floor.within(&back),
            None => floor,
        };
        Collider::new(Vec::new(), to_layer, true)
    }

    #[must_use]
    pub fn edges(&self) -> &[[[f32; 2]; 2]] {
        &self.edges
    }

    #[must_use]
    pub fn to_layer(&self) -> &Place {
        &self.to_layer
    }

    #[must_use]
    pub fn from_layer(&self) -> &Place {
        &self.from_layer
    }

    #[must_use]
    pub fn is_surface(&self) -> bool {
        self.surface
    }

    #[must_use]
    pub fn grid(&self) -> ([f32; 2], f32, [usize; 2], &[u32], &[u32]) {
        let g = &self.grid;
        (g.origin, g.cell, g.size, &g.starts, &g.items)
    }
}

#[derive(Debug, Clone, Default)]
struct Grid {
    origin: [f32; 2],
    cell: f32,
    size: [usize; 2],
    /// Where each cell's edges start in `items`, and one past the last cell.
    starts: Vec<u32>,
    items: Vec<u32>,
}

impl Grid {
    const CELLS: f32 = 64.0;

    fn of(edges: &[[[f32; 2]; 2]]) -> Self {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for p in edges.iter().flatten() {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if edges.is_empty() {
            return Grid::default();
        }
        let cell = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / Self::CELLS).max(4.0);
        let size = [
            ((hi[0] - lo[0]) / cell) as usize + 1,
            ((hi[1] - lo[1]) / cell) as usize + 1,
        ];
        let mut grid = Grid {
            origin: lo,
            cell,
            size,
            starts: vec![0; size[0] * size[1] + 1],
            items: Vec::new(),
        };
        let cells = |g: &Grid, e: &[[f32; 2]; 2]| g.span(e[0], e[1]);
        for e in edges {
            if let Some((x, y)) = cells(&grid, e) {
                for cy in y.clone() {
                    for cx in x.clone() {
                        grid.starts[cy * size[0] + cx + 1] += 1;
                    }
                }
            }
        }
        for i in 1..grid.starts.len() {
            grid.starts[i] += grid.starts[i - 1];
        }
        let mut fill = grid.starts.clone();
        grid.items = vec![0; grid.starts.last().copied().unwrap_or(0) as usize];
        for (i, e) in edges.iter().enumerate() {
            if let Some((x, y)) = cells(&grid, e) {
                for cy in y.clone() {
                    for cx in x.clone() {
                        let slot = &mut fill[cy * size[0] + cx];
                        grid.items[*slot as usize] = i as u32;
                        *slot += 1;
                    }
                }
            }
        }
        grid
    }

    /// The cells the box round `a` and `b` covers, or `None` off the grid.
    fn span(
        &self,
        a: [f32; 2],
        b: [f32; 2],
    ) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        if self.size[0] == 0 {
            return None;
        }
        let axis = |k: usize| {
            let lo = (a[k].min(b[k]) - self.origin[k]) / self.cell;
            let hi = (a[k].max(b[k]) - self.origin[k]) / self.cell;
            let last = self.size[k] as f32 - 1.0;
            // NaN fails both tests, so a move that is not a number hits nothing.
            if !(hi >= 0.0 && lo <= last) {
                return None;
            }
            Some(lo.max(0.0) as usize..hi.min(last) as usize + 1)
        };
        Some((axis(0)?, axis(1)?))
    }
}
