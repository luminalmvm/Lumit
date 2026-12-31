#[must_use]
pub fn fewest(samples: &[(f64, Vec<f64>)], tolerance: &[f64]) -> Vec<bool> {
    let dims = tolerance.len();
    let last = samples.len().saturating_sub(1);
    let mut keep: Vec<bool> = (0..samples.len()).map(|n| n == 0 || n == last).collect();
    let mut stack = vec![(0usize, last)];
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let (Some((ti, vi)), Some((tj, vj))) = (samples.get(i), samples.get(j)) else {
            continue;
        };
        let mut worst = (0usize, 1.0f64);
        for (k, (tk, vk)) in samples.iter().enumerate().take(j).skip(i + 1) {
            let s = if tj > ti { (tk - ti) / (tj - ti) } else { 0.0 };
            for d in 0..dims {
                let (a, b, v) = (
                    vi.get(d).copied().unwrap_or(0.0),
                    vj.get(d).copied().unwrap_or(0.0),
                    vk.get(d).copied().unwrap_or(0.0),
                );
                let line = a + (b - a) * s;
                let tol = tolerance.get(d).copied().unwrap_or(0.0).max(1e-12);
                let off = (v - line).abs() / tol;
                if off > worst.1 {
                    worst = (k, off);
                }
            }
        }
        if worst.0 > i {
            if let Some(k) = keep.get_mut(worst.0) {
                *k = true;
            }
            stack.push((i, worst.0));
            stack.push((worst.0, j));
        }
    }
    keep
}
