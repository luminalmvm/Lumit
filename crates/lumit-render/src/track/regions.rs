use super::*;

impl PointRegions {
    #[must_use]
    pub fn used(&self) -> &[[f64; 2]] {
        &self.points[..if self.two { 2 } else { 1 }]
    }

    #[must_use]
    pub fn quad(&self) -> Quad {
        points_quad(self.used(), self.radius)
    }

    pub(super) fn settings(&self) -> PointSettings {
        PointSettings {
            radius: self.radius,
            ..PointSettings::default()
        }
    }

    #[must_use]
    pub fn outlines(&self) -> Vec<Vec<[f64; 2]>> {
        point_outlines(self.used(), self.radius)
    }
}
