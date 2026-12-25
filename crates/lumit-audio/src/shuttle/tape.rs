use super::{Cursor, Source};

const BLOCK: usize = 128;
const LOBES: usize = 6;

pub(super) struct Tape {
    input: Vec<f32>,
    filters: Vec<Vec<f32>>,
    origin: usize,
    index: usize,
}

impl Tape {
    pub(super) fn new() -> Self {
        let filters = (0..=32)
            .map(|stride| {
                if stride <= 1 {
                    return vec![1.0];
                }
                let half = LOBES * stride;
                let mut kernel: Vec<f32> = (0..=2 * half)
                    .map(|i| {
                        let x = std::f32::consts::PI * i.abs_diff(half) as f32;
                        let a = 0.9 * x / stride as f32;
                        let sinc = if i == half { 1.0 } else { a.sin() / a };
                        sinc * (0.5 + 0.5 * (x / half as f32).cos())
                    })
                    .collect();
                let gain: f32 = kernel.iter().sum();
                for w in &mut kernel {
                    *w /= gain;
                }
                kernel
            })
            .collect();
        Self {
            filters,
            input: vec![0.0; ((BLOCK + 2 * LOBES) * 32 + 2) * 2],
            origin: 0,
            index: BLOCK,
        }
    }

    pub(super) fn reset(&mut self) {
        self.index = BLOCK;
    }

    pub(super) fn next(&mut self, source: &mut Source<'_>, c: Cursor) -> [f32; 2] {
        let stride = c.percent.unsigned_abs().div_ceil(100) as usize;
        let kernel = &self.filters[stride];
        let at = c.at();
        if self.index == BLOCK {
            self.origin = at;
            let start = at as i64 - (kernel.len() / 2) as i64 * i64::from(c.percent.signum());
            let len = (BLOCK - 1) * stride + kernel.len() + 1;
            source.read(start, c.percent < 0, &mut self.input[..len * 2]);
            self.index = 0;
        }
        let offset = self.origin.abs_diff(at) * 2;
        self.index += 1;
        let mix = c.ticks.abs_diff(at as u64 * 100) as f32 * 0.01;
        let mut pair = [0.0; 2];
        for (frame, weight) in self.input[offset..].windows(4).step_by(2).zip(kernel) {
            pair[0] += (frame[0] + mix * (frame[2] - frame[0])) * weight;
            pair[1] += (frame[1] + mix * (frame[3] - frame[1])) * weight;
        }
        pair
    }
}
