use std::collections::HashMap;

use super::*;

impl Edit<'_> {
    pub(super) fn grown(&self) -> Cut<Option<Rational>> {
        let end = self.comp.duration.0;
        let clips = (self.rows.iter()).flat_map(|row| row.clips.iter().map(|c| (row.id, c)));
        let past: Vec<(Uuid, &Clip)> = clips.filter(|(_, c)| c.place_end() > end).collect();
        if past.is_empty() {
            return Ok(None);
        }
        let mut before: Vec<(Uuid, Clip)> = Vec::new();
        for layer in &self.comp.layers {
            if let Some(row) = Row::of(layer)? {
                before.extend(row.clips.into_iter().map(|c| (row.id, c)));
            }
        }
        let mut same: HashMap<Uuid, &Clip> = HashMap::with_capacity(before.len());
        for (_, b) in &before {
            same.entry(b.id).or_insert(b);
        }
        let later = |(row, c): &(Uuid, &Clip)| {
            let held = |(on, b): &(Uuid, Clip)| {
                on == row
                    && b.source == c.source
                    && b.place_start <= c.place_start
                    && b.place_end() >= c.place_end()
            };
            same.get(&c.id).map_or_else(
                || !before.iter().any(held),
                |b| c.place_end() > b.place_end(),
            )
        };
        let last = past.into_iter().filter(later).map(|(_, c)| c.place_end());
        let Some(last) = last.max() else {
            return Ok(None);
        };
        self.time(self.frame_up(last)?).map(Some)
    }
}
