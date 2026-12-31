use super::coverage;
use super::geometry::{cubic_point, segment_steps};
use super::ink::Ink;
use crate::model::LinearColour;

type Point = (f64, f64);

pub struct Contours {
    size: (u32, u32),
    clip: [f64; 4],
    rings: Vec<Vec<Point>>,
    bounds: [f64; 4],
}

impl Contours {
    #[must_use]
    pub fn new(size: (u32, u32)) -> Self {
        Contours {
            size,
            clip: coverage::reach(size, 0.0),
            rings: Vec::new(),
            bounds: [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        }
    }

    pub fn move_to(&mut self, p: Point) {
        self.rings.push(vec![p]);
        self.cover(p);
    }

    pub fn line_to(&mut self, p: Point) {
        match self.rings.last_mut() {
            Some(ring) => ring.push(p),
            None => self.rings.push(vec![p]),
        }
        self.cover(p);
    }

    pub fn curve_to(&mut self, a: Point, b: Point, to: Point) {
        let Some(from) = self.rings.last().and_then(|r| r.last()).copied() else {
            return self.move_to(to);
        };
        let p = [from, a, b, to];
        if coverage::outside(&p, self.clip) {
            return self.line_to(to);
        }
        let steps = segment_steps(p, coverage::TOLERANCE);
        for k in 1..=steps {
            self.line_to(cubic_point(p, k as f64 / steps as f64));
        }
    }

    fn cover(&mut self, (x, y): Point) {
        let b = &mut self.bounds;
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rings.is_empty()
    }

    pub fn lay<I: Ink<N>, const N: usize>(
        &mut self,
        rgba: &mut [u8],
        colour: LinearColour,
        opacity: f32,
    ) -> Option<[u32; 4]> {
        let rings = std::mem::take(&mut self.rings);
        let b = std::mem::replace(&mut self.bounds, [f64::MAX, f64::MAX, f64::MIN, f64::MIN]);
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let rect = [
            b[0].floor().clamp(0.0, w) as u32,
            b[1].floor().clamp(0.0, h) as u32,
            b[2].ceil().clamp(0.0, w) as u32,
            b[3].ceil().clamp(0.0, h) as u32,
        ];
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return None;
        }
        super::draw::paint::<I, N>(rgba, self.size, &rings, colour, None, opacity);
        Some(rect)
    }
}
