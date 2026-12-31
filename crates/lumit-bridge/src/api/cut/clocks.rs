use lumit_core::group::clock_table::clock_table;
use lumit_core::group::retime::{moment_shown, GroupClocks};

use super::*;

impl Edit<'_> {
    pub(super) fn time_on(&self, row: Option<Uuid>, frame: i64) -> Cut<Rational> {
        let clocks = GroupClocks::new(&self.comp);
        match row.and_then(|row| moment_shown(&self.comp, &clocks, row, frame)) {
            Some(at) => Ok(at.0),
            None => self.time(frame),
        }
    }

    pub(super) fn ripple_from(&mut self, row: Option<Uuid>, at: Rational, delta: Rational) -> Cut {
        self.ripple_by(|edit, clocks, id| edit.moved_on(clocks, row, id, at, delta))
    }

    pub(super) fn moved_on(
        &self,
        clocks: &GroupClocks,
        from: Option<Uuid>,
        to: Uuid,
        at: Rational,
        delta: Rational,
    ) -> Cut<(Rational, Rational)> {
        let a = self.on_clock(clocks, from, to, at)?;
        let b = self.on_clock(clocks, from, to, at.checked_add(delta)?)?;
        let by = a.max(b).checked_sub(a.min(b))?;
        Ok(if delta.is_negative() {
            (a.max(b), Rational::ZERO.checked_sub(by)?)
        } else {
            (a, by)
        })
    }

    pub(super) fn drag_on(
        &self,
        clocks: &GroupClocks,
        from: Uuid,
        to: Uuid,
        anchor: Rational,
        delta: Rational,
    ) -> Cut<Rational> {
        if delta.is_zero() || share_clock(clocks, Some(from), to) {
            return Ok(delta);
        }
        let a = self.on_clock(clocks, Some(from), to, anchor)?;
        let b = self.on_clock(clocks, Some(from), to, anchor.checked_add(delta)?)?;
        Ok(b.checked_sub(a)?)
    }

    pub(super) fn on_rows(
        &self,
        from: Option<Uuid>,
        rows: &[usize],
        at: Rational,
    ) -> Cut<Vec<(usize, Rational)>> {
        let clocks = GroupClocks::new(&self.comp);
        let on = |r: &usize| Ok((*r, self.on_clock(&clocks, from, self.rows[*r].id, at)?));
        rows.iter().map(on).collect()
    }

    pub(super) fn on_clock(
        &self,
        clocks: &GroupClocks,
        from: Option<Uuid>,
        to: Uuid,
        at: Rational,
    ) -> Cut<Rational> {
        if share_clock(clocks, from, to) {
            return Ok(at);
        }
        let groups = from.map_or(&[][..], |from| clocks.groups(from));
        let rate = self.comp.frame_rate;
        let frame = if groups.is_empty() {
            rate.nearest_frame_at(CompTime(at))
        } else {
            let (end, step) = (self.comp.duration.0.to_f64(), 1.0 / rate.fps());
            let shown = first_shown(&clock_table(groups, end, step), at.to_f64());
            (shown * rate.fps()).round() as i64
        };
        let shown = moment_shown(&self.comp, clocks, to, frame);
        shown.map_or_else(|| self.time(frame), |shown| Ok(shown.0))
    }

    pub(super) fn row_times(&self, from: Option<Uuid>, at: Rational) -> Cut<Vec<Rational>> {
        let clocks = GroupClocks::new(&self.comp);
        self.rows
            .iter()
            .map(|row| self.on_clock(&clocks, from, row.id, at))
            .collect()
    }

    pub(super) fn nearest_edge(
        &self,
        layers: &[LayerReference],
        at: Rational,
        before: bool,
    ) -> Cut<Rational> {
        let clocks = GroupClocks::new(&self.comp);
        let rate = self.comp.frame_rate;
        let mut nearest = None;
        for row in &self.rows {
            if row.locked || (!layers.is_empty() && !layers.iter().any(|l| l.id() == row.id)) {
                continue;
            }
            let groups = clocks.groups(row.id);
            let table = (!groups.is_empty())
                .then(|| clock_table(groups, self.comp.duration.0.to_f64(), 1.0 / rate.fps()));
            let mut offer = |edge: Rational| {
                if (before && edge < at && nearest.is_none_or(|old| edge > old))
                    || (!before && edge > at && nearest.is_none_or(|old| edge < old))
                {
                    nearest = Some(edge);
                }
            };
            for clip in &row.clips {
                for edge in [clip.place_start, clip.place_end()] {
                    if let Some(table) = &table {
                        for pair in table.windows(2) {
                            let ([a, x], [b, y]) = (pair[0], pair[1]);
                            let t = edge.to_f64();
                            if x != y && (x.min(y)..=x.max(y)).contains(&t) {
                                let shown = a + (b - a) * (t - x) / (y - x);
                                offer(self.time((shown * rate.fps()).round() as i64)?);
                            }
                        }
                    } else {
                        offer(edge);
                    }
                }
            }
        }
        nearest.ok_or(BridgeCutResult::Nothing.into())
    }

    pub(super) fn razor_each(
        &mut self,
        from: Option<Uuid>,
        rows: &[usize],
        at: Rational,
        linked: bool,
    ) -> Cut<usize> {
        let times = self.row_times(from, at)?;
        let mut clips = Vec::new();
        for &r in rows {
            clips.extend(self.under_razor(&[r], times[r]));
        }
        let picked: std::collections::HashSet<_> =
            self.chosen(&clips, linked)?.into_iter().collect();
        let pieces = self.cut_on(at, &times, |_, c| picked.contains(&c.id))?;
        Ok(pieces.len())
    }

    pub(super) fn cut_on(
        &mut self,
        at: Rational,
        times: &[Rational],
        picks: impl Fn(usize, &Clip) -> bool,
    ) -> Cut<Vec<sequence::ownership::Division>> {
        self.divisions
            .split_on(&mut self.rows, Some((at, times)), |r, c| {
                picks(r, c).then_some(times[r])
            })
            .ok_or(BridgeCutResult::Uncuttable.into())
    }
}

