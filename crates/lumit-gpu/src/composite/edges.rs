use glam::{Mat4, Vec2, Vec4};

const SNAP: f32 = 1.0 / 1024.0;

pub(super) fn meet_pixels(matrix: &Mat4, (tw, th): (u32, u32)) -> bool {
    let size = Vec2::new(tw as f32, th as f32);
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| {
        let p = *matrix * Vec4::new(x, y, 0.0, 1.0);
        let at = Vec2::new(0.5 + p.x * 0.5, 0.5 - p.y * 0.5) * size;
        (at, (p.w - 1.0).abs() < 1e-6)
    });
    if corners.iter().any(|(at, flat)| !flat || !at.is_finite()) {
        return false;
    }
    let at = corners.map(|(at, _)| at);
    let along = |a: Vec2, b: Vec2| {
        let same = |a: f32, b: f32| (a - b).abs() <= SNAP;
        let whole = |v: f32, n: f32| v <= SNAP || v >= n - SNAP || same(v, v.round());
        (same(a.x, b.x) && whole(a.x, size.x)) || (same(a.y, b.y) && whole(a.y, size.y))
    };
    let edges = [0, 1, 2, 3].map(|i| (at[i], at[(i + 1) % 4]));
    if edges.iter().all(|&(a, b)| along(a, b)) {
        return true;
    }
    let turn = (at[1] - at[0]).perp_dot(at[2] - at[1]).signum();
    let target = [
        Vec2::ZERO,
        Vec2::new(size.x, 0.0),
        size,
        Vec2::new(0.0, size.y),
    ];
    edges.iter().all(|&(a, b)| {
        let edge = b - a;
        let length = edge.length();
        length > 0.0
            && target
                .iter()
                .all(|&p| edge.perp_dot(p - a) * turn >= SNAP * length)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(at: [f32; 2], size: [f32; 2], degrees: f32) -> Mat4 {
        Mat4::from_translation(glam::vec3(-1.0, 1.0, 0.0))
            * Mat4::from_scale(glam::vec3(2.0 / 100.0, -2.0 / 60.0, 0.0))
            * Mat4::from_translation(glam::vec3(at[0], at[1], 0.0))
            * Mat4::from_rotation_z(degrees.to_radians())
            * Mat4::from_scale(glam::vec3(size[0], size[1], 1.0))
    }

    #[test]
    fn only_an_edge_inside_a_pixel_needs_smoothing() {
        let frame = (100, 60);
        let meets = |at, size, degrees| meet_pixels(&quad(at, size, degrees), frame);
        assert!(meets([0.0, 0.0], [100.0, 60.0], 0.0));
        assert!(meets([10.0, 7.0], [20.0, 30.0], 0.0));
        assert!(meets([-3.3, -8.7], [200.2, 90.1], 0.0));
        assert!(meets([40.0, 7.0], [20.0, 30.0], 90.0));
        assert!(meets([100.0, 0.0], [-100.0, 60.0], 0.0));
        assert!(meets([50.0, -200.0], [300.0, 300.0], 45.0));
        assert!(!meets([10.5, 7.0], [20.0, 30.0], 0.0));
        assert!(!meets([10.0, 7.0], [20.0, 30.25], 0.0));
        assert!(!meets([10.0, 7.0], [20.0, 30.0], 3.0));
        assert!(!meets([50.0, -20.0], [60.0, 60.0], 45.0));
        assert!(!meets([f32::NAN, 0.0], [100.0, 60.0], 0.0));
        let mut leaning = quad([0.0, 0.0], [100.0, 60.0], 0.0);
        leaning.x_axis.w = 0.2;
        assert!(!meet_pixels(&leaning, frame));
        assert!(!meet_pixels(&Mat4::ZERO, frame));
    }
}
