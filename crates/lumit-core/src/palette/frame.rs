use crate::oklab;
use crate::pixels::srgb_decode;

const BINS: usize = 1 << 15;
const FAINT: u8 = 16;
const CLUSTERS: usize = 64;
const PASSES: usize = 12;
const LEAST_SHARE: f64 = 0.001;
const ALIKE: f64 = 0.03;
const FAR: f64 = 0.35;
const PRESENCE: f64 = 0.4;

struct Sample {
    lab: [f64; 3],
    rgb: [u8; 3],
    weight: f64,
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum()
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
                lab: oklab::from_linear(rgb.map(srgb_decode)).map(f64::from),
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

#[must_use]
pub fn most_present(rgba: &[u8], count: usize) -> Vec<[u8; 3]> {
    let mut clusters = clustered(&samples(rgba));
    let total: f64 = clusters.iter().map(|c| c.weight).sum();
    let mut chosen: Vec<usize> = Vec::new();
    while chosen.len() < count.min(CLUSTERS) {
        let next = highest(clusters.iter().map(|c| {
            let share = c.weight / total;
            let away = chosen
                .iter()
                .map(|&i| apart(clusters[i].lab, c.lab))
                .fold(f64::INFINITY, f64::min)
                .sqrt();
            if share < LEAST_SHARE || away < ALIKE {
                0.0
            } else if chosen.is_empty() {
                share
            } else {
                share.powf(PRESENCE) * away.min(FAR)
            }
        }));
        let Some(next) = next else { break };
        chosen.push(next);
    }
    let centres: Vec<[f64; 3]> = chosen.iter().map(|&i| clusters[i].lab).collect();
    let mut present: Vec<([u8; 3], f64)> = chosen.iter().map(|&i| (clusters[i].rgb, 0.0)).collect();
    for cluster in clusters.drain(..) {
        if let Some((_, weight)) = present.get_mut(nearest(&centres, cluster.lab)) {
            *weight += cluster.weight;
        }
    }
    present.sort_by(|a, b| b.1.total_cmp(&a.1));
    present.into_iter().map(|(rgb, _)| rgb).collect()
}
