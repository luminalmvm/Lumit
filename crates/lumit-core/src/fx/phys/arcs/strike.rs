use std::f64::consts::PI;

use super::lattice::{grow, Tree};
use super::mix::{
    gauss3, h2, lb, len, max0, narrow, next, norm, normal_draw, rotate, sm, sub, u53, wide, GAMMA,
    GOLDEN, V3,
};
use super::{push, ArcSettings, Segment, SegmentKind, MAX_SEGMENTS};

struct Attr {
    bright: f32,
    width: f32,
    lead: f32,
}

struct Fork {
    pos: V3,
    dir: V3,
    len: f64,
    bright: f64,
    lead: f64,
    gen: i32,
}

fn jitter(
    pts: &[V3],
    attrs: &[Attr],
    kind: SegmentKind,
    r: f64,
    seed: u32,
    out: &mut Vec<Segment>,
) {
    let mut st = u64::from(seed)
        .wrapping_mul(0x2545_F491_4F6C_DD1D)
        .wrapping_add(1);
    let mid = |a: V3, b: V3, st: &mut u64| {
        let dv = sub(b, a);
        let l = len(dv);
        let mut g = gauss3(st);
        if 1e-12 < l {
            let k = (dv[1] * g[1] + dv[0] * g[0] + dv[2] * g[2]) / (l * l);
            g = [g[0] - k * dv[0], g[1] - k * dv[1], g[2] - k * dv[2]];
        }
        let s = l * r;
        [
            (b[0] + a[0]) * 0.5 + s * g[0],
            (b[1] + a[1]) * 0.5 + s * g[1],
            (b[2] + a[2]) * 0.5 + s * g[2],
        ]
    };
    for (w, at) in pts.windows(2).zip(attrs) {
        let (a, b) = (w[0], w[1]);
        let m = mid(a, b, &mut st);
        let m1 = mid(a, m, &mut st);
        let m2 = mid(m, b, &mut st);
        for (p, q) in [(a, m1), (m1, m), (m, m2), (m2, b)] {
            let mut seg = Segment::new(narrow(p), narrow(q), at.bright, at.width, kind);
            seg.lead = at.lead;
            push(out, seg);
        }
    }
}

fn simplify(pts: &[V3], lo: usize, hi: usize, tol: f64, keep: &mut [bool]) {
    let mut stack = vec![(lo, hi)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (Some(&pa), Some(&pb)) = (pts.get(a), pts.get(b)) else {
            continue;
        };
        let d = sub(pb, pa);
        let dd = d[1] * d[1] + d[0] * d[0] + d[2] * d[2] + 1e-12;
        let mut best = -1.0f64;
        let mut at = a;
        for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let u = ((p[1] - pa[1]) * d[1] + (p[0] - pa[0]) * d[0] + (p[2] - pa[2]) * d[2]) / dd;
            let u = if u <= 0.0 { 0.0 } else { u };
            let u = if 1.0 <= u { 1.0 } else { u };
            let e = len([
                p[0] - (u * d[0] + pa[0]),
                p[1] - (u * d[1] + pa[1]),
                p[2] - (u * d[2] + pa[2]),
            ]);
            if best < e {
                best = e;
                at = i;
            }
        }
        if best <= tol {
            continue;
        }
        if let Some(k) = keep.get_mut(at) {
            *k = true;
        }
        stack.push((at, b));
        stack.push((a, at));
    }
}

