use crate::fx::noise::{fractal, FractalField};

/// Steps in a main bolt, and in one of the several bolts the multi-bolt types
/// draw. Chosen so the worst case — five Omni bolts plus a full complement of
/// forks — fits [`cpu::LIGHTNING_SEGMENTS`] with room to spare.
pub(crate) const STEPS: usize = 24;
pub(crate) const MAX_POINTS: usize = STEPS + 1;

/// One bolt's points: a straight run from `a` to `b`, pushed sideways by the
/// shared noise core.
///
/// `pinned` is the difference between AE's Direction and its Strike — the
/// envelope is `t` for a far end that wanders free, and `sin(πt)` for a bolt
/// that lands exactly on its target. The noise is **turbulent** (the core's
/// `|n|` fold), which is what puts creases in the line rather than curves.
pub(crate) fn bolt_points(
    a: [f32; 2],
    b: [f32; 2],
    steps: usize,
    seed: u32,
    amp: f32,
    z: f32,
    pinned: bool,
) -> [[f32; 2]; MAX_POINTS] {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    let nx = -dy / len;
    let ny = dx / len;
    let field = FractalField {
        seed,
        octaves: 4,
        gain: 0.55,
        lacunarity: 2.0,
        perlin: false,
        turbulent: true,
        cycle: 0,
    };
    let amp_px = amp * len;
    let mut out = [[0.0f32; 2]; MAX_POINTS];
    let steps = steps.min(STEPS);
    for (i, p) in out.iter_mut().enumerate().take(steps + 1) {
        let t = i as f32 / steps as f32;
        let env = if pinned {
            (std::f32::consts::PI * t).sin()
        } else {
            t
        };
        let w = fractal(&field, t * 6.0, 0.0, z);
        let o = amp_px * w * env;
        *p = [a[0] + dx * t + nx * o, a[1] + dy * t + ny * o];
    }
    out
}
