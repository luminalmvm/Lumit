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
            row.clips = sequence::shift_from(&row.clips, at, delta)
                .ok_or(BridgeCutResult::Overlap)?
                .into();
        }
        Ok(())
    }

    pub(super) fn ripple(&mut self, at: Rational, delta: Rational) -> Cut {
        self.ripple_sequences(at, delta, false)?;
        for layer in &mut self.comp.layers {
            let sequence = matches!(layer.kind, LayerKind::Sequence { .. });
            if sequence
                || layer.switches.locked
                || layer.switches.exclude_from_ripple
                || layer.in_point.0 < at
            {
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
