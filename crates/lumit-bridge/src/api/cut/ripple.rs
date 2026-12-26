use super::*;

impl Edit<'_> {
    pub(super) fn ripple(&mut self, at: Rational, delta: Rational) -> Cut {
        self.ripple_by(|_, _, _| Ok((at, delta)))
    }

    pub(super) fn ripple_sound(&mut self, at: Rational, delta: Rational) -> Cut {
        let clocks = lumit_core::group::retime::GroupClocks::new(&self.comp);
        let moves = (self.rows.iter())
            .map(|row| self.moved_on(&clocks, None, row.id, at, delta))
            .collect::<Cut<Vec<_>>>()?;
        for (row, (at, by)) in self.rows.iter_mut().zip(moves) {
            if row.audio_only && row.ripples() {
                self.ripple_keys.record(row.id, at, by);
                row.clips = sequence::shift_from(&row.clips, at, by)
                    .ok_or(BridgeCutResult::Overlap)?
                    .into();
            }
        }
        Ok(())
    }

    pub(super) fn splice_around(
        &mut self,
        primary: &[usize],
        from: Option<Uuid>,
        at: Rational,
        delta: Rational,
        primary_edge: Rational,
    ) -> Cut {
        if delta == Rational::ZERO {
            return Ok(());
        }
        let clocks = lumit_core::group::retime::GroupClocks::new(&self.comp);
        let ids = self.rows.iter().map(|row| row.id);
        let mut moves = ids
            .chain(self.comp.layers.iter().map(|l| l.id))
            .map(|id| self.moved_on(&clocks, from, id, at, delta))
            .collect::<Cut<Vec<_>>>()?;
        let edges = (self.rows.iter().enumerate())
            .map(|(r, row)| {
                if primary.contains(&r) {
                    self.on_clock(&clocks, from, row.id, primary_edge)
                } else {
                    Ok(moves[r].0)
                }
            })
            .collect::<Cut<Vec<_>>>()?;
        let layers = moves.split_off(self.rows.len());
        let mut other: Vec<_> = (0..self.rows.len())
            .filter(|r| self.rows[*r].ripples() && !primary.contains(r))
            .map(|r| (moves[r], r))
            .collect();
        other.sort_unstable();
        for same in other.chunk_by(|a, b| a.0 == b.0) {
            let (at, by) = same[0].0;
            let rows: Vec<usize> = same.iter().map(|(_, r)| *r).collect();
            if by.is_negative() {
                self.take_span(at.checked_add(by)?, at, &rows, false)?;
            } else {
                self.razor(&rows, at, false)?;
            }
        }
        for ((row, (at, by)), edge) in self.rows.iter_mut().zip(moves).zip(edges) {
            if row.ripples() {
                self.ripple_keys.record(row.id, at, by);
                row.clips = sequence::shift_from(&row.clips, edge, by)
                    .ok_or(BridgeCutResult::Overlap)?
                    .into();
            }
        }
        self.carry_on_clocks(layers.into_iter())
    }

    pub(super) fn carry_layers(&mut self, at: Rational, delta: Rational) -> Cut {
        self.carry_on_clocks(std::iter::repeat((at, delta)))
    }

    pub(super) fn ripple_by(
        &mut self,
        on: impl Fn(&Self, &lumit_core::group::retime::GroupClocks, Uuid) -> Cut<(Rational, Rational)>,
    ) -> Cut {
        let clocks = lumit_core::group::retime::GroupClocks::new(&self.comp);
        let ids = self.rows.iter().map(|row| row.id);
        let ids: Vec<Uuid> = ids.chain(self.comp.layers.iter().map(|l| l.id)).collect();
        let mut moves = Vec::with_capacity(ids.len());
        for id in ids {
            moves.push(on(self, &clocks, id)?);
        }
        let mut moves = moves.into_iter();
        for (row, (at, delta)) in self.rows.iter_mut().zip(moves.by_ref()) {
            if !row.ripples() {
                continue;
            }
            self.ripple_keys.record(row.id, at, delta);
            row.clips = sequence::shift_from(&row.clips, at, delta)
                .ok_or(BridgeCutResult::Overlap)?
                .into();
        }
        self.carry_on_clocks(moves)
    }

    fn carry_on_clocks(&mut self, moves: impl Iterator<Item = (Rational, Rational)>) -> Cut {
        for (layer, (at, delta)) in self.comp.layers.iter_mut().zip(moves) {
            let sequence = matches!(layer.kind, LayerKind::Sequence { .. });
            if sequence || layer.switches.locked || layer.switches.exclude_from_ripple {
                continue;
            }
            if layer.in_point.0 < at {
                if layer.out_point.0 > at.min(at.checked_add(delta)?) {
                    self.ripple_keys.record(layer.id, at, delta);
                }
                continue;
            }
            layer.in_point = CompTime(layer.in_point.0.checked_add(delta)?);
            layer.out_point = CompTime(layer.out_point.0.checked_add(delta)?);
            layer.start_offset = CompTime(layer.start_offset.0.checked_add(delta)?);
            if !self.carried.contains(&layer.id) {
                self.carried.push(layer.id);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