fn chains(tree: &Tree, children: &[Vec<usize>], main: &[bool], height: &[i32]) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut pending: Vec<(usize, Option<usize>)> = vec![(0, None)];
    let better = |best: usize, c: usize| {
        let (mb, mc) = (main.get(best).copied(), main.get(c).copied());
        mb < mc || (mb == mc && height.get(best) < height.get(c))
    };
    while let Some((start, parent)) = pending.pop() {
        let mut chain: Vec<usize> = parent.into_iter().collect();
        chain.push(start);
        let mut cur = start;
        let mut kids = children.get(cur).map_or(&[][..], Vec::as_slice);
        if !kids.is_empty() {
            let mut ended = false;
            while cur != tree.tip {
                let mut best = kids.first().copied().unwrap_or(cur);
                for &c in kids {
                    if better(best, c) {
                        best = c;
                    }
                }
                for &c in kids {
                    if c != best {
                        pending.push((c, Some(cur)));
                    }
                }
                chain.push(best);
                cur = best;
                kids = children.get(cur).map_or(&[][..], Vec::as_slice);
                if kids.is_empty() {
                    ended = true;
                    break;
                }
            }
            if !ended {
                for &c in kids {
                    pending.push((c, Some(cur)));
                }
            }
        }
        out.push(chain);
    }
    out
}