pub(super) fn edge_at(
    comp: &Composition,
    clocks: &GroupClocks,
    layer: Uuid,
    frame: i64,
) -> impl Fn(Rational) -> bool {
    let rate = comp.frame_rate;
    let fps = rate.fps();
    let groups = clocks.groups(layer);
    let plain = groups.is_empty();
    let from = frame as f64;
    let mut runs = Vec::new();
    if !plain {
        let table = clock_table(groups, comp.duration.0.to_f64(), 1.0 / fps);
        for pair in table.windows(2) {
            let ([a, x], [b, y]) = (pair[0], pair[1]);
            if b > a && b * fps >= from && a * fps < from + 1.0 {
                runs.push((a * fps, b * fps, x * fps, y * fps));
            }
        }
    }
    move |edge| {
        let own = rate.frame_at(CompTime(edge));
        if plain {
            return own == frame;
        }
        let own = own as f64;
        runs.iter().any(|&(a, b, x, y)| {
            if (y - x).abs() < 1e-9 {
                return (own - x).abs() < 1e-3;
            }
            if own < x.min(y) - 1e-7 || own > x.max(y) + 1e-7 {
                return false;
            }
            let shown = a + (own - x) * (b - a) / (y - x);
            let tolerance = (6e-4 * (b - a) / (y - x).abs()).clamp(1e-3, 0.45);
            (shown + tolerance).floor() == from
        })
    }
}

pub(super) fn share_clock(clocks: &GroupClocks, a: Option<Uuid>, b: Uuid) -> bool {
    let groups = a.map_or(&[][..], |a| clocks.groups(a));
    groups
        .iter()
        .map(|g| g.id)
        .eq(clocks.groups(b).iter().map(|g| g.id))
}

fn first_shown(table: &[[f64; 2]], own: f64) -> f64 {
    let mut best = (f64::INFINITY, own);
    for pair in table.windows(2) {
        let ([c0, o0], [c1, o1]) = (pair[0], pair[1]);
        let near = own.clamp(o0.min(o1), o0.max(o1));
        let part = if o0 == o1 {
            0.0
        } else {
            (near - o0) / (o1 - o0)
        };
        let off = (near - own).abs();
        if off < best.0 - 1e-9 {
            best = (off, c0 + (c1 - c0) * part);
        }
    }
    best.1
}
