pub const ENTRIES: usize = 256;

const STEP: f64 = 1.0 / 900.0;
const STEPS: usize = 1500;
const WAVE: f64 = 1.12;
const DISTANCE: f64 = 1.9;

#[derive(Debug, Clone, PartialEq)]
pub struct Bend {
    pub table: Vec<[f32; 4]>,
}

impl Bend {
    #[must_use]
    pub fn of(curl: f32) -> Self {
        let amount = f64::from(curl.clamp(0.0, 100.0)) / 100.0 * 0.98;
        let mut walked = walk(amount, -1.0);
        walked.reverse();
        walked.pop();
        walked.extend(walk(amount, 1.0));
        let mut k = 0;
        let entry = |i: usize| {
            let want = i as f64 / (ENTRIES - 1) as f64 - 0.5;
            while k + 2 < walked.len() && walked[k + 1][0] < want {
                k += 1;
            }
            let (a, b) = (walked[k], walked[k + 1]);
            let t = (want - a[0]) / (b[0] - a[0]).max(1e-9);
            let mix = |c: usize| (a[c] + (b[c] - a[c]) * t) as f32;
            [mix(1), mix(2), mix(3), 0.0]
        };
        Self {
            table: (0..ENTRIES).map(entry).collect(),
        }
    }

    #[must_use]
    pub fn ends(&self) -> [f32; 2] {
        let along = |e: Option<&[f32; 4]>, or: f32| e.map_or(or, |e| e[0]);
        [
            along(self.table.first(), -0.5),
            along(self.table.last(), 0.5),
        ]
    }
}

fn walk(amount: f64, way: f64) -> Vec<[f64; 4]> {
    let (mut y, mut z) = (0.0f64, 0.0f64);
    (0..STEPS)
        .map(|k| {
            let s = k as f64 * STEP * way;
            let slope = amount * (std::f64::consts::TAU * s / WAVE + 0.65).sin();
            let near = DISTANCE / (DISTANCE + z);
            let out = [y * near, s, near, slope];
            y += slope.cos() * STEP * way;
            z += slope.sin() * STEP * way;
            out
        })
        .collect()
}
