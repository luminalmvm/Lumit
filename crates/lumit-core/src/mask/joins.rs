use super::MaskPolyline;

impl MaskPolyline {
    #[must_use]
    pub fn starts_path(&self, i: usize) -> bool {
        let Some(before) = i.checked_sub(1) else {
            return false;
        };
        let (Some(from), Some(to)) = (self.arc.get(before), self.arc.get(i)) else {
            return false;
        };
        let (Some(a), Some(b)) = (self.points.get(before), self.points.get(i)) else {
            return false;
        };
        to <= from && (b[0] - a[0]).hypot(b[1] - a[1]) > to.abs() * 4.0 * f32::EPSILON
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(points: Vec<[f32; 2]>) -> MaskPolyline {
        let mut arc = vec![0.0f32];
        for w in points.windows(2) {
            let far = arc.last().copied().unwrap_or(0.0);
            arc.push(far + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
        }
        MaskPolyline {
            points,
            arc,
            closed: true,
            ..Default::default()
        }
    }

    #[test]
    fn an_edge_too_short_to_measure_does_not_split_its_path() {
        let hair = 1e-6;
        let square = walk(vec![
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 100.0],
            [hair, 100.0],
            [0.0, 100.0],
            [0.0, 0.0],
        ]);
        assert_eq!(square.arc[3], square.arc[4], "the hair adds no length");

        let mut both = square.clone();
        both.append(&walk(
            square.points.iter().map(|p| [p[0] + 300.0, p[1]]).collect(),
        ));
        let starts: Vec<usize> = (0..both.points.len())
            .filter(|&i| both.starts_path(i))
            .collect();
        assert_eq!(starts, [6]);
        assert_eq!(crate::fx::effects::contour_points::pieces(&both).len(), 2);
        assert_eq!(
            crate::fx::effects::clone_deformer::contours_of(&both).len(),
            2
        );
    }
}
