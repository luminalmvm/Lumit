use super::*;

impl Edit<'_> {
    pub(super) fn ripple_sequences(
        &mut self,
        at: Rational,
        delta: Rational,
        audio_only: bool,
    ) -> Cut {
        for row in self
            .rows
            .iter_mut()
            .filter(|r| r.ripples() && (!audio_only || r.audio_only))
        {
            self.ripple_keys.record(row.id, at, delta);
            row.clips = sequence::shift_from(&row.clips, at, delta)
                .ok_or(BridgeCutResult::Overlap)?
                .into();
        }
        Ok(())
    }

    pub(super) fn ripple(&mut self, at: Rational, delta: Rational) -> Cut {
        self.ripple_sequences(at, delta, false)?;
        self.carry_layers(at, delta)
    }

    pub(super) fn splice_around(
        &mut self,
        primary: &[usize],
        at: Rational,
        delta: Rational,
        primary_edge: Rational,
    ) -> Cut {
        if delta == Rational::ZERO {
            return Ok(());
        }
        let other: Vec<_> = (0..self.rows.len())
            .filter(|r| self.rows[*r].ripples() && !primary.contains(r))
            .collect();
        if delta.is_negative() {
            self.take_span(at.checked_add(delta)?, at, &other, false)?;
        } else {
            self.razor(&other, at, false)?;
        }
        for (r, row) in self.rows.iter_mut().enumerate() {
            if row.ripples() {
                self.ripple_keys.record(row.id, at, delta);
                let edge = if primary.contains(&r) {
                    primary_edge
                } else {
                    at
                };
                row.clips = sequence::shift_from(&row.clips, edge, delta)
                    .ok_or(BridgeCutResult::Overlap)?
                    .into();
            }
        }
        self.carry_layers(at, delta)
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
