use super::MlError;
use realfft::RealFftPlanner;
use std::path::Path;

const BINS: usize = 257;
const MARGIN: usize = 64;
type Bank = Vec<Vec<(usize, f32)>>;

#[derive(Debug)]
pub(in crate::speech) struct Filters {
    windows: [Vec<f32>; 2],
    banks: [Bank; 2],
    pub mean: Vec<f32>,
    pub std: Vec<f32>,
    pub dense_mean: Vec<f32>,
    pub dense_std: Vec<f32>,
}

pub(in crate::speech) struct Features {
    pub frames: usize,
    pub mel: Vec<f32>,
    pub ticks: usize,
    pub samples: usize,
    local: Vec<[f32; 91]>,
}

impl Filters {
    pub fn load(path: &Path) -> Result<Self, MlError> {
        let file =
            std::fs::File::open(path.join("features.bin")).map_err(|_| MlError::PackUnreadable)?;
        const COUNT: usize = 800 + BINS * (128 + 80) + 2 * (91 + 80);
        let mut bytes = vec![0; COUNT * 4];
        std::io::Read::read_exact(&mut &file, &mut bytes).map_err(|_| MlError::PackUnreadable)?;
        let mut data = bytes
            .chunks_exact(4)
            .map(|a| f32::from_le_bytes([a[0], a[1], a[2], a[3]]));
        if !data.clone().all(f32::is_finite) {
            return Err(MlError::PackUnreadable);
        }
        let mut take = |n| data.by_ref().take(n).collect::<Vec<_>>();
        let bank = |b: Vec<f32>| {
            b.chunks_exact(BINS)
                .map(|row| {
                    row.iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, x)| *x != 0.)
                        .collect()
                })
                .collect::<Bank>()
        };
        let win = take(400);
        let first = bank(take(128 * BINS));
        let filters = Self {
            windows: [win, take(400)],
            banks: [first, bank(take(80 * BINS))],
            mean: take(91),
            std: take(91),
            dense_mean: take(80),
            dense_std: take(80),
        };
        if filters
            .std
            .iter()
            .chain(&filters.dense_std)
            .any(|&v| v <= 0.)
        {
            return Err(MlError::PackUnreadable);
        }
        Ok(filters)
    }

    pub fn analyse(&self, audio: &[f32]) -> Result<Features, MlError> {
        let samples = audio.len();
        let ticks = samples.div_ceil(160);
        let len = samples / 160;
        let frames = len.next_multiple_of(8);
        let mut mel = vec![0.; 128 * frames];
        let mut local = vec![[0.; 91]; ticks + 2 * MARGIN + 1];
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(512);
        let mut input = fft.make_input_vec();
        let mut out = fft.make_output_vec();
        let mut scratch = fft.make_scratch_vec();
        let mut previous = [0.; BINS];
        let mut prior_log = [0.; BINS];
        let mut power = [0.; BINS];
        for (stream, window) in self.windows.iter().enumerate() {
            let (margin, count) = if stream == 0 {
                (0, len)
            } else {
                (MARGIN, local.len())
            };
            for t in 0..count {
                let from = (t as isize - margin as isize) * 160 - 200;
                input.fill(0.);
                let mut energy = 0.;
                for (i, &w) in window.iter().enumerate() {
                    let pos = (from + i as isize) as usize;
                    if let Some(&v) = audio.get(pos) {
                        let x = if stream == 0 && pos > 0 {
                            v - 0.97 * audio[pos - 1]
                        } else {
                            v
                        };
                        input[i] = w * x;
                        energy += input[i] * input[i];
                    }
                }
                fft.process_with_scratch(&mut input, &mut out, &mut scratch)
                    .map_err(|_| MlError::ShapeMismatch)?;
                let mut mag = [0.; BINS];
                for (i, c) in out.iter().enumerate() {
                    mag[i] = c.norm();
                    power[i] = mag[i] * mag[i];
                }
                for (i, row) in self.banks[stream].iter().enumerate() {
                    let sum = row.iter().map(|&(k, w)| power[k] * w).sum::<f32>();
                    if stream == 0 {
                        mel[i * frames + t] = (sum + 5.960_464_5e-8).ln()
                    } else {
                        local[t][i] = sum.max(1e-6).ln()
                    }
                }
                if stream == 0 {
                    continue;
                }
                local[t][80] = 0.5 * (energy / 400. + 1e-6).ln();
                let mut log = mag.map(|a| a.max(1e-6).ln());
                let mean = log.iter().sum::<f32>() / BINS as f32;
                for v in &mut log {
                    *v -= mean
                }
                if t > 0 {
                    local[t][81] = local[t][80] - local[t - 1][80];
                    local[t][82] = mag
                        .iter()
                        .zip(previous)
                        .map(|(x, y)| (x - y).max(0.))
                        .sum::<f32>()
                        / (previous.iter().sum::<f32>() + 1e-6);
                    for b in 0..4 {
                        let left = 1 + b * 64;
                        let change = (left..left + 64)
                            .map(|k| (log[k] - prior_log[k]).abs())
                            .sum::<f32>()
                            / 64.;
                        local[t][83 + b] = change;
                        local[t - 1][87 + b] = change;
                    }
                }
                prior_log = log;
                previous = mag;
            }
        }
        for row in mel.chunks_exact_mut(frames) {
            let vals = &mut row[..len];
            let base = vals[0];
            let mean = base + vals.iter().map(|x| x - base).sum::<f32>() / len as f32;
            let std = (vals.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / (len - 1) as f32)
                .sqrt()
                + 1e-5;
            for x in vals {
                *x = (*x - mean) / std;
            }
        }
        Ok(Features {
            frames,
            mel,
            ticks,
            samples,
            local,
        })
    }
}
impl Features {
    pub fn frame(&self, tick: i32) -> [f32; 91] {
        self.local[(tick + MARGIN as i32).clamp(0, self.local.len() as i32 - 1) as usize]
    }
}
