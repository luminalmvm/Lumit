use std::collections::HashMap;

use rayon::prelude::*;

use super::mix::{lb, len, next, u24, GAMMA, GOLDEN, V3};

const CHARGE: f64 = 0.5;
const JITTER: f64 = 0.85;
const RUN: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    pub pos: V3,
    pub parent: i32,
    pub cell: [i32; 3],
}

pub struct Tree {
    pub nodes: Vec<Node>,
    pub tip: usize,
}

struct Grid {
    sl: u32,
    depth: i32,
    side: f64,
    nodes: Vec<Node>,
    node_at: HashMap<u64, i32>,
    cand_at: HashMap<u64, i32>,
    cand_pos: Vec<V3>,
    cand_phi: Vec<f64>,
    cand_lift: Vec<[f64; 2]>,
    cand_parent: Vec<i32>,
    cand_cell: Vec<[i32; 3]>,
    slot: Vec<i32>,
    active: Vec<i32>,
}

fn key(c: [i32; 3]) -> u64 {
    let f = |v: i32| u64::from((v + 0x800) as u32);
    (f(c[0]) << 24) | (f(c[1]) << 12) | f(c[2])
}

#[must_use]
pub fn cell_pos(sl: u32, c: [i32; 3]) -> V3 {
    let k = ((c[2] + 0x800) as u32) | ((c[0] as u32) << 24) | (((c[1] + 0x800) as u32) << 12);
    let u = lb(k.wrapping_add(GOLDEN)) ^ sl;
    let u = (u ^ (u >> 16)).wrapping_mul(0x7FEB_352D);
    let u = u ^ (u >> 15);
    let x = u.wrapping_mul(0x9C2D_0D6F);
    let x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    let v = u.wrapping_mul(0x846C_A68B);
    let fin = |w: u32| {
        let w = w.wrapping_mul(0x7FEB_352D);
        let w = (w ^ (w >> 15)).wrapping_mul(0x846C_A68B);
        u24(w ^ (w >> 16))
    };
    [
        (u24(x ^ (x >> 16)) - 0.5) * JITTER + f64::from(c[0]),
        (fin(v ^ 0x51ED) - 0.5) * JITTER + f64::from(c[1]),
        (fin(v ^ 0x7A3F) - 0.5) * JITTER + f64::from(c[2]),
    ]
}

fn pull(a: V3, b: V3) -> f64 {
    let d = len([a[0] - b[0], a[1] - b[1], a[2] - b[2]]);
    1.0 - CHARGE / if d <= CHARGE { CHARGE } else { d }
}

impl Grid {
    fn add(&mut self, cell: [i32; 3], parent: i32) {
        let pos = cell_pos(self.sl, cell);
        let idx = self.nodes.len() as i32;
        self.nodes.push(Node { pos, parent, cell });
        let k = key(cell);
        self.node_at.insert(k, idx);
        if let Some(&c) = self.cand_at.get(&k) {
            let at = self.slot.get(c as usize).copied().unwrap_or(-1);
            if -1 < at {
                let last = self.active.last().copied().unwrap_or(c);
                if let Some(v) = self.active.get_mut(at as usize) {
                    *v = last;
                }
                if let Some(v) = self.slot.get_mut(last as usize) {
                    *v = at;
                }
                self.active.pop();
                if let Some(v) = self.slot.get_mut(c as usize) {
                    *v = -1;
                }
            }
        }
        self.cand_phi
            .par_iter_mut()
            .zip(self.cand_pos.par_iter())
            .with_min_len(RUN)
            .for_each(|(phi, q)| *phi += pull(*q, pos));
        let mut fresh = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let c = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                    if c[2] < 0
                        || self.depth < c[2]
                        || self.side < f64::from(c[0].abs())
                        || self.side < f64::from(c[1].abs())
                    {
                        continue;
                    }
                    let k = key(c);
                    if self.node_at.contains_key(&k) || self.cand_at.contains_key(&k) {
                        continue;
                    }
                    self.cand_at.insert(k, -1);
                    fresh.push((k, c));
                }
            }
        }
        let (sl, nodes) = (self.sl, &self.nodes);
        let made: Vec<(V3, f64)> = fresh
            .par_iter()
            .map(|&(_, c)| {
                let q = cell_pos(sl, c);
                let mut phi = 0.0;
                for n in nodes {
                    phi += pull(q, n.pos);
                }
                (q, phi)
            })
            .collect();
        let nd = f64::from(self.depth);
        for (&(k, c), (q, phi)) in fresh.iter().zip(made) {
            let r = len([0.0 - q[0], 0.0 - q[1], nd - q[2]]) / nd;
            let r = 1.0 - if 1.0 <= r { 1.0 } else { r };
            self.cand_lift.push([(q[2] / nd) * 6.0, r]);
            let ci = self.cand_pos.len() as i32;
            self.cand_at.insert(k, ci);
            self.cand_pos.push(q);
            self.cand_phi.push(phi);
            self.cand_parent.push(idx);
            self.cand_cell.push(c);
            self.slot.push(self.active.len() as i32);
            self.active.push(ci);
        }
    }
}

