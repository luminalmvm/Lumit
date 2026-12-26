use super::{MixPlan, PlacedClip};

fn end(clip: &PlacedClip) -> i64 {
    clip.start_frame
        .saturating_add(i64::try_from(clip.len).unwrap_or(i64::MAX))
}

impl MixPlan {
    pub(crate) fn index_clips(&mut self) {
        self.breaks.clear();
        if self.clips.len() < 32 {
            return;
        }
        self.breaks
            .extend(self.clips.windows(2).enumerate().filter_map(|(i, pair)| {
                (pair[0].start_frame > pair[1].start_frame || end(&pair[0]) > end(&pair[1]))
                    .then_some(i + 1)
            }));
        self.breaks.push(self.clips.len());
    }

    pub(crate) fn clips_in(
        &self,
        from: usize,
        to: usize,
        tails: bool,
    ) -> impl Iterator<Item = (usize, &PlacedClip)> {
        let indexed = self.breaks.last() == Some(&self.clips.len());
        let tail = if tails && indexed {
            self.racks
                .iter()
                .filter(|r| r.input_clip.is_some())
                .map(|r| r.ring.tail())
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        let from = i64::try_from(from)
            .unwrap_or(i64::MAX)
            .saturating_sub(tail as i64);
        let to = i64::try_from(to).unwrap_or(i64::MAX);
        let mut from_clip = 0;
        let all = self.clips.len();
        let breaks = if indexed { &self.breaks[..] } else { &[][..] };
        breaks
            .iter()
            .copied()
            .chain((!indexed).then_some(all))
            .flat_map(move |until| {
                let base = from_clip;
                from_clip = until;
                let run = &self.clips[base..until];
                let (first, last) = if indexed && run.len() > 8 {
                    let first = run.partition_point(|c| end(c) <= from);
                    let last = first + run[first..].partition_point(|c| c.start_frame < to);
                    (base + first, base + last)
                } else {
                    (base, until)
                };
                (first..last).map(|i| (i, &self.clips[i]))
            })
            .filter(|(_, clip)| !clip.silent)
    }
}