#[must_use]
pub fn bolt(
    s: &ArcSettings,
    seed: u32,
    flash: i32,
    stop: &dyn Fn() -> bool,
) -> Option<Vec<Segment>> {
    let mut out = Vec::new();
    let depth = s.detail.clamp(8, 160);
    let sl = h2(
        seed,
        (flash as u32).wrapping_mul(0x632B_E5AB).wrapping_add(0x51),
    );
    let Some(tree) = grow(depth, s.branch, sl, stop) else {
        return (!stop()).then_some(out);
    };
    let nd = f64::from(depth);
    let n = tree.nodes.len();
    let parent = |i: usize| tree.nodes.get(i).map_or(-1, |v| v.parent);
    let mut main = vec![false; n];
    let mut at = tree.tip as i32;
    while -1 < at {
        if let Some(m) = main.get_mut(at as usize) {
            *m = true;
        }
        at = parent(at as usize);
    }
    let mut height = vec![1i32; n];
    for i in (1..n).rev() {
        let hi = height.get(i).copied().unwrap_or(1) + 1;
        if let Some(hp) = height.get_mut(parent(i).max(0) as usize) {
            *hp = (*hp).max(hi);
        }
    }
    let t_main = (depth / 4).max(4);
    let t_sub = (depth / 6).max(3);
    let mut root = vec![-1i32; n];
    let mut keep = vec![false; n];
    let mut weight = vec![1.0f32; n];
    for i in 0..n {
        if main.get(i).copied().unwrap_or(true) {
            if let Some(k) = keep.get_mut(i) {
                *k = true;
            }
            continue;
        }
        let p = parent(i).max(0) as usize;
        let hi = height.get(i).copied().unwrap_or(1);
        let (r, k) = if main.get(p).copied().unwrap_or(false) {
            (i as i32, 0.0 < s.branch && t_main <= hi)
        } else {
            let k = keep.get(p).copied().unwrap_or(false) && t_sub <= hi;
            (root.get(p).copied().unwrap_or(-1), k)
        };
        let hr = height.get(r.max(0) as usize).copied().unwrap_or(1);
        if let Some(v) = root.get_mut(i) {
            *v = r;
        }
        if let Some(v) = keep.get_mut(i) {
            *v = k;
        }
        if let Some(v) = weight.get_mut(i) {
            *v = (f64::from(hi) / f64::from(hr)).powf(0.8) as f32;
        }
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 1..n {
        if keep.get(i).copied().unwrap_or(false) {
            if let Some(c) = children.get_mut(parent(i).max(0) as usize) {
                c.push(i);
            }
        }
    }
    let mut lead = vec![0.0f32; n];
    for i in 1..n {
        let z = tree.nodes.get(i).map_or(0.0, |v| v.pos[2]) / nd;
        let z = if z <= 0.0 { 0.0 } else { z };
        let z = (if 1.0 <= z { 1.0 } else { z }) as f32;
        let lp = lead.get(parent(i).max(0) as usize).copied().unwrap_or(0.0);
        if let Some(v) = lead.get_mut(i) {
            *v = if z <= lp { lp } else { z };
        }
    }
    let rough = max0(s.rough);
    let fw = max0(s.fork_width);
    let rr = if rough <= 0.25 { 0.25 } else { rough };
    for (ci, chain) in chains(&tree, &children, &main, &height).iter().enumerate() {
        let on = |i: Option<&usize>| i.is_some_and(|&v| main.get(v).copied().unwrap_or(false));
        let main_c = on(chain.last()) && on(chain.first());
        let tol = (if main_c { 0.45 } else { 0.35 }) / rr;
        let pts: Vec<V3> = chain
            .iter()
            .map(|&i| tree.nodes.get(i).map_or([0.0; 3], |v| v.pos))
            .collect();
        let mut flags = vec![false; pts.len()];
        if let Some(f) = flags.first_mut() {
            *f = true;
        }
        if let Some(f) = flags.last_mut() {
            *f = true;
        }
        simplify(&pts, 0, pts.len().saturating_sub(1), tol, &mut flags);
        let mut kept = Vec::new();
        let mut attrs = Vec::new();
        for ((&node, &p), &f) in chain.iter().zip(&pts).zip(&flags) {
            if !f {
                continue;
            }
            if !kept.is_empty() {
                let on_main = main.get(node).copied().unwrap_or(false);
                let wb = weight.get(node).copied().unwrap_or(1.0);
                let bright = if on_main { 1.0 } else { wb };
                let width = if on_main {
                    1.0
                } else {
                    let w = (f64::from(bright) * 0.25).sqrt();
                    ((if w <= 0.18 { 0.18 } else { w }) * (fw / 0.6)) as f32
                };
                attrs.push(Attr {
                    bright,
                    width,
                    lead: lead.get(node).copied().unwrap_or(0.0),
                });
            }
            kept.push(p);
        }
        let kind = if main_c {
            SegmentKind::Main
        } else {
            SegmentKind::Branch
        };
        let seed = lb(lb((ci as u32).wrapping_add(GOLDEN)) ^ sl);
        jitter(
            &kept,
            &attrs,
            kind,
            rough * if main_c { 0.11 } else { 0.18 },
            seed,
            &mut out,
        );
    }
    forks(s, sl, nd, rough, fw, &mut out);
    Some(out)
}

#[must_use]
pub fn fresh(s: &ArcSettings, seed: u32, flash: i32) -> Option<std::sync::Arc<Vec<Segment>>> {
    bolt(s, seed, flash, &|| false).map(std::sync::Arc::new)
}

fn forks(s: &ArcSettings, sl: u32, nd: f64, rough: f64, fw: f64, out: &mut Vec<Segment>) {
    let mains: Vec<Segment> = out
        .iter()
        .filter(|g| g.kind != SegmentKind::Branch)
        .copied()
        .collect();
    let mut cum = vec![0.0f64];
    for g in &mains {
        let l = len(sub(wide(g.p1), wide(g.p0)));
        cum.push(cum.last().copied().unwrap_or(0.0) + l);
    }
    let nf = s.forks.clamp(0, 64);
    let nsf = s.subforks.clamp(0, 8);
    let angle = f64::from(s.fork_angle);
    let angle = if angle <= 0.0 { 0.0 } else { angle };
    let angle = (if 180.0 <= angle { 180.0 } else { angle } * PI) / 180.0;
    let fl = max0(s.fork_length);
    if mains.is_empty() || nf <= 0 || fl <= 0.0 {
        return;
    }
    let total = cum.last().copied().unwrap_or(0.0);
    let mut st = u64::from(sl)
        .wrapping_mul(0xD134_2543_DE82_EF95)
        .wrapping_add(3);
    let mut stack: Vec<Fork> = Vec::new();
    for m in 0..nf {
        let f = ((next(&mut st) + f64::from(m)) * 0.85) / f64::from(nf) + 0.03;
        let target = f * total;
        let idx = cum.partition_point(|&c| c <= target);
        let sel = if 1 <= idx && idx < mains.len() {
            idx
        } else {
            mains.len()
        };
        let Some(seg) = mains.get(sel - 1) else {
            continue;
        };
        let p0 = wide(seg.p0);
        let mut dir = rotate(&mut st, angle, norm(sub(wide(seg.p1), p0)));
        if dir[2] < 0.15 {
            let lift = (0.15 - dir[2]) + 0.2;
            dir = norm([lift * 0.0 + dir[0], lift * 0.0 + dir[1], dir[2] + lift]);
        }
        let flen = (u53(sm(st.wrapping_add(GAMMA))) * 0.8 + 0.2) * nd * fl * (1.0 - f * 0.45);
        st = st.wrapping_add(GAMMA.wrapping_mul(2));
        let bright = u53(sm(st)) * 0.45 + 0.55;
        stack.push(Fork {
            pos: p0,
            dir,
            len: flen,
            bright,
            lead: f64::from(seg.lead),
            gen: 0,
        });
    }
    let width_of = |gen: i32| (0.7f64.powf(f64::from(gen)) * (fw / 0.6) * 0.35) as f32;
    while let Some(fk) = stack.pop() {
        if MAX_SEGMENTS <= out.len() {
            break;
        }
        let mut pts = vec![fk.pos];
        let mut attrs: Vec<Attr> = Vec::new();
        let c = match fk.gen {
            0 => nsf,
            1 => nsf / 2,
            _ => 0,
        };
        let marks: Vec<f64> = (0..c)
            .map(|q| (((next(&mut st) + f64::from(q)) * 0.65) / f64::from(c) + 0.15) * fk.len)
            .collect();
        let mut qi = 0usize;
        let (mut p, mut d, mut trav) = (fk.pos, fk.dir, 0.0f64);
        while trav < fk.len && attrs.len() < MAX_SEGMENTS {
            let step = next(&mut st) + 0.5;
            let g = gauss3(&mut st);
            let kink = if next(&mut st) < 0.1 { 0.7 } else { 0.28 };
            let g4 = normal_draw(&mut st);
            let k = g[1] * d[1] + g[0] * d[0] + g[2] * d[2];
            let pp = norm([g[0] - k * d[0], g[1] - k * d[1], g[2] - k * d[2]]);
            let a = g4.abs() * kink;
            let tn = (if a <= 1.2 { a } else { 1.2 }).tan();
            d = norm([
                tn * pp[0] + d[0] + 0.0,
                tn * pp[1] + d[1] + 0.0,
                d[2] + tn * pp[2] + 0.06,
            ]);
            p = [p[0] + d[0] * step, p[1] + d[1] * step, d[2] * step + p[2]];
            trav += step;
            let fade = 1.0 - trav / fk.len;
            let bright = ((if fade <= 0.0 { 0.0 } else { fade }).powf(0.8) * fk.bright) as f32;
            let z = p[2] / nd;
            let z = if z <= 0.0 { 0.0 } else { z };
            let z = (if 1.0 <= z { 1.0 } else { z }) as f32;
            let prev = attrs.last().map_or(fk.lead as f32, |a| a.lead);
            let lead = if z <= prev { prev } else { z };
            attrs.push(Attr {
                bright,
                width: width_of(fk.gen),
                lead,
            });
            pts.push(p);
            while let Some(&mark) = marks.get(qi) {
                if trav < mark {
                    break;
                }
                let rest = fk.len - trav;
                if 2.0 <= rest {
                    let mut nd2 = rotate(&mut st, angle, d);
                    if nd2[2] < 0.1 {
                        nd2 = norm([nd2[0] + 0.0, nd2[1] + 0.0, nd2[2] + 0.3]);
                    }
                    let nl = (next(&mut st) * 0.5 + 0.4) * rest;
                    stack.push(Fork {
                        pos: p,
                        dir: nd2,
                        len: nl,
                        bright: f64::from(bright) * 0.8,
                        lead: f64::from(lead),
                        gen: fk.gen + 1,
                    });
                }
                qi += 1;
            }
        }
        let seed = lb((stack.len() as u32)
            .wrapping_mul(7)
            .wrapping_add(0x9E38_09B9)
            .wrapping_add(fk.gen as u32))
            ^ sl;
        jitter(
            &pts,
            &attrs,
            SegmentKind::Branch,
            rough * 0.18,
            lb(seed),
            out,
        );
    }
}
