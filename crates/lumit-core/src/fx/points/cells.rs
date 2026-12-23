use rayon::prelude::*;
use std::ops::Range;

pub(crate) struct Cells {
    order: Vec<u32>,
    keys: Vec<u64>,
    starts: Vec<u32>,
}

impl Cells {
    #[must_use]
    pub(crate) fn new(at: &[[f32; 2]], reach: f32) -> Self {
        let mut placed: Vec<(u64, u32)> = at
            .par_iter()
            .with_min_len(4096)
            .enumerate()
            .map(|(i, p)| (key_of(*p, reach), i as u32))
            .collect();
        placed.par_sort_unstable();
        let mut keys = Vec::new();
        let mut starts = Vec::new();
        for (slot, (key, _)) in placed.iter().enumerate() {
            if keys.last() != Some(key) {
                keys.push(*key);
                starts.push(slot as u32);
            }
        }
        starts.push(placed.len() as u32);
        Self {
            order: placed.into_iter().map(|(_, i)| i).collect(),
            keys,
            starts,
        }
    }

    #[must_use]
    pub(crate) fn order(&self) -> &[u32] {
        &self.order
    }

    #[must_use]
    pub(crate) fn around(&self, p: [f32; 2], reach: f32) -> [Range<usize>; 3] {
        let key = key_of(p, reach);
        let (x, y) = (key & u64::from(u32::MAX), key >> 32);
        let last = u64::from(u32::MAX);
        [
            y.checked_sub(1),
            Some(y),
            Some(y + 1).filter(|y| *y <= last),
        ]
        .map(|row| {
            let Some(row) = row else {
                return 0..0;
            };
            let low = (row << 32) | x.saturating_sub(1);
            let high = (row << 32) | (x + 1).min(last);
            let from = self.keys.partition_point(|k| *k < low);
            let held = self.keys.iter().skip(from).take_while(|k| **k <= high);
            let to = from + held.count();
            let slot = |cell: usize| self.starts.get(cell).map_or(0, |s| *s as usize);
            slot(from)..slot(to)
        })
    }
}

fn key_of(p: [f32; 2], reach: f32) -> u64 {
    let axis = |v: f32| {
        let c = (v / reach).floor();
        let c = if c.is_finite() {
            c.clamp(i32::MIN as f32, i32::MAX as f32) as i32
        } else {
            0
        };
        (i64::from(c) - i64::from(i32::MIN)) as u64
    };
    (axis(p[1]) << 32) | axis(p[0])
}
