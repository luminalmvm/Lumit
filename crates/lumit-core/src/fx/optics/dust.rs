use crate::fx::noise::hash01;

const CELLS: f32 = 8.0;

pub fn at(u: f32, v: f32, specks: f32, fibres: f32) -> f32 {
    let mut t = 1.0;
    if specks > 0.0 {
        let (cx, cy) = ((u * CELLS).floor() as i32, (v * CELLS).floor() as i32);
        for oy in -1..=1 {
            for ox in -1..=1 {
                let (gx, gy) = (cx + ox, cy + oy);
                let h = |k: u32| hash01(29, k, gx, gy, 0);
                if h(0) > 0.5 * specks.min(1.0) {
                    continue;
                }
                let (x, y) = ((gx as f32 + h(1)) / CELLS, (gy as f32 + h(2)) / CELLS);
                let r = 0.012 + 0.03 * h(3);
                let d = ((u - x).powi(2) + (v - y).powi(2)).sqrt();
                t *= 1.0 - 0.85 * ((r - d) / (0.3 * r)).clamp(0.0, 1.0);
            }
        }
    }
    for i in 0..(fibres.clamp(0.0, 1.0) * 8.0).ceil() as i32 {
        let h = |k: u32| hash01(31, k, i, 0, 0);
        let (ax, ay) = (h(0) * 1.6 - 0.8, h(1) * 1.6 - 0.8);
        let (s, c) = (h(2) * std::f32::consts::TAU).sin_cos();
        let len = 0.2 + 0.5 * h(3);
        let along = ((u - ax) * c + (v - ay) * s).clamp(0.0, len);
        let d = ((u - ax - c * along).powi(2) + (v - ay - s * along).powi(2)).sqrt();
        let width = 0.006 + 0.006 * h(4);
        t *= 1.0 - 0.9 * ((width - d) / (0.5 * width)).clamp(0.0, 1.0);
    }
    t
}
