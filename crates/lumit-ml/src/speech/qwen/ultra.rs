use super::{Feed, MlError, Model, Place};
use crate::speech::timing::Boundary;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

impl Model {
    pub(in crate::speech) fn align(
        &mut self,
        audio: &[f32],
        words: &[&str],
    ) -> Result<Vec<Boundary>, MlError> {
        let stamp = self.prompt.stamp.ok_or(MlError::PackUnreadable)?;
        let prefix = self.prompt.prefix.clone();
        let mut suffix = self.prompt.suffix.clone();
        let mut slots = Vec::with_capacity(words.len() * 2);
        for word in words {
            let text: String = word
                .nfkc()
                .filter(|c| c.is_alphanumeric() || is_combining_mark(*c) || *c == '\'')
                .collect();
            if text.is_empty() || text.len() > 512 {
                return Err(MlError::ShapeMismatch);
            }
            suffix.extend(self.tokens.encode(&text).into_iter().map(i64::from));
            for _ in 0..2 {
                slots.push((prefix.len() + suffix.len()) as i64);
                suffix.push(stamp);
            }
        }
        let (encoded, frames) = self.encode(audio)?;
        for p in &mut slots {
            *p += frames as i64
        }
        let (result, hidden, _) =
            self.decode(&prefix, Some((&encoded, frames)), &suffix, None, &slots)?;
        let (shape, logits) = result.read()?;
        let n = slots.len();
        if shape.len() != 2 || shape[0] != n || shape[1] == 0 {
            return Err(MlError::ShapeMismatch);
        }
        let mut centers = Vec::with_capacity(n);
        for row in logits.chunks_exact(shape[1]) {
            let (index, score) = row
                .iter()
                .take(audio.len() / 1280 + 1)
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .ok_or(MlError::ShapeMismatch)?;
            if !score.is_finite() {
                return Err(MlError::ShapeMismatch);
            }
            centers.push(index as i64 * 1280);
        }
        order(&mut centers);
        let mut result = self
            .boundary
            .as_mut()
            .ok_or(MlError::PackUnreadable)?
            .bound(
                &[
                    ("samples", Feed::F32(&[audio.len()], audio)),
                    ("centers", Feed::I64(&[n], &centers)),
                    ("hidden", Feed::Held(&hidden)),
                ],
                &[("offsets", Place::Host)],
            )?;
        let output = result.pop().ok_or(MlError::ShapeMismatch)?;
        let (_, offsets) = output.read()?;
        if offsets.len() != n || !offsets.iter().all(|v| v.is_finite()) {
            return Err(MlError::ShapeMismatch);
        }
        let min = 160.min(audio.len() / words.len());
        let points: Vec<_> = centers
            .iter()
            .zip(offsets)
            .map(|(&x, &d)| (x as f32 + 16. * d).round().clamp(0., audio.len() as f32) as usize)
            .collect();
        let mut out: Vec<Boundary> = Vec::with_capacity(words.len());
        for (i, pair) in points.chunks_exact(2).enumerate() {
            let limit = audio.len() - (words.len() - 1 - i) * min;
            let mut start = pair[0].min(limit - min);
            let mut end = pair[1].min(limit);
            if end < start + min {
                start = ((start + end) / 2).saturating_sub(min / 2).min(limit - min);
                end = start + min;
            }
            if let Some(last) = out.last_mut().filter(|b| b.end > start) {
                start = ((last.end + start) / 2).max(last.start + min);
                last.end = start;
                end = end.max(start + min);
            }
            out.push(Boundary {
                start,
                end,
                confidence: 1.,
                wildcard: false,
            });
        }
        Ok(out)
    }
}

fn order(points: &mut [i64]) {
    let n = points.len();
    if n == 0 {
        return;
    }
    let mut depth = vec![1; n];
    let mut parent = vec![n; n];
    let mut longest = 0;
    for i in 0..n {
        for j in 0..i {
            if points[j] <= points[i] && depth[j] + 1 > depth[i] {
                depth[i] = depth[j] + 1;
                parent[i] = j;
            }
        }
        if depth[i] > depth[longest] {
            longest = i
        }
    }
    let mut right = n;
    let mut left = longest;
    while left < n {
        let count = right - left - 1;
        let a = points[left];
        let b = points.get(right).copied().unwrap_or(a);
        for k in 1..=count {
            points[left + k] = if count <= 2 {
                if k * 2 > count + 1 {
                    b
                } else {
                    a
                }
            } else {
                a + (b - a) * k as i64 / (count + 1) as i64
            };
        }
        right = left;
        left = parent[left];
    }
    if let Some(&v) = points.get(right) {
        points[..right].fill(v)
    }
}