#[must_use]
pub fn grow(depth: i32, branch: f32, sl: u32, stop: &dyn Fn() -> bool) -> Option<Tree> {
    let b = f64::from(branch);
    let b = if 0.0 < b { b } else { 0.0 };
    let eta = 6.0 - (if 1.0 <= b { 1.0 } else { b }) * 4.5;
    let mut g = Grid {
        sl,
        depth,
        side: f64::from(depth) * 0.7,
        nodes: Vec::new(),
        node_at: HashMap::new(),
        cand_at: HashMap::new(),
        cand_pos: Vec::new(),
        cand_phi: Vec::new(),
        cand_lift: Vec::new(),
        cand_parent: Vec::new(),
        cand_cell: Vec::new(),
        slot: Vec::new(),
        active: Vec::new(),
    };
    let nd = f64::from(depth);
    let mut st = u64::from(sl).wrapping_mul(GAMMA).wrapping_add(7);
    g.add([0, 0, 0], -1);
    let limit = ((depth + 50) * 40) as usize;
    let mut tip: Option<usize> = None;
    let mut w: Vec<f64> = Vec::new();
    while g.nodes.len() < limit {
        if g.nodes.len().is_multiple_of(256) && stop() {
            return None;
        }
        if g.active.is_empty() {
            break;
        }
        let inv = 1.0 / g.nodes.len() as f64;
        let (lift, phis) = (&g.cand_lift, &g.cand_phi);
        g.active
            .par_iter()
            .with_min_len(RUN)
            .map(|&c| {
                let c = c as usize;
                let [z, r] = lift.get(c).copied().unwrap_or([0.0; 2]);
                let phi = phis.get(c).copied().unwrap_or(0.0);
                z + inv * phi + r + r
            })
            .collect_into_vec(&mut w);
        let (mut lo, mut hi) = (1e300f64, -1e300f64);
        for &v in &w {
            lo = if lo <= v { lo } else { v };
            hi = if v <= hi { hi } else { v };
        }
        let span = hi - lo;
        let k = 1.0 / if 1e-12 <= span { span } else { 1e-12 };
        w.par_iter_mut()
            .with_min_len(RUN)
            .for_each(|v| *v = ((*v - lo) * k).powf(eta));
        let mut sum = 0.0;
        for v in &w {
            sum += *v;
        }
        let mut r = next(&mut st) * sum;
        let mut pick = 0usize;
        for _ in 1..w.len() {
            r -= w.get(pick).copied().unwrap_or(0.0);
            if r <= 0.0 {
                break;
            }
            pick += 1;
        }
        let Some(&c) = g.active.get(pick) else {
            break;
        };
        let c = c as usize;
        let cell = g.cand_cell.get(c).copied().unwrap_or([0; 3]);
        let parent = g.cand_parent.get(c).copied().unwrap_or(0);
        g.add(cell, parent);
        if depth <= cell[2] {
            tip = Some(g.nodes.len() - 1);
            break;
        }
    }
    let mut nodes = g.nodes;
    if nodes.len() < 2 {
        return None;
    }
    let tip = tip.unwrap_or_else(|| {
        let mut best = 0;
        for (i, n) in nodes.iter().enumerate().skip(1) {
            if nodes.get(best).is_some_and(|b| b.pos[2] < n.pos[2]) {
                best = i;
            }
        }
        best
    });
    let p0 = nodes.first().map_or([0.0; 3], |n| n.pos);
    let pt = nodes.get(tip).map_or(p0, |n| n.pos);
    let dz = pt[2] - p0[2];
    let dz = if dz <= 1e-6 { 1e-6 } else { dz };
    for n in &mut nodes {
        let f = (n.pos[2] - p0[2]) / dz;
        let fc = if f <= 0.0 { 0.0 } else { f };
        let fc = if 1.0 <= fc { 1.0 } else { fc };
        n.pos[0] -= (pt[0] - p0[0]) * fc + p0[0];
        n.pos[1] -= (pt[1] - p0[1]) * fc + p0[1];
        n.pos[2] = nd * f;
    }
    Some(Tree { nodes, tip })
}
