use super::{
    heads::{values, Dense},
    Feed, MlError, Session,
};

fn moments(row: &mut [f32], valid: &[bool], time: &[f32], origin: f32) -> [f32; 4] {
    let max = row
        .iter()
        .zip(valid)
        .filter_map(|(&x, &ok)| ok.then_some(x))
        .fold(f32::NEG_INFINITY, f32::max);
    let mut total = 0.;
    let mut mean = 0.;
    for ((x, &ok), &t) in row.iter_mut().zip(valid).zip(time) {
        *x = if ok { (*x - max).clamp(-24., 0.) } else { -24. };
        if ok {
            let p = x.exp();
            total += p;
            mean += p * (t - origin) / 100.;
        }
    }
    mean /= total;
    let mut var = 0.;
    let mut entropy = 0.;
    for ((x, &ok), &t) in row.iter().zip(valid).zip(time) {
        if ok {
            let p = x.exp() / total;
            var += p * ((t - origin) / 100. - mean).powi(2);
            entropy -= p * p.max(1e-12).ln();
        }
    }
    [
        mean,
        var.sqrt(),
        entropy / (row.len() as f32).ln(),
        1. / total,
    ]
}

pub(super) fn project(starts: &[f32], raw: &[[i32; 2]], duration: f32) -> Vec<[f32; 2]> {
    let n = starts.len();
    let min = (duration / n as f32).min(10.);
    let mut fixed: Vec<_> = starts
        .iter()
        .zip(raw)
        .map(|(&s, r)| [s, r[1] as f32 * 10.])
        .collect();
    for i in 1..n {
        if fixed[i - 1][1] > fixed[i][0] {
            let cut = fixed[i][0].max(fixed[i - 1][0] + min);
            if cut > fixed[i][0] {
                fixed[i][0] = cut;
                fixed[i][1] = fixed[i][1].max(cut + min);
            }
            fixed[i - 1][1] = cut;
        }
    }
    let mut cursor = 0.;
    for (i, pair) in fixed.iter_mut().enumerate() {
        let latest = duration - min * (n - i - 1) as f32;
        pair[0] = pair[0].max(cursor).min(latest - min);
        pair[1] = pair[1].max(pair[0] + min).min(latest);
        cursor = pair[1];
    }
    fixed
}

pub(super) fn fuse(
    session: &mut Session,
    dense: &Dense,
    raw: &[[i32; 2]],
    mut logits: Vec<f32>,
    duration: f32,
    fixed: Option<&[[f32; 2]]>,
) -> Result<Vec<f32>, MlError> {
    let n = raw.len();
    let edge = usize::from(fixed.is_some());
    let (width, offset) = if edge == 0 { (33, 16) } else { (61, 12) };
    let mut extra = Vec::with_capacity(n * width);
    let mut t = Vec::with_capacity(n * width);
    let mut mask = Vec::with_capacity(n * width);
    let mut bad = Vec::with_capacity(n);
    let mut fallback = Vec::with_capacity(n);
    let mut lo = Vec::with_capacity(n);
    let mut hi = Vec::with_capacity(n);
    let mut z = Vec::with_capacity(n * 15);
    for (i, pair) in raw.iter().enumerate() {
        let center = pair[edge];
        let (a, b, base) = match fixed {
            Some(f) => (
                (f[i][0] + 10.).min(f[i][1]),
                f.get(i + 1).map_or(duration, |w| w[0]),
                f[i][1],
            ),
            None => (0., duration, center as f32 * 10.),
        };
        if a > b {
            return Err(MlError::ShapeMismatch);
        }
        lo.push(a);
        hi.push(b);
        fallback.push(base);
        let mut count = 0;
        for j in 0..width {
            let dt = j as i32 - offset;
            let tick = center + dt;
            let ms = tick as f32 * 10.;
            let valid = if edge == 0 {
                dt.abs() <= 10 && ms >= 0. && ms < duration
            } else {
                ms >= a && ms <= b
            };
            count += usize::from(valid);
            mask.push(valid);
            t.push(ms);
            extra.push(dense.at(i, edge, tick));
        }
        let start = i * width;
        bad.push(count == 0);
        if count == 0 {
            if edge == 0 {
                return Err(MlError::ShapeMismatch);
            }
            mask[start] = true;
        }
        let origin = center as f32 * 10. + 140. * edge as f32;
        z.extend(moments(
            &mut logits[start..start + width],
            &mask[start..],
            &t[start..],
            origin,
        ));
        z.extend(moments(
            &mut extra[start..],
            &mask[start..],
            &t[start..],
            origin,
        ));
        z.extend([0.; 4]);
        z.extend([
            ((b - a) / 500.).clamp(0., 4.),
            ((pair[1] - pair[0]) as f32 / 50.).clamp(0., 4.),
            count.max(1) as f32 / width as f32,
        ]);
    }
    let mut result = values(
        session,
        &[
            ("x0", Feed::F32(&[n, 15], &z)),
            ("x1", Feed::F32(&[n, width], &logits)),
            ("x2", Feed::F32(&[n, width], &extra)),
            ("x3", Feed::Bool(&[n, width], &mask)),
            ("x4", Feed::F32(&[n, width], &t)),
            ("x5", Feed::Bool(&[n], &bad)),
            ("x6", Feed::F32(&[n], &fallback)),
            ("x7", Feed::F32(&[n], &lo)),
            ("x8", Feed::F32(&[n], &hi)),
        ],
        n,
    )?;
    for (i, v) in result.iter_mut().enumerate() {
        if *v < lo[i] - 0.01 || *v > hi[i] + 0.01 {
            return Err(MlError::ShapeMismatch);
        }
        *v = v.clamp(lo[i], hi[i]);
    }
    Ok(result)
}
