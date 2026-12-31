use crate::oklab;
use crate::pixels::srgb_decode;

const BINS: usize = 1 << 15;
const FAINT: u8 = 16;
const CLUSTERS: usize = 64;
const PASSES: usize = 12;
const HUE_WEIGHT: f64 = 4.0;
const FAMILY_REACH: f64 = 0.25;
const REACH: f64 = 0.08;
const LEAST_SHARE: f64 = 0.0008;
const DETAIL_SHARE: f64 = 0.01;
const ALIKE: f64 = 0.08;
const MIXED: f64 = 0.12;
const PRESENCE: f64 = 0.3;
const VIVID: f64 = 6.0;

struct Sample {
    lab: [f64; 3],
    rgb: [u8; 3],
    weight: f64,
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum()
}

fn seen(rgb: [u8; 3]) -> [f64; 3] {
    let [l, a, b] = oklab::from_linear(rgb.map(srgb_decode)).map(f64::from);
    [l, a * HUE_WEIGHT, b * HUE_WEIGHT]
}

fn vividness([l, a, b]: [f64; 3]) -> f64 {
    1.0 + VIVID * l * a.hypot(b) / HUE_WEIGHT
}

fn off_the_mix(from: [f64; 3], to: [f64; 3], lab: [f64; 3]) -> f64 {
    let along: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let reached: f64 = (0..3).map(|i| (lab[i] - from[i]) * along[i]).sum();
    let at = (reached / apart(from, to).max(f64::EPSILON)).clamp(0.0, 1.0);
    apart(std::array::from_fn(|i| from[i] + along[i] * at), lab).sqrt()
}

fn nearest(centres: &[[f64; 3]], lab: [f64; 3]) -> usize {
    let mut best = (0, f64::INFINITY);
    for (i, centre) in centres.iter().enumerate() {
        let d = apart(*centre, lab);
        if d < best.1 {
            best = (i, d);
        }
    }
    best.0
}

fn highest(scores: impl Iterator<Item = f64>) -> Option<usize> {
    let mut best = None;
    for (i, score) in scores.enumerate() {
        if score > best.map_or(0.0, |(_, high)| high) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

fn samples(rgba: &[u8]) -> Vec<Sample> {
    let mut bins = vec![[0_u64; 4]; BINS];
    for pixel in rgba.chunks_exact(4).filter(|pixel| pixel[3] >= FAINT) {
        let at = pixel[..3]
            .iter()
            .fold(0, |at, v| at << 5 | usize::from(v >> 3));
        let alpha = u64::from(pixel[3]);
        if let Some(bin) = bins.get_mut(at) {
            for (sum, v) in bin.iter_mut().zip(&pixel[..3]) {
                *sum += u64::from(*v) * alpha;
            }
            bin[3] += alpha;
        }
    }
    bins.iter()
        .filter(|bin| bin[3] > 0)
        .map(|&[r, g, b, weight]| {
            let rgb = [r, g, b].map(|sum| ((sum + weight / 2) / weight) as u8);
            Sample {
                lab: seen(rgb),
                rgb,
                weight: weight as f64,
            }
        })
        .collect()
}

fn clustered(samples: &[Sample]) -> Vec<Sample> {
    let mut away = vec![f64::INFINITY; samples.len()];
    let mut centres: Vec<[f64; 3]> = Vec::new();
    while centres.len() < CLUSTERS {
        let next = highest(samples.iter().zip(&away).map(|(s, d)| {
            if centres.is_empty() {
                s.weight
            } else {
                s.weight.sqrt() * d
            }
        }));
        let Some(next) = next else { break };
        let centre = samples[next].lab;
        for (d, s) in away.iter_mut().zip(samples) {
            *d = d.min(apart(centre, s.lab));
        }
        centres.push(centre);
    }
    for _ in 0..PASSES {
        let mut sums = vec![([0.0; 3], 0.0); centres.len()];
        for s in samples {
            let (sum, weight) = &mut sums[nearest(&centres, s.lab)];
            for (sum, v) in sum.iter_mut().zip(s.lab) {
                *sum += v * s.weight;
            }
            *weight += s.weight;
        }
        for (centre, (sum, weight)) in centres.iter_mut().zip(sums) {
            if weight > 0.0 {
                *centre = sum.map(|v: f64| v / weight);
            }
        }
    }
    let mut heaviest: Vec<Option<(&Sample, f64)>> = vec![None; centres.len()];
    for s in samples {
        let kept = &mut heaviest[nearest(&centres, s.lab)];
        *kept = match *kept {
            Some((held, weight)) if held.weight >= s.weight => Some((held, weight + s.weight)),
            Some((_, weight)) => Some((s, weight + s.weight)),
            None => Some((s, s.weight)),
        };
    }
    heaviest
        .into_iter()
        .flatten()
        .map(|(s, weight)| Sample {
            lab: s.lab,
            rgb: s.rgb,
            weight,
        })
        .collect()
}

fn shares(clusters: &[Sample], reach: f64) -> Vec<f64> {
    let total: f64 = clusters.iter().map(|c| c.weight).sum();
    clusters
        .iter()
        .map(|c| {
            let near = |o: &Sample| (1.0 - apart(c.lab, o.lab).sqrt() / reach).max(0.0);
            clusters.iter().map(|o| o.weight * near(o)).sum::<f64>() / total
        })
        .collect()
}

#[must_use]
pub fn most_present(rgba: &[u8], count: usize) -> Vec<[u8; 3]> {
    let clusters = clustered(&samples(rgba));
    let families = shares(&clusters, FAMILY_REACH);
    let shares = shares(&clusters, REACH);
    let mut away = vec![f64::INFINITY; clusters.len()];
    let mut chosen: Vec<&Sample> = Vec::new();
    while chosen.len() < count.min(CLUSTERS) {
        let next = if chosen.is_empty() {
            highest(families.iter().copied())
        } else {
            highest(
                clusters
                    .iter()
                    .zip(&shares)
                    .zip(&away)
                    .map(|((c, &share), &away)| {
                        if share < LEAST_SHARE || away < ALIKE {
                            0.0
                        } else {
                            share.powf(PRESENCE) * away * vividness(c.lab)
                        }
                    }),
            )
        };
        let Some(next) = next else { break };
        let next = &clusters[next];
        for ((away, c), &share) in away.iter_mut().zip(&clusters).zip(&shares) {
            let mixed = share < DETAIL_SHARE
                && chosen
                    .iter()
                    .any(|held| off_the_mix(held.lab, next.lab, c.lab) < MIXED);
            *away = if mixed {
                0.0
            } else {
                away.min(apart(next.lab, c.lab).sqrt())
            };
        }
        chosen.push(next);
    }
    chosen.into_iter().map(|c| c.rgb).collect()
}
