use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::ops::Range;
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

pub struct Listener {
    grid: BandSpectrogram,
    long: Measure,
    short: Measure,
    frame: Vec<f32>,
    filled: usize,
    heard: bool,
}

impl Listener {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let mut planner = RealFftPlanner::<f32>::new();
        Self {
            grid: BandSpectrogram {
                rate,
                cells: cells(rate),
                steps: 0,
                values: Vec::new(),
            },
            long: Measure::new(&mut planner, LONG),
            short: Measure::new(&mut planner, SHORT),
            frame: vec![0f32; LONG],
            filled: LONG / 2,
            heard: false,
        }
    }

    pub fn hear(&mut self, mono: &[f32]) {
        self.heard |= !mono.is_empty();
        let mut rest = mono;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(LONG - self.filled));
            self.frame[self.filled..self.filled + now.len()].copy_from_slice(now);
            self.filled += now.len();
            rest = later;
            if self.filled == LONG {
                self.step();
            }
        }
    }

    fn step(&mut self) {
        let Self {
            grid, long, short, ..
        } = self;
        let rate = f64::from(grid.rate);
        let (fine, coarse) = (rate / LONG as f64, rate / SHORT as f64);
        grid.steps += 1;
        let middle = &self.frame[(LONG - SHORT) / 2..(LONG + SHORT) / 2];
        if self.frame.iter().all(|v| *v == 0.0) || !long.take(&self.frame) || !short.take(middle) {
            grid.values.resize(grid.steps * grid.cells.len(), 0);
        } else {
            grid.values.extend(grid.cells.iter().map(|cell| {
                pack(if cell.long {
                    long.between(cell.low, cell.high, fine)
                } else {
                    short.between(cell.low, cell.high, coarse)
                })
            }));
        }
        self.frame.copy_within(HOP.., 0);
        self.filled -= HOP;
    }

    #[must_use]
    pub fn finish(mut self) -> BandSpectrogram {
        if self.heard {
            self.hear(&[0.0; LONG / 2]);
        }
        self.grid.values.shrink_to_fit();
        self.grid
    }
}

impl BandSpectrogram {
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

    fn within(&self, low: f64, high: f64) -> Range<usize> {
        let first = self.cells.partition_point(|c| c.high <= low);
        let last = self.cells.partition_point(|c| c.low < high);
        first..last.max(first)
    }

    fn loudest(row: &[u16], cells: Range<usize>) -> f32 {
        let heard = row.get(cells).unwrap_or_default();
        to_db(unpack(heard.iter().copied().max().unwrap_or(0)))
    }

    #[must_use]
    pub fn level_db(&self, step: usize, low: f64, high: f64) -> f32 {
        Self::loudest(self.row(step), self.within(low, high))
    }

    #[must_use]
    pub fn track_db(&self, low: f64, high: f64) -> Vec<f32> {
        let cells = self.within(low, high);
        (0..self.steps)
            .map(|step| Self::loudest(self.row(step), cells.clone()))
            .collect()
    }

    #[must_use]
    pub fn curve_db(&self, step: usize, points: usize, low: f64, high: f64) -> Vec<f32> {
        let row = self.row(step);
        let ratio = high.max(low + 1.0) / low.max(1.0);
        let at = |i: usize| low.max(1.0) * ratio.powf(i as f64 / points.max(1) as f64);
        (0..points)
            .map(|i| Self::loudest(row, self.within(at(i), at(i + 1))))
            .collect()
    }
}
