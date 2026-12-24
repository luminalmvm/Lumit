use super::params::FlareLight;

pub const SHAPE_SIDE: usize = 16;
pub const SHAPE_ROW: usize = 2 * SHAPE_SIDE - 1;
pub const SHAPE_CELLS: usize = SHAPE_ROW * SHAPE_ROW;
pub const SHAPE_SPARE: f32 = 8.0 / 7.0;

const SUMS: usize = 9;
type Sums = [f32; SUMS];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cell {
    pub rgb: [f32; 3],
    pub at: [f32; 2],
    pub blur: [f32; 3],
}

impl Cell {
    pub fn lit(&self) -> bool {
        self.rgb.iter().any(|&c| c > 0.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LightShape {
    pub mid: [f32; 2],
    pub half: [f32; 2],
    cells: Vec<Cell>,
}

pub fn shape_offset(n: usize) -> usize {
    2 * SHAPE_SIDE - 2 * n
}

fn shares(t: f32, n: usize) -> [(usize, f32); 3] {
    let last = n - 1;
    let i = (t.max(0.0) as usize).min(last);
    let d = (t - (i as f32 + 0.5)).clamp(-0.5, 0.5);
    [
        (i.saturating_sub(1), 0.5 * (0.5 - d) * (0.5 - d)),
        (i, 0.75 - d * d),
        ((i + 1).min(last), 0.5 * (0.5 + d) * (0.5 + d)),
    ]
}

fn halved(fine: &[Sums]) -> Vec<Sums> {
    let n = fine.len() / 2;
    let mut out = vec![[0.0; SUMS]; n];
    for (k, sums) in fine.iter().enumerate() {
        let near = k / 2;
        let far = if k % 2 == 0 {
            near.saturating_sub(1)
        } else {
            (near + 1).min(n - 1)
        };
        for c in 0..SUMS {
            out[near][c] += 0.75 * sums[c];
            out[far][c] += 0.25 * sums[c];
        }
    }
    out
}

fn root(xx: f32, xy: f32, yy: f32) -> [f32; 3] {
    let (xx, yy) = (xx.max(0.0), yy.max(0.0));
    let xy = xy.clamp(-(xx * yy).sqrt(), (xx * yy).sqrt());
    let s = (xx * yy - xy * xy).max(0.0).sqrt();
    let t = (xx + yy + 2.0 * s).sqrt();
    if t < 1e-9 {
        return [0.0; 3];
    }
    [(xx + s) / t, xy / t, (yy + s) / t]
}

pub(crate) struct ShapeSums {
    fine: Vec<Sums>,
}

impl ShapeSums {
    pub(crate) fn new() -> Self {
        Self {
            fine: vec![[0.0; SUMS]; SHAPE_SIDE * SHAPE_SIDE],
        }
    }

    pub(crate) fn add(&mut self, at: [f32; 2], rgb: [f32; 3], flux: f32) {
        let side = SHAPE_SIDE as f32;
        let across = shares((at[0] + 1.0) * 0.5 * side, SHAPE_SIDE);
        let down = shares((at[1] + 1.0) * 0.5 * side, SHAPE_SIDE);
        let sums = [
            rgb[0],
            rgb[1],
            rgb[2],
            flux,
            flux * at[0],
            flux * at[1],
            flux * at[0] * at[0],
            flux * at[0] * at[1],
            flux * at[1] * at[1],
        ];
        for (y, wy) in down {
            for (x, wx) in across {
                let cell = &mut self.fine[y * SHAPE_SIDE + x];
                for c in 0..SUMS {
                    cell[c] += sums[c] * wx * wy;
                }
            }
        }
    }

    pub(crate) fn finish(self, mid: [f32; 2], half: [f32; 2]) -> LightShape {
        let mut table = vec![[0.0; SUMS]; SHAPE_CELLS];
        for y in 0..SHAPE_SIDE {
            let mut row = self.fine[y * SHAPE_SIDE..(y + 1) * SHAPE_SIDE].to_vec();
            loop {
                let at = y * SHAPE_ROW + shape_offset(row.len());
                table[at..at + row.len()].copy_from_slice(&row);
                if row.len() == 1 {
                    break;
                }
                row = halved(&row);
            }
        }
        for x in 0..SHAPE_ROW {
            let mut col: Vec<Sums> = (0..SHAPE_SIDE).map(|y| table[y * SHAPE_ROW + x]).collect();
            while col.len() > 1 {
                col = halved(&col);
                let from = shape_offset(col.len());
                for (y, sums) in col.iter().enumerate() {
                    table[(from + y) * SHAPE_ROW + x] = *sums;
                }
            }
        }
        let all = table[SHAPE_CELLS - 1];
        let cells = table
            .iter()
            .enumerate()
            .map(|(k, s)| {
                if s[3] <= 0.0 {
                    return Cell::default();
                }
                let share = s[3] / all[3];
                let at = [s[4] / s[3], s[5] / s[3]];
                let var = [
                    s[6] / s[3] - at[0] * at[0],
                    s[7] / s[3] - at[0] * at[1],
                    s[8] / s[3] - at[1] * at[1],
                ];
                let spot = [k % SHAPE_ROW, k / SHAPE_ROW];
                let finest = spot.map(|c| c < SHAPE_SIDE);
                const WIDTH: f32 = 1.0 / SHAPE_SIDE as f32;
                let middle = |c: usize| (2 * c + 1) as f32 / SHAPE_SIDE as f32 - 1.0;
                Cell {
                    rgb: [0, 1, 2].map(|c| if all[c] > 0.0 { s[c] / all[c] } else { share }),
                    at: [0, 1].map(|c| if finest[c] { middle(spot[c]) } else { at[c] }),
                    blur: if finest[0] || finest[1] {
                        [
                            if finest[0] {
                                WIDTH
                            } else {
                                var[0].max(0.0).sqrt()
                            },
                            0.0,
                            if finest[1] {
                                WIDTH
                            } else {
                                var[2].max(0.0).sqrt()
                            },
                        ]
                    } else {
                        root(var[0], var[1], var[2])
                    },
                }
            })
            .collect();
        LightShape { mid, half, cells }
    }
}

impl LightShape {
    pub fn rectangle(mid: [f32; 2], half: [f32; 2]) -> Self {
        const STEPS: usize = SHAPE_SIDE * 8;
        static EVEN: std::sync::OnceLock<LightShape> = std::sync::OnceLock::new();
        let even = EVEN.get_or_init(|| {
            let mut sums = ShapeSums::new();
            let at = |k: usize| ((2 * k + 1) as f32 / STEPS as f32 - 1.0) / SHAPE_SPARE;
            for k in 0..STEPS * STEPS {
                sums.add([at(k % STEPS), at(k / STEPS)], [1.0; 3], 1.0);
            }
            sums.finish([0.0; 2], [0.0; 2])
        });
        Self {
            mid,
            half: half.map(|h| h * SHAPE_SPARE),
            cells: even.cells.clone(),
        }
    }

    pub fn cell(&self, n: [usize; 2], x: usize, y: usize) -> &Cell {
        &self.cells[(shape_offset(n[1]) + y) * SHAPE_ROW + shape_offset(n[0]) + x]
    }

    pub fn rows(&self) -> Vec<[f32; 8]> {
        let row = |c: &Cell| {
            let ([r, g, b], [x, y], [xx, xy, yy]) = (c.rgb, c.at, c.blur);
            [r, g, b, x, y, xx, xy, yy]
        };
        self.cells.iter().map(row).collect()
    }

    pub fn pos(&self, at: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|k| self.mid[k] + at[k] * self.half[k])
    }

    pub fn is_point(&self) -> bool {
        let whole = self.cells[SHAPE_CELLS - 1].blur;
        whole[0] * self.half[0] <= 0.0 && whole[2] * self.half[1] <= 0.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapedLight {
    pub light: FlareLight,
    pub shape: LightShape,
}

impl From<FlareLight> for ShapedLight {
    fn from(light: FlareLight) -> Self {
        Self {
            light,
            shape: LightShape::rectangle(light.pos, light.extent),
        }
    }
}

impl From<&FlareLight> for ShapedLight {
    fn from(light: &FlareLight) -> Self {
        Self::from(*light)
    }
}

impl From<&ShapedLight> for ShapedLight {
    fn from(light: &ShapedLight) -> Self {
        light.clone()
    }
}
