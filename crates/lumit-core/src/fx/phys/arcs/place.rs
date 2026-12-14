use super::mix::{basis, len, narrow, sub, wide};
use super::{Segment, SegmentKind};
use crate::fx::phys::twin::Vec3;

fn fill(m: &mut [f64], count: &[f64]) {
    let mut last: Option<usize> = None;
    for i in 0..m.len() {
        let c = count.get(i).copied().unwrap_or(0.0);
        if c <= 0.0 {
            continue;
        }
        if let Some(v) = m.get_mut(i) {
            *v /= c;
        }
        let here = m.get(i).copied().unwrap_or(0.0);
        match last {
            None => {
                for v in m.iter_mut().take(i) {
                    *v = here;
                }
            }
            Some(p) => {
                let base = m.get(p).copied().unwrap_or(0.0);
                let span = (i - p) as f64;
                for k in p + 1..i {
                    if let Some(v) = m.get_mut(k) {
                        *v = (here - base) * ((k - p) as f64 / span) + base;
                    }
                }
            }
        }
        last = Some(i);
    }
    if let Some(p) = last {
        let v = m.get(p).copied().unwrap_or(0.0);
        for x in m.iter_mut().skip(p + 1) {
            *x = v;
        }
    }
}

fn smooth(m: &mut Vec<f64>, radius: i32, last: i32) {
    let width = f64::from(radius * 2 + 1);
    let next: Vec<f64> = (0..=last)
        .map(|i| {
            let mut sum = 0.0;
            for k in -radius..=radius {
                let j = (i + k).min(last).max(0);
                sum += m.get(j as usize).copied().unwrap_or(0.0);
            }
            sum / width
        })
        .collect();
    *m = next;
}

pub fn place(
    bolt: &[Segment],
    detail: i32,
    curve: f64,
    a: Vec3,
    b: Vec3,
    drift: Vec3,
    out: &mut Vec<Segment>,
) {
    let origin = [
        f64::from(a[0]) + f64::from(drift[0]),
        f64::from(a[1]) + f64::from(drift[1]),
        f64::from(a[2]) + f64::from(drift[2]),
    ];
    let d = sub(wide(b), wide(a));
    let l = len(d);
    if l < 1e-9 {
        return;
    }
    let r = 1.0 / l;
    let axis = [d[0] * r, d[1] * r, d[2] * r];
    let (e1, e2) = basis(axis);
    let n = detail.clamp(8, 160);
    let cell = l / f64::from(n);
    let bins = n as usize + 1;
    let mut mx = vec![0.0f64; bins];
    let mut my = vec![0.0f64; bins];
    if 1e-6 < (curve - 1.0).abs() {
        let mut count = vec![0.0f64; bins];
        for g in bolt.iter().filter(|g| g.kind == SegmentKind::Main) {
            for p in [g.p0, g.p1] {
                let i = (p[2].round() as i64).min(i64::from(n)).max(0) as usize;
                if let (Some(x), Some(y), Some(c)) =
                    (mx.get_mut(i), my.get_mut(i), count.get_mut(i))
                {
                    *x += f64::from(p[0]);
                    *y += f64::from(p[1]);
                    *c += 1.0;
                }
            }
        }
        fill(&mut mx, &count);
        fill(&mut my, &count);
        let radius = (n / 12).max(1);
        for _ in 0..3 {
            smooth(&mut mx, radius, n);
            smooth(&mut my, radius, n);
        }
        let k = curve - 1.0;
        for m in [&mut mx, &mut my] {
            let m0 = m.first().copied().unwrap_or(0.0);
            let mn = m.get(n as usize).copied().unwrap_or(0.0);
            for (i, v) in m.iter_mut().enumerate() {
                *v = ((*v - m0) - (mn - m0) * (i as f64 / f64::from(n))) * k;
            }
        }
    }
    let nf = f64::from(n);
    let put = |p: Vec3| {
        let z = f64::from(p[2]);
        let zc = if nf <= z { nf } else { z };
        let zc = if zc <= 0.0 { 0.0 } else { zc };
        let i = (zc as i32).min(n - 1).max(0) as usize;
        let f = zc - i as f64;
        let lerp = |m: &[f64]| {
            let v0 = m.get(i).copied().unwrap_or(0.0);
            let v1 = m.get(i + 1).copied().unwrap_or(0.0);
            (v1 - v0) * f + v0
        };
        let x = lerp(&mx) + f64::from(p[0]);
        let y = lerp(&my) + f64::from(p[1]);
        let mut w = [0.0; 3];
        for (c, v) in w.iter_mut().enumerate() {
            *v = (e1[c] * x + e2[c] * y + axis[c] * z) * cell + origin[c];
        }
        narrow(w)
    };
    out.reserve(bolt.len());
    for g in bolt {
        let mut s = *g;
        s.p0 = put(g.p0);
        s.p1 = put(g.p1);
        out.push(s);
    }
}
