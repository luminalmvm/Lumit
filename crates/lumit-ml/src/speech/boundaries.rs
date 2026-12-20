use super::align::Timed;

pub(super) fn locate(
    scores: &[f32],
    classes: usize,
    blank: usize,
    words: &[(String, Vec<usize>)],
    stride: usize,
    edges: Option<&[f32]>,
    samples: usize,
) -> Option<Vec<Timed>> {
    let labels: Vec<_> = words.iter().flat_map(|w| w.1.iter().copied()).collect();
    let frames = scores.len().checked_div(classes)?;
    if labels.is_empty()
        || words.iter().any(|w| w.1.is_empty())
        || blank >= classes
        || labels.iter().any(|&v| v >= classes || v == blank)
    {
        return None;
    }
    let needed = labels.len() + labels.windows(2).filter(|w| w[0] == w[1]).count();
    let split = if needed <= frames { 1 } else { 2 };
    let count = frames * split;
    if needed > count || count > 2048 {
        return None;
    }
    let width = 2 * labels.len() + 1;
    let mut trace = vec![0u8; width * count];
    let mut costs = vec![f32::NEG_INFINITY; width];
    costs[0] = 0.;
    let token = |i: usize| {
        if i.is_multiple_of(2) {
            blank
        } else {
            labels[i / 2]
        }
    };
    for (frame, row) in trace.chunks_exact_mut(width).enumerate() {
        let offset = frame / split * classes;
        for i in (0..width.min(2 * frame + 3)).rev() {
            let mut best = i;
            if i >= 1 && costs[i - 1] > costs[best] {
                best = i - 1;
            }
            if i >= 3 && i % 2 == 1 && token(i) != token(i - 2) && costs[i - 2] > costs[best] {
                best = i - 2;
            }
            costs[i] = costs[best] + scores[offset + token(i)];
            row[i] = (i - best) as u8;
        }
    }
    let mut at = width - 1;
    if costs[at - 1] > costs[at] {
        at -= 1;
    }
    if !costs[at].is_finite() {
        return None;
    }
    let mut spans = vec![(usize::MAX, 0usize, 0f32); labels.len()];
    for frame in (0..count).rev() {
        if at % 2 == 1 {
            let span = &mut spans[at / 2];
            span.0 = frame;
            span.1 = span.1.max(frame + 1);
            let offset = frame / split * classes;
            let evidence = scores[offset + token(at)] - scores[offset + blank];
            span.2 = span.2.max(1. / (1. + (-evidence).exp()));
        }
        at -= usize::from(trace[frame * width + at]);
    }
    let mut raw = Vec::new();
    let mut probs = Vec::new();
    let mut i = 0;
    for (_, ids) in words {
        let j = i + ids.len();
        let a = spans.get(i)?.0;
        if a == usize::MAX {
            return None;
        }
        raw.extend([a * stride / split, spans[j - 1].1 * stride / split]);
        probs.push(spans[i..j].iter().map(|s| s.2).sum::<f32>() / ids.len() as f32);
        i = j;
    }
    let times = match edges {
        Some(e) => refine(e, &raw).unwrap_or(raw),
        None => raw,
    };
    let mut result = Vec::with_capacity(words.len());
    for (((text, _), pair), probability) in words.iter().zip(times.chunks_exact(2)).zip(probs) {
        let start = pair[0] * 160;
        let end = (pair[1] * 160).min(samples);
        if start >= end {
            return None;
        }
        result.push(Timed {
            text: text.clone(),
            start: start as f64 / 16000.,
            end: end as f64 / 16000.,
            probability,
        });
    }
    Some(result)
}

pub(super) fn refine(edges: &[f32], raw: &[usize]) -> Option<Vec<usize>> {
    let n = edges.len() / 2;
    if n == 0 || raw.is_empty() || raw.len() > 2 * n || n > 3600 {
        return None;
    }
    let mut prev = vec![0f32; n + 1];
    let mut back = Vec::with_capacity(raw.len());
    for (i, &centre) in raw.iter().enumerate() {
        let lo = centre.saturating_sub(48);
        let hi = (centre + 48).min(n);
        if lo > hi {
            return None;
        }
        let mut next = vec![f32::NEG_INFINITY; n + 1];
        let mut source = Vec::with_capacity(hi - lo + 1);
        let mut best = 0;
        let mut cursor = 0;
        let gap = if i % 2 == 1 { 6 } else { 0 };
        for t in lo..=hi {
            while cursor + gap <= t {
                if prev[cursor] >= prev[best] {
                    best = cursor
                }
                cursor += 1;
            }
            source.push(best);
            if t >= gap {
                let x = edges[t.min(n - 1) * 2 + i % 2];
                let score = x.min(0.) - (-x.abs()).exp().ln_1p();
                next[t] = prev[best] + score - 0.05 * t.abs_diff(centre) as f32;
            }
        }
        prev = next;
        back.push((lo, source));
    }
    let mut at = (0..=n).rev().max_by(|&a, &b| prev[a].total_cmp(&prev[b]))?;
    if !prev[at].is_finite() {
        return None;
    }
    let mut times = vec![0; raw.len()];
    for (i, (lo, source)) in back.iter().enumerate().rev() {
        times[i] = at;
        at = *source.get(at.checked_sub(*lo)?)?;
    }
    Some(times)
}
