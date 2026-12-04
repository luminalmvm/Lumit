use super::*;

impl Row {
    pub(super) fn ripples(&self) -> bool {
        !self.locked && !self.exclude_from_ripple
    }
}

impl Edit<'_> {
    /// The ripple rule. On every participating Sequence layer the clips starting
    /// at or after `at` move by `delta`, and a clip that only straddles `at`
    /// stays. Layers of every other kind that start at or after `at` are
    /// carried the same way, keys and all. Refused whole if a moved clip
    /// would land on one that stayed.
    pub(super) fn ripple(&mut self, at: Rational, delta: Rational) -> Cut {
        for row in self.rows.iter_mut().filter(|r| r.ripples()) {
            row.clips =
                sequence::shift_from(&row.clips, at, delta).ok_or(BridgeCutResult::Overlap)?;
        }
        for layer in &mut self.comp.layers {
            let sequence = matches!(layer.kind, LayerKind::Sequence { .. });
            if sequence
                || layer.switches.locked
                || layer.switches.exclude_from_ripple
                || layer.in_point.0 < at
            {
                continue;
            }
            // The layer's own zero moves with its span, so its keyframes and
            // its source stay where they were against its bar.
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
