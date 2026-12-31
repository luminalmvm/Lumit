use super::*;

impl PathDrawParams {
    /// An empty drawing — the no-op every path effect degrades to, and the base
    /// each of them fills in with `..PathDrawParams::blank()`.
    ///
    /// Not [`Default`], because an array of 512 does not derive one.
    #[must_use]
    pub fn blank() -> Self {
        Self {
            segments: [[0.0; 4]; PATH_PRIMITIVES],
            arcs: [0.0; PATH_PRIMITIVES],
            count: 0,
            half_width: 0.0,
            band: 0.5,
            inv_segment: 0.0,
            duty: 2.0,
            phase: 0.0,
            wiggle_amp: 0.0,
            wiggle_freq: 0.0,
            wiggle_tick: 0.0,
            origin: [0.0; 2],
            seed: 0,
            colour: [0.0; 3],
            opacity: 0.0,
            style: PAINT_ON_ORIGINAL,
            mix: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_waver_goes_as_far_one_way_as_the_other() {
        let mut p = super::PathDrawParams::blank();
        (p.wiggle_amp, p.wiggle_freq, p.seed) = (10.0, 0.05, 7);
        let (mut mean, mut most) = ([0.0f32; 2], 0.0f32);
        for i in 0..4096 {
            let (x, y) = ((i % 64) as f32 * 9.0, (i / 64) as f32 * 9.0);
            let (wx, wy) = super::path_draw_warp(x, y, &p);
            mean = [mean[0] + (wx - x) / 4096.0, mean[1] + (wy - y) / 4096.0];
            most = most.max((wx - x).abs()).max((wy - y).abs());
        }
        assert!(mean[0].abs() < 1.0 && mean[1].abs() < 1.0, "{mean:?}");
        assert!((5.0..=10.01).contains(&most), "{most}");
    }

    #[test]
    fn a_waver_stays_with_the_frame() {
        let mut p = super::PathDrawParams::blank();
        (p.wiggle_amp, p.wiggle_freq, p.seed) = (10.0, 0.05, 7);
        let (x, y) = super::path_draw_warp(24.0, 40.0, &p);
        p.origin = [32.0, 16.0];
        let (mx, my) = super::path_draw_warp(56.0, 56.0, &p);
        assert!((mx - 32.0 - x).abs() < 1e-3 && (my - 16.0 - y).abs() < 1e-3);
    }
}
