use super::{
    features::{Features, Filters},
    path::Tokens,
    Feed, MlError, Place, Session,
};
use std::ops::Range;

const WIDTH: usize = 1280;

fn bf(v: f32) -> f32 {
    half::bf16::from_f32(v).to_f32()
}
fn fp(v: f32) -> f32 {
    half::f16::from_f32(v).to_f32()
}

pub(super) struct Audio<'a> {
    pub features: &'a Features,
    pub filters: &'a Filters,
    pub tokens: &'a Tokens,
    pub scores: &'a [f32],
    pub hidden: Vec<f32>,
}
pub(super) struct Dense {
    shared: Vec<f32>,
    individual: Vec<f32>,
    ticks: usize,
    stride: usize,
}

pub(super) fn values(
    session: &mut Session,
    inputs: &[(&str, Feed<'_>)],
    len: usize,
) -> Result<Vec<f32>, MlError> {
    let out = session.bound(inputs, &[("out", Place::Host)])?;
    let (_, y) = out.first().ok_or(MlError::ShapeMismatch)?.read()?;
    if y.len() != len || !y.iter().all(|v| v.is_finite()) {
        return Err(MlError::ShapeMismatch);
    }
    Ok(y.to_vec())
}

impl Dense {
    pub fn at(&self, i: usize, edge: usize, tick: i32) -> f32 {
        let t = tick.clamp(0, self.ticks as i32 - 1) as usize;
        self.shared[2 * t + edge] + self.individual[(2 * i + edge) * self.stride + t]
    }

    pub fn bonus(&self, frames: usize, raw: &[[i32; 2]], start: &[f32]) -> Vec<f64> {
        let mut out = Vec::with_capacity(frames * raw.len());
        for (i, (word, row)) in raw.iter().zip(start.chunks_exact(33)).enumerate() {
            let valid = |t: i32| t >= 0 && t < self.ticks as i32;
            let peak = (-10..=10)
                .filter(|k| valid(word[0] + k))
                .map(|k| row[(16 + k) as usize])
                .fold(f32::NEG_INFINITY, f32::max);
            for t in 0..frames as i32 {
                let base = (-1..=1)
                    .map(|k| self.at(i, 0, t * 4 + k))
                    .fold(f32::NEG_INFINITY, f32::max);
                let d = t * 4 - word[0];
                let boost = if d.abs() <= 10 && valid(t * 4) {
                    (4. * ((row[(16 + d) as usize] - peak) as f64).exp()).ln_1p()
                } else {
                    0.
                };
                out.push((base as f64 + boost) * 0.5);
            }
        }
        out
    }
}

impl Audio<'_> {
    pub fn frames(&self) -> usize {
        self.hidden.len() / WIDTH
    }
    pub fn raw(&self, path: &[Range<usize>]) -> Vec<[i32; 2]> {
        self.tokens
            .spans
            .iter()
            .map(|w| [path[w.first].start as i32 * 4, path[w.last].end as i32 * 4])
            .collect()
    }
    pub fn pools(&self, path: &[Range<usize>]) -> Vec<f32> {
        let mut pools = vec![0.; self.tokens.spans.len() * WIDTH];
        for (word, pool) in self.tokens.spans.iter().zip(pools.chunks_exact_mut(WIDTH)) {
            let range = path[word.begin].start..path[word.last].end;
            for row in self.hidden[range.start * WIDTH..range.end * WIDTH].chunks_exact(WIDTH) {
                for (v, x) in pool.iter_mut().zip(row) {
                    *v += x;
                }
            }
            for v in pool {
                *v /= range.len() as f32
            }
        }
        pools
    }
    pub fn dense(&self, session: &mut Session, pools: &[f32]) -> Result<Dense, MlError> {
        let ticks = self.features.ticks;
        let n = ticks.next_multiple_of(4);
        let count = pools.len() / WIDTH;
        let mut x = vec![0.; n * 80];
        for t in 0..ticks {
            let row = self.features.frame(t as i32);
            for i in 0..80 {
                x[t * 80 + i] = bf(((fp(row[i]) - self.filters.dense_mean[i])
                    / self.filters.dense_std[i])
                    .clamp(-12., 12.));
            }
        }
        let mut h = self.hidden[..self.hidden.len().min(n / 4 * WIDTH)].to_vec();
        while h.len() < n / 4 * WIDTH {
            h.extend_from_within(h.len() - WIDTH..);
        }
        let mask: Vec<_> = (0..n).map(|i| i < ticks).collect();
        let ctx: Vec<_> = pools.iter().copied().map(bf).collect();
        let out = session.bound(
            &[
                ("x0", Feed::F32(&[1, n, 80], &x)),
                ("x1", Feed::F32(&[1, n / 4, WIDTH], &h)),
                ("x2", Feed::Bool(&[1, n], &mask)),
                ("x3", Feed::F32(&[1, count, WIDTH], &ctx)),
            ],
            &[("logits", Place::Host), ("scores", Place::Host)],
        )?;
        let [a, b] = out.as_slice() else {
            return Err(MlError::ShapeMismatch);
        };
        let (s, shared) = a.read()?;
        let (r, individual) = b.read()?;
        if s != [1, n, 2]
            || r != [1, count, 2, n]
            || !shared.iter().chain(individual).all(|x| x.is_finite())
        {
            return Err(MlError::ShapeMismatch);
        }
        Ok(Dense {
            shared: shared.to_vec(),
            individual: individual.to_vec(),
            ticks,
            stride: n,
        })
    }
    fn score(&self, t: usize, id: usize) -> f32 {
        self.scores[t * self.tokens.vocabulary.len() + id]
    }
    fn curve(&self, tick: i32, id: usize) -> f32 {
        if tick < 0 || tick > 4 * (self.frames() as i32 - 1) {
            0.
        } else {
            self.score((tick as usize + 2) / 4, id).exp()
        }
    }
    fn context(&self, pools: &[f32], raw: &[[i32; 2]], edge: usize) -> (Vec<f32>, Vec<bool>) {
        let n = raw.len();
        let mut v = vec![0.; n * 4 * WIDTH];
        let mut valid = vec![false; n * 4];
        for (i, r) in raw.iter().enumerate() {
            let anchor = (r[edge] as usize / 4).min(self.frames() - 1);
            for (slot, (data, index)) in [
                (&self.hidden[..], anchor),
                (pools, i),
                (pools, i.wrapping_sub(1)),
                (pools, i + 1),
            ]
            .into_iter()
            .enumerate()
            {
                if index >= data.len() / WIDTH {
                    continue;
                }
                let at = i * 4 + slot;
                valid[at] = true;
                for (a, b) in v[at * WIDTH..(at + 1) * WIDTH]
                    .iter_mut()
                    .zip(&data[index * WIDTH..])
                {
                    *a = fp(*b);
                }
            }
        }
        (v, valid)
    }
    fn local(
        &self,
        center: i32,
        from: i32,
        to: i32,
    ) -> impl Iterator<Item = (i32, [f32; 91], bool)> + '_ {
        (from..=to).map(move |k| {
            let t = center + k;
            let mut row = self.features.frame(t);
            if k == from {
                row[81..87].fill(0.)
            }
            if k == to {
                row[87..].fill(0.)
            }
            (t, row, t >= 0 && (t as usize) < self.features.ticks)
        })
    }

    pub fn start(
        &self,
        session: &mut Session,
        path: &[Range<usize>],
        pools: &[f32],
        raw: &[[i32; 2]],
    ) -> Result<Vec<f32>, MlError> {
        let n = raw.len();
        let mut x = Vec::with_capacity(n * 49 * 91);
        let (ctx, valid) = self.context(pools, raw, 0);
        let mut curves = Vec::with_capacity(n * 49 * 2);
        let mut mask = Vec::with_capacity(n * 49);
        let mut peaks = Vec::with_capacity(n);
        for (r, w) in raw.iter().zip(&self.tokens.spans) {
            let label = self.tokens.ids[w.first];
            let seg = &path[w.first];
            let peak = seg.clone().fold(seg.start, |p, k| {
                if self.score(k, label) > self.score(p, label) {
                    k
                } else {
                    p
                }
            });
            peaks.push(((peak - seg.start) as f32 * 0.25).min(2.));
            for (t, row, ok) in self.local(r[0], -24, 24) {
                for (j, a) in row.into_iter().enumerate() {
                    x.push(bf((bf(a) - self.filters.mean[j]) / self.filters.std[j]));
                }
                mask.push(ok);
                curves.extend([
                    fp(self.curve(t, self.tokens.blank)),
                    fp(self.curve(t, label)),
                ]);
            }
        }
        values(
            session,
            &[
                ("x0", Feed::F32(&[n, 49, 91], &x)),
                ("x1", Feed::F32(&[n, 4, WIDTH], &ctx)),
                ("x2", Feed::Bool(&[n, 4], &valid)),
                ("x3", Feed::F32(&[n, 49, 2], &curves)),
                ("x4", Feed::Bool(&[n, 49], &mask)),
                ("x5", Feed::F32(&[n], &peaks)),
            ],
            n * 33,
        )
    }
    pub fn end(
        &self,
        session: &mut Session,
        pools: &[f32],
        raw: &[[i32; 2]],
        fixed: &[[f32; 2]],
    ) -> Result<Vec<f32>, MlError> {
        let n = raw.len();
        let mut x = Vec::with_capacity(n * 77 * 98);
        let (ctx, _) = self.context(pools, raw, 1);
        let mut flux = Vec::with_capacity(n * 77);
        for (i, (r, w)) in raw.iter().zip(&self.tokens.spans).enumerate() {
            let next = self
                .tokens
                .spans
                .get(i + 1)
                .map_or(self.tokens.blank, |a| self.tokens.ids[a.first]);
            let upper = fixed
                .get(i + 1)
                .map_or(self.features.samples as f32 / 16., |v| v[0]);
            for (t, mut row, ok) in self.local(r[1], -20, 56) {
                flux.push(row[82]);
                row[82] = 0.;
                x.extend(row.map(fp));
                let ms = t as f32 * 10.;
                x.extend(
                    [
                        self.curve(t, self.tokens.blank),
                        self.curve(t, self.tokens.ids[w.last]),
                        self.curve(t, next),
                        (ms - fixed[i][0]).clamp(-1000., 1000.) / 500.,
                        (upper - ms).clamp(-1000., 1000.) / 500.,
                        (t - r[1]) as f32 / 50.,
                        f32::from(ok),
                    ]
                    .map(fp),
                );
            }
        }
        values(
            session,
            &[
                ("x0", Feed::F32(&[n, 77, 98], &x)),
                ("x1", Feed::F32(&[n, 4, WIDTH], &ctx)),
                ("x2", Feed::F32(&[n, 77], &flux)),
            ],
            n * 61,
        )
    }
}
