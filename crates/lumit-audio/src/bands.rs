use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

#[cfg(test)]
mod tests;

const LONG: usize = 4096;
const SHORT: usize = 2048;
pub const HOP: usize = 512;

const SPLIT_HZ: f64 = 320.0;
const PER_OCTAVE: f64 = 24.0;

pub const FLOOR_DB: f32 = -120.0;
const TOP_DB: f32 = 20.0;

struct Cell {
    long: bool,
    low: f64,
    high: f64,
}

pub struct BandSpectrogram {
    rate: u32,
    cells: Vec<Cell>,
    steps: usize,
    values: Vec<u16>,
}

fn pack(energy: f64) -> u16 {
    if energy <= 0.0 {
        return 0;
    }
    let db = 10.0 * energy.log10() as f32;
    let unit = ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0);
    (unit * f32::from(u16::MAX)).round() as u16
}

fn unpack(value: u16) -> f64 {
    if value == 0 {
        return 0.0;
    }
    let db = FLOOR_DB + f32::from(value) / f32::from(u16::MAX) * (TOP_DB - FLOOR_DB);
    10f64.powf(f64::from(db) / 10.0)
}

fn to_db(energy: f64) -> f32 {
    if energy <= 0.0 {
        FLOOR_DB
    } else {
        (10.0 * energy.log10() as f32).max(FLOOR_DB)
    }
}

fn cells(rate: u32) -> Vec<Cell> {
    let rate = f64::from(rate);
    let nyquist = rate / 2.0;
    let fine = rate / LONG as f64;
    let coarse = rate / SHORT as f64;
    let mut cells = Vec::new();
    let mut edge = fine * 0.5;
    while edge < SPLIT_HZ.min(nyquist) {
        cells.push(Cell {
            long: true,
            low: edge,
            high: edge + fine,
        });
        edge += fine;
    }
    let ratio = 2f64.powf(1.0 / PER_OCTAVE);
    while edge < nyquist {
        let high = (edge * ratio).max(edge + coarse).min(nyquist);
        cells.push(Cell {
            long: false,
            low: edge,
            high,
        });
        edge = high;
    }
    cells
}

struct Measure {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    norm: f64,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl Measure {
    fn new(planner: &mut RealFftPlanner<f32>, len: usize) -> Self {
        let fft = planner.plan_fft_forward(len);
        let window: Vec<f32> = (0..len)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / len as f32).cos())
            .collect();
        let power: f64 = window.iter().map(|w| f64::from(w * w)).sum();
        Self {
            norm: 4.0 / (len as f64 * power),
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            window,
        }
    }

    fn take(&mut self, samples: &[f32]) -> bool {
        for ((to, from), w) in self.input.iter_mut().zip(samples).zip(&self.window) {
            *to = from * w;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .is_ok()
    }

    fn between(&self, low: f64, high: f64, per_bin: f64) -> f64 {
        let first = (low / per_bin + 0.5).floor().max(0.0) as usize;
        let last = ((high / per_bin + 0.5).ceil() as usize).min(self.output.len());
        let bins = self.output.get(first..last).unwrap_or_default();
        bins.iter()
            .zip(first..)
            .map(|(c, k)| {
                let (a, b) = ((k as f64 - 0.5) * per_bin, (k as f64 + 0.5) * per_bin);
                let share = (b.min(high) - a.max(low)).max(0.0) / per_bin;
                f64::from(c.norm_sqr()) * self.norm * share
            })
            .sum()
    }
}

impl BandSpectrogram {
    #[must_use]
    pub fn analyse(mono: impl IntoIterator<Item = f32>, rate: u32) -> Self {
        let rate = rate.max(1);
        let cells = cells(rate);
        let mut planner = RealFftPlanner::<f32>::new();
        let mut long = Measure::new(&mut planner, LONG);
        let mut short = Measure::new(&mut planner, SHORT);
        let (fine, coarse) = (
            f64::from(rate) / LONG as f64,
            f64::from(rate) / SHORT as f64,
        );
        let mut values = Vec::new();
        let mut steps = 0;
        let mut frame = vec![0f32; LONG];
        let mut filled = LONG / 2;
        let mut heard = 0usize;
        let padded = mono
            .into_iter()
            .inspect(|_| heard += 1)
            .chain(std::iter::repeat_n(0.0, LONG / 2));
        for sample in padded {
            frame[filled] = sample;
            filled += 1;
            if filled < LONG {
                continue;
            }
            filled -= HOP;
            steps += 1;
            let middle = &frame[(LONG - SHORT) / 2..(LONG + SHORT) / 2];
            if frame.iter().all(|v| *v == 0.0) || !long.take(&frame) || !short.take(middle) {
                values.resize(steps * cells.len(), 0);
            } else {
                values.extend(cells.iter().map(|cell| {
                    pack(if cell.long {
                        long.between(cell.low, cell.high, fine)
                    } else {
                        short.between(cell.low, cell.high, coarse)
                    })
                }));
            }
            frame.copy_within(HOP.., 0);
        }
        if heard == 0 {
            steps = 0;
            values.clear();
        }
        values.shrink_to_fit();
        Self {
            rate,
            cells,
            steps,
            values,
        }
    }

    #[must_use]
    pub fn steps(&self) -> usize {
        self.steps
    }

    #[must_use]
    pub fn step_seconds(&self) -> f64 {
        HOP as f64 / f64::from(self.rate)
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        self.values.len() * std::mem::size_of::<u16>()
    }

    fn row(&self, step: usize) -> &[u16] {
        let n = self.cells.len();
        self.values.get(step * n..(step + 1) * n).unwrap_or(&[])
    }

    fn shares(&self, low: f64, high: f64) -> Vec<(usize, f64)> {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let over = c.high.min(high) - c.low.max(low);
                (over > 0.0).then(|| (i, over / (c.high - c.low)))
            })
            .collect()
    }

    fn sum(row: &[u16], shares: &[(usize, f64)]) -> f32 {
        let energy = shares
            .iter()
            .filter_map(|(i, share)| row.get(*i).map(|v| unpack(*v) * share))
            .sum();
        to_db(energy)
    }

    #[must_use]
    pub fn level_db(&self, step: usize, low: f64, high: f64) -> f32 {
        Self::sum(self.row(step), &self.shares(low, high))
    }

    #[must_use]
    pub fn track_db(&self, low: f64, high: f64) -> Vec<f32> {
        let shares = self.shares(low, high);
        (0..self.steps)
            .map(|step| Self::sum(self.row(step), &shares))
            .collect()
    }

    #[must_use]
    pub fn curve_db(&self, step: usize, points: usize, low: f64, high: f64) -> Vec<f32> {
        let row = self.row(step);
        let ratio = high.max(low + 1.0) / low.max(1.0);
        let at = |i: usize| low.max(1.0) * ratio.powf(i as f64 / points.max(1) as f64);
        (0..points)
            .map(|i| {
                let (from, to) = (at(i), at(i + 1));
                let loudest = self
                    .cells
                    .iter()
                    .zip(row)
                    .filter(|(c, _)| c.high > from && c.low < to)
                    .map(|(_, v)| *v)
                    .max()
                    .unwrap_or(0);
                to_db(unpack(loudest))
            })
            .collect()
    }
}
