//! Small dense linear algebra: the square matrix and the Cholesky
//! factor/solve pair shared by the puppet deformer here and the planar
//! tracker's bundle adjustment in `lumit-track`.
//!
//! In plain terms: a table of numbers with rows and columns, and the standard
//! way of solving a system of equations built from one. Every accessor is
//! bounds-checked, so an index slip reads a zero rather than panicking
//! (docs/14-ENGINEERING-RULES.md §4), and every loop runs a fixed number of
//! times in a fixed order, so two runs give the same bits.

/// A square dense matrix, row-major, with bounds-checked accessors so that an
/// index slip is a zero rather than a panic (docs/14-ENGINEERING-RULES.md §4).
pub struct Dense {
    n: usize,
    a: Vec<f64>,
}

impl Dense {
    pub fn zero(n: usize) -> Dense {
        Dense {
            n,
            a: vec![0.0; n.saturating_mul(n)],
        }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    pub fn at(&self, r: usize, c: usize) -> f64 {
        if r >= self.n || c >= self.n {
            return 0.0;
        }
        self.a.get(r * self.n + c).copied().unwrap_or(0.0)
    }

    pub fn add(&mut self, r: usize, c: usize, v: f64) {
        if r >= self.n || c >= self.n {
            return;
        }
        let i = r * self.n + c;
        if let Some(x) = self.a.get_mut(i) {
            *x += v;
        }
    }

    pub fn set(&mut self, r: usize, c: usize, v: f64) {
        if r >= self.n || c >= self.n {
            return;
        }
        let i = r * self.n + c;
        if let Some(x) = self.a.get_mut(i) {
            *x = v;
        }
    }
}

const BLOCK: usize = 32;

fn take_rows(row: &mut [f64], done: &[f64], n: usize, i: usize, from: std::ops::Range<usize>) {
    let len = row.len();
    let source = |k: usize| done.get(k * n + i..k * n + i + len).unwrap_or_default();
    let mut k = from.start;
    while k + 4 <= from.end {
        let (a, b, c, d) = (source(k), source(k + 1), source(k + 2), source(k + 3));
        k += 4;
        let (Some(&fa), Some(&fb), Some(&fc), Some(&fd)) =
            (a.first(), b.first(), c.first(), d.first())
        else {
            continue;
        };
        if fa == 0.0 && fb == 0.0 && fc == 0.0 && fd == 0.0 {
            continue;
        }
        for ((((x, a), b), c), d) in row.iter_mut().zip(a).zip(b).zip(c).zip(d) {
            *x = *x - fa * a - fb * b - fc * c - fd * d;
        }
    }
    for a in (k..from.end).map(source) {
        let fa = a.first().copied().unwrap_or(0.0);
        if fa != 0.0 {
            for (x, a) in row.iter_mut().zip(a) {
                *x -= fa * a;
            }
        }
    }
}

/// Cholesky factor `L` with `A = L·Lᵀ`, and `Lᵀ` in the other half for
/// [`cholesky_solve`] to read. `None` when `A` is not positive definite.
pub fn cholesky(a: &Dense) -> Option<Dense> {
    let n = a.size();
    let mut l = Dense::zero(n);
    for i in 0..n {
        for j in 0..=i {
            l.set(j, i, a.at(i, j));
        }
    }
    for start in (0..n).step_by(BLOCK) {
        let end = (start + BLOCK).min(n);
        for i in start..n {
            let (done, rest) = l.a.split_at_mut(i * n);
            let row = rest.get_mut(i..n)?;
            take_rows(row, done, n, i, start..i.min(end));
            if i >= end {
                continue;
            }
            let (pivot, rest) = row.split_first_mut()?;
            if !pivot.is_finite() || *pivot <= 0.0 {
                return None;
            }
            *pivot = pivot.sqrt();
            for x in rest {
                *x /= *pivot;
            }
        }
    }
    for rows in (0..n).step_by(BLOCK) {
        for cols in (0..=rows).step_by(BLOCK) {
            for i in rows..(rows + BLOCK).min(n) {
                for j in cols..(cols + BLOCK).min(i) {
                    l.set(i, j, l.at(j, i));
                }
            }
        }
    }
    Some(l)
}

pub fn cholesky_solve(l: &Dense, b: &[f64]) -> Vec<f64> {
    let n = l.size();
    let row = |i: usize| l.a.get(i * n..(i + 1) * n).unwrap_or_default();
    let mut x = vec![0.0f64; n];
    for i in 0..n {
        let (known, rest) = x.split_at_mut(i);
        let mut s = b.get(i).copied().unwrap_or(0.0);
        for (l, y) in row(i).iter().zip(&*known) {
            s -= l * y;
        }
        let d = l.at(i, i);
        if let Some(slot) = rest.first_mut() {
            *slot = if d.abs() > 1e-300 { s / d } else { 0.0 };
        }
    }
    for i in (0..n).rev() {
        let (rest, known) = x.split_at_mut(i + 1);
        let Some(slot) = rest.last_mut() else {
            continue;
        };
        let mut s = *slot;
        for (l, x) in row(i).iter().skip(i + 1).zip(&*known) {
            s -= l * x;
        }
        let d = l.at(i, i);
        *slot = if d.abs() > 1e-300 { s / d } else { 0.0 };
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term_by_term(a: &Dense) -> Dense {
        let n = a.size();
        let mut l = Dense::zero(n);
        for i in 0..n {
            for j in 0..=i {
                let mut s = a.at(i, j);
                for k in 0..j {
                    s -= l.at(i, k) * l.at(j, k);
                }
                l.set(i, j, if i == j { s.sqrt() } else { s / l.at(j, j) });
            }
        }
        l
    }

    #[test]
    fn the_factor_is_the_textbook_one_to_the_bit() {
        let n = 2 * BLOCK + 7;
        let mut a = Dense::zero(n);
        for i in 0..n {
            a.add(i, i, 9.0 + i as f64 / 7.0);
            for step in [1, 5, 40] {
                let j = (i * 13 + step) % n;
                let v = 1.0 / (i + step + 2) as f64;
                a.add(i, j, v);
                a.add(j, i, v);
            }
        }
        let want = term_by_term(&a);
        let got = cholesky(&a);
        assert!(got.is_some(), "positive definite");
        let got = got.unwrap_or_else(|| Dense::zero(n));
        for i in 0..n {
            for j in 0..=i {
                assert_eq!(got.at(i, j).to_bits(), want.at(i, j).to_bits(), "{i},{j}");
                assert_eq!(got.at(j, i).to_bits(), want.at(i, j).to_bits(), "{j},{i}");
            }
        }
        a.add(n - 1, n - 1, -100.0);
        assert!(cholesky(&a).is_none(), "and a bad matrix is still refused");
    }
}
