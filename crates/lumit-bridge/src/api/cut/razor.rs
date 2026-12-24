//! The razor in the Cut workspace. A plain footage layer it falls inside is
//! made a Sequence layer first, in the same undo step.

use lumit_core::group::order::GroupOrder;

use super::*;

impl Edit<'_> {
    pub(super) fn razor_at(
        mut self,
        layers: &[LayerReference],
        at_frame: i64,
        linked: bool,
    ) -> Cut {
        let mut rows: Vec<(usize, Rational)> = Vec::new();
        if layers.is_empty() {
            for r in 0..self.rows.len() {
                rows.push((r, self.time_on(Some(self.rows[r].id), at_frame)?));
            }
        }
        for layer in layers {
            let at = self.time_on(Some(layer.id()), at_frame)?;
            let row = match self.row_of(layer.id()) {
                Some(r) => Some(r),
                None => self.sequence_row(layer.id(), at)?,
            };
            rows.extend(row.map(|r| (r, at)));
        }
        rows.sort_by_key(|(_, at)| *at);
        let mut made = 0;
        for rows in rows.chunk_by(|a, b| a.1 == b.1) {
            let at = rows[0].1;
            let rows: Vec<usize> = rows.iter().map(|(r, _)| *r).collect();
            made += self.razor(&rows, at, linked)?;
        }
        if made == 0 {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    /// A plain footage layer that `at` falls inside, as a row of the one clip
    /// [`crate::api::layer::sequenced`] makes of it. The layer becomes a
    /// Sequence layer ahead of the rows when the edit commits. `None` for a
    /// retimed layer, a layer of any other kind, and a time on or outside the
    /// clip's edges. Refused when the time falls inside a locked layer.
    fn sequence_row(&mut self, id: Uuid, at: Rational) -> Cut<Option<usize>> {
        let Some(index) = self.comp.layers.iter().position(|l| l.id == id) else {
            return Ok(None);
        };
        let layer = &self.comp.layers[index];
        // A layer that is not footage, or is retimed, is refused here and the
        // razor leaves it alone.
        let Ok(made) = crate::api::layer::sequenced(layer) else {
            return Ok(None);
        };
        let Some(row) = Row::of(&made)? else {
            return Ok(None);
        };
        if !row
            .clips
            .iter()
            .any(|c| c.place_start < at && at < c.place_end())
        {
            return Ok(None);
        }
        if made.switches.locked {
            return Err(BridgeCutResult::Locked.into());
        }
        let made = GroupOrder::replace(&self.comp, id, made).map_err(BridgeError::OpError)?;
        self.first.extend(made);
        self.rows.push(row);
        Ok(Some(self.rows.len() - 1))
    }
}
