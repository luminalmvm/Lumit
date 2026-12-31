use super::{closed::draw, PointsStream, Projection};
use rayon::prelude::*;

const PLACE_U: u32 = 0;
const PLACE_V: u32 = 1;
const NEXT_ACROSS: u32 = 0xC13F_A9A9;
const NEXT_DOWN: u32 = 0x91E1_0DA5;

pub(crate) struct Throw {
    pub seed: u32,
    pub count: usize,
    pub cap: usize,
    pub size: f32,
    pub colour: [f32; 4],
}

impl Throw {
    pub(crate) fn over(
        &self,
        frame: [f32; 4],
        (w, h): (u32, u32),
        px_scale: f32,
        projection: Projection,
    ) -> PointsStream {
        let [left, top] = projection.apply([0.0; 3]).0.map(f32::round);
        let (position, id): (Vec<_>, Vec<_>) = self
            .places(frame, [w as f32, h as f32])
            .map(|([x, y, z], id)| ([x - left, y - top, z], id))
            .unzip();
        let n = id.len();
        let a = self.colour[3];
        let colour = [
            self.colour[0] * a,
            self.colour[1] * a,
            self.colour[2] * a,
            a,
        ];
        PointsStream {
            position,
            speed: vec![[0.0; 3]; n],
            age: vec![0.0; n],
            life: vec![1.0; n],
            size: vec![self.size.max(0.0); n],
            rotation: vec![0.0; n],
            colour: vec![colour; n],
            id,
            projection,
            px_scale,
            ..PointsStream::default()
        }
    }

    fn places(
        &self,
        [x, y, fw, fh]: [f32; 4],
        [w, h]: [f32; 2],
    ) -> impl Iterator<Item = ([f32; 3], u64)> {
        let mut out = Vec::new();
        let tiles = |room: f32, side: f32| (room / side).ceil().max(0.0) as i32;
        let [left, right] = [tiles(x, fw), tiles(w - x - fw, fw)];
        let [up, down] = [tiles(y, fh), tiles(h - y - fh, fh)];
        for ring in 0..=left.max(right).max(up).max(down) {
            if self.count == 0 || out.len() >= self.cap {
                break;
            }
            for row in (-ring).max(-up)..=ring.min(down) {
                let step = if row.abs() == ring { 1 } else { ring * 2 };
                for column in (-ring..=ring).step_by(step.max(1) as usize) {
                    if column < -left || column > right || out.len() >= self.cap {
                        continue;
                    }
                    let first = (column as u32)
                        .wrapping_mul(NEXT_ACROSS)
                        .wrapping_add((row as u32).wrapping_mul(NEXT_DOWN));
                    let place = |i: u32| {
                        let id = u64::from(first.wrapping_add(i));
                        let at = [
                            x + (column as f32 + draw(self.seed, id, PLACE_U)) * fw,
                            y + (row as f32 + draw(self.seed, id, PLACE_V)) * fh,
                            0.0,
                        ];
                        let inside = at[0] >= 0.0 && at[1] >= 0.0 && at[0] < w && at[1] < h;
                        (ring == 0 || inside).then_some((at, id))
                    };
                    out.par_extend(
                        (0..self.count as u32)
                            .into_par_iter()
                            .with_min_len(2048)
                            .filter_map(place),
                    );
                }
            }
        }
        out.truncate(self.cap);
        out.into_iter()
    }
}
