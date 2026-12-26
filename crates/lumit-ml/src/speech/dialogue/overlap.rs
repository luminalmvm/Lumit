use super::{dot, top, File, MlError, Scores, Session, Voices, HOP};
use std::io::{Read, Seek, SeekFrom, Write};

#[derive(Debug)]
pub(super) struct Part {
    a: usize,
    b: usize,
    left: usize,
    len: usize,
    count: usize,
    offset: u64,
    order: Vec<usize>,
}
pub(super) fn ranges(p: &[Scores]) -> Vec<(usize, usize, usize)> {
    let mut ranges = vec![];
    let mut a = 0;
    while a < p.len() {
        let concurrent = |i: usize| p[i].iter().filter(|v| **v > 0.20).count();
        if concurrent(a) < 2 {
            a += 1;
            continue;
        }
        let mut b = a + 1;
        let mut n = 2;
        while b < p.len() && concurrent(b) > 1 {
            n = n.max(p[b].iter().filter(|v| **v > 0.45).count().min(5));
            b += 1;
        }
        if b - a >= 8 {
            let start = a.saturating_sub(15);
            let end = (b + 15).min(p.len());
            match ranges.last_mut() {
                Some((_, prev, k)) if *prev >= start => {
                    *prev = end;
                    *k = n.max(*k);
                }
                _ => ranges.push((start, end, n)),
            }
        }
        a = b;
    }
    ranges
        .into_iter()
        .flat_map(|(a, b, n)| (a..b).step_by(600).map(move |t| (t, (t + 600).min(b), n)))
        .collect()
}
fn resample(x: &[f32], up: usize, down: usize, n: usize) -> Vec<f32> {
    let cutoff = (up as f32 / down as f32).min(1.);
    let bank: Vec<Vec<_>> = (0..up)
        .map(|p| {
            (-16..=16)
                .map(|k| {
                    let dx = k as f32 - p as f32 / up as f32;
                    let rad = dx * std::f32::consts::PI;
                    if dx == 0. {
                        cutoff
                    } else {
                        (rad * cutoff).sin() / rad * (0.5 + 0.5 * (rad / 17.).cos())
                    }
                })
                .collect()
        })
        .collect();
    (0..n)
        .map(|i| {
            let t = i * down;
            bank[t % up]
                .iter()
                .enumerate()
                .map(|(k, w)| {
                    w * x
                        .get((t / up + k).wrapping_sub(16))
                        .copied()
                        .unwrap_or_default()
                })
                .sum()
        })
        .collect()
}
fn match_gain(stems: &mut [Vec<f32>], x: &[f32]) {
    let n = stems.len();
    let mut m = [[0f64; 6]; 5];
    for i in 0..n {
        for j in 0..n {
            m[i][j] = f64::from(dot(&stems[i], &stems[j]));
        }
        m[i][i] += 1e-6;
        m[i][n] = f64::from(dot(&stems[i], x));
    }
    for i in 0..n {
        let d = m[i][i];
        if d.abs() < 1e-12 {
            continue;
        }
        for value in &mut m[i][i..=n] {
            *value /= d;
        }
        let pivot = m[i];
        for (k, row) in m[..n].iter_mut().enumerate() {
            if k == i {
                continue;
            }
            let ratio = row[i];
            for (value, &coefficient) in row[i..=n].iter_mut().zip(&pivot[i..=n]) {
                *value -= ratio * coefficient;
            }
        }
    }
    for (i, s) in stems.iter_mut().enumerate() {
        for v in s {
            *v = (*v * m[i][n] as f32).clamp(-1., 1.);
        }
    }
}
fn io(_: std::io::Error) -> MlError {
    MlError::Invalid("Speaker scratch storage unavailable".into())
}
pub(super) fn separate(
    model: &mut Session,
    audio: &[f32],
    a: usize,
    b: usize,
    count: usize,
    scratch: &mut Option<File>,
) -> Result<Part, MlError> {
    let left = a.saturating_sub(100);
    let mix = &audio[left * HOP..((b + 100) * HOP).min(audio.len())];
    let mut data = if count == 2 {
        resample(mix, 11, 10, (mix.len() * 11).div_ceil(10))
    } else {
        mix.to_vec()
    };
    data.resize(data.len().max(16000).next_multiple_of(160), 0.);
    let result = model.run(&[
        ("wave", &[1, data.len()], &data),
        ("speakers", &[1], &[count as f32]),
    ])?;
    let (_, _, tracks) = result
        .first()
        .filter(|x| x.2.len() == count * data.len() && x.2.iter().all(|v| v.is_finite()))
        .ok_or(MlError::ShapeMismatch)?;
    let mut stems: Vec<_> = tracks
        .chunks_exact(data.len())
        .map(|y| {
            if count == 2 {
                resample(y, 10, 11, mix.len())
            } else {
                y[..mix.len()].to_vec()
            }
        })
        .collect();
    match_gain(&mut stems, mix);
    if scratch.is_none() {
        *scratch = Some(tempfile::tempfile().map_err(io)?);
    }
    let file = scratch.as_mut().ok_or(MlError::ShapeMismatch)?;
    let offset = file.stream_position().map_err(io)?;
    for stem in &stems {
        let bytes: Vec<_> = stem.iter().flat_map(|v| v.to_le_bytes()).collect();
        file.write_all(&bytes).map_err(io)?;
    }
    Ok(Part {
        a,
        b,
        left,
        len: mix.len(),
        count,
        offset,
        order: vec![],
    })
}
impl Part {
    fn read(&self, scratch: &mut Option<File>) -> Result<Vec<Vec<f32>>, MlError> {
        let file = scratch.as_mut().ok_or(MlError::ShapeMismatch)?;
        file.seek(SeekFrom::Start(self.offset)).map_err(io)?;
        let mut buffer = vec![0; self.len * 4];
        (0..self.count)
            .map(|_| {
                file.read_exact(&mut buffer).map_err(io)?;
                Ok(buffer
                    .chunks_exact(4)
                    .map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]]))
                    .collect())
            })
            .collect()
    }
    pub(super) fn assign(
        &mut self,
        model: &mut Voices,
        refs: &mut [Vec<f32>; 8],
        p: &[Scores],
        scratch: &mut Option<File>,
    ) -> Result<(), MlError> {
        let stems = self.read(scratch)?;
        let prints = model.fingerprints(&stems.iter().map(Vec::as_slice).collect::<Vec<_>>())?;
        let mut speakers: [usize; 8] = std::array::from_fn(|i| i);
        let mut strength = [0f32; 8];
        for frame in &p[self.a..self.b] {
            for (slot, x) in strength.iter_mut().zip(frame) {
                *slot += x;
            }
        }
        speakers.sort_by(|&a, &b| strength[b].total_cmp(&strength[a]));
        let mut score = vec![vec![0.; self.count]; self.count];
        for (j, &who) in speakers[..self.count].iter().enumerate() {
            for (i, stem) in stems.iter().enumerate() {
                let mut energy = 0.;
                let mut weight = 0.;
                for (frame, x) in p[self.left..].iter().zip(stem.chunks(HOP)) {
                    let power = dot(x, x) / x.len() as f32;
                    energy += (power + 1e-9).ln() * frame[who];
                    weight += frame[who];
                }
                score[i][j] = dot(&prints[i], &refs[who]) + 0.07 * energy / weight.max(1.);
            }
        }
        let mut best = (f32::NEG_INFINITY, vec![]);
        assign(&score, &mut vec![], 0., &mut best);
        self.order = best.1.iter().map(|&j| speakers[j]).collect();
        for (&id, embedding) in self.order.iter().zip(prints) {
            if refs[id].is_empty() {
                refs[id] = embedding;
            }
        }
        Ok(())
    }
}
fn assign(score: &[Vec<f32>], path: &mut Vec<usize>, sum: f32, best: &mut (f32, Vec<usize>)) {
    if path.len() == score.len() {
        if sum > best.0 {
            *best = (sum, path.clone());
        }
        return;
    }
    for j in 0..score.len() {
        if !path.contains(&j) {
            let next = sum + score[path.len()][j];
            path.push(j);
            assign(score, path, next, best);
            path.pop();
        }
    }
}
pub(super) fn mix(
    audio: &[f32],
    p: &[Scores],
    parts: &[Part],
    scratch: &mut Option<File>,
) -> Result<[Vec<f32>; 8], MlError> {
    let mut out: [Vec<f32>; 8] = std::array::from_fn(|_| vec![0.; audio.len()]);
    let mut owner = Vec::with_capacity(p.len());
    for (i, frame) in p.iter().enumerate() {
        let mut who = top(frame);
        if frame[who] < 0.12 {
            let mut closest = None;
            for d in 1..=20 {
                for t in [i.wrapping_sub(d), i + d] {
                    if let Some(row) = p.get(t) {
                        let j = top(row);
                        if row[j] > 0.12 {
                            closest = Some(j);
                            break;
                        }
                    }
                }
                if closest.is_some() {
                    break;
                }
            }
            who = closest.unwrap_or(8);
        }
        owner.push(who);
    }
    for (i, chunk) in audio.chunks(HOP).enumerate() {
        if let Some(y) = out.get_mut(owner[i]) {
            for (k, v) in chunk.iter().enumerate() {
                let gain = if i > 0 && owner[i - 1] != owner[i] {
                    k as f32 / HOP as f32
                } else if owner.get(i + 1).is_some_and(|&j| j != owner[i]) {
                    (HOP - k) as f32 / HOP as f32
                } else {
                    1.
                };
                y[i * HOP + k] = v * gain;
            }
        }
    }
    for part in parts {
        let stems = part.read(scratch)?;
        for t in part.a * HOP..(part.b * HOP).min(audio.len()) {
            let gain = ((t - part.a * HOP).min(part.b * HOP - t) as f32 / (3 * HOP) as f32).min(1.);
            for y in &mut out {
                y[t] *= 1. - gain;
            }
            for (&id, stem) in part.order.iter().zip(&stems) {
                out[id][t] += stem[t - part.left * HOP] * gain;
            }
        }
    }
    Ok(out)
}
