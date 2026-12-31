use super::{io, Arc, MixPeaks, MixPeaksWriter, MixPlan, Signal, BLOCK_FRAMES};

fn common_prefix(previous: &MixPlan, next: &MixPlan) -> usize {
    if !previous.racks.is_empty()
        || !next.racks.is_empty()
        || previous.nodes != next.nodes
        || previous.master != next.master
        || previous.ceiling != next.ceiling
    {
        return 0;
    }
    let mut through = previous.total_frames.min(next.total_frames);
    for i in 0..previous.clips.len().max(next.clips.len()) {
        let a = previous.clips.get(i);
        let b = next.clips.get(i);
        if let (Some(a), Some(b)) = (a, b) {
            if a.start_frame == b.start_frame
                && a.src_start == b.src_start
                && a.node == b.node
                && a.silent == b.silent
                && a.gain == b.gain
                && Arc::ptr_eq(&a.source, &b.source)
                && a.envelope == b.envelope
            {
                if a.len != b.len {
                    through = through.min(
                        a.start_frame
                            .saturating_add_unsigned(a.len.min(b.len) as u64)
                            .max(0) as usize,
                    );
                }
                continue;
            }
        }
        for clip in [a, b].into_iter().flatten() {
            through = through.min(clip.start_frame.max(0) as usize);
        }
        if through == 0 {
            break;
        }
    }
    through
}

impl Signal {
    fn keep(&mut self, frames: usize) -> io::Result<()> {
        let peaks = self
            .peaks
            .get_mut()
            .map_err(|_| io::Error::other("mix peaks"))?;
        let count = frames / BLOCK_FRAMES;
        if count > peaks.blocks.len() || !frames.is_multiple_of(BLOCK_FRAMES) {
            return Err(io::Error::other("incomplete mix"));
        }
        peaks.frames = frames;
        peaks.blocks.truncate(count);
        for (level, range) in peaks.ranges.iter_mut().enumerate() {
            range.truncate(count >> level);
        }
        let (file, len) = self
            .spool
            .get_mut()
            .map_err(|_| io::Error::other("mix spool"))?;
        *len = peaks
            .blocks
            .iter()
            .rev()
            .find(|block| block.bytes != 0)
            .map_or(0, |block| block.offset + block.bytes as u64);
        file.set_len(*len)
    }
}

impl MixPeaksWriter {
    pub(super) fn checkpoint(&mut self, index: &MixPeaks) {
        let plan = self.render.plan();
        if !plan.racks.is_empty() || !self.frames.is_multiple_of(BLOCK_FRAMES) {
            return;
        }
        let bytes =
            4096 + plan.nodes.len() * 96 + self.render.latency() * (24 + 8 * index.buses.len());
        let capacity = (32 * 1024 * 1024 / bytes).max(1);
        let interval = self.total.div_ceil(capacity).max(self.rate as usize * 2);
        let last = self.history.last().map_or(0, |entry| entry.0);
        if self.frames.saturating_sub(last) >= interval {
            self.history.push((self.frames, self.render.history()));
        }
    }

    pub fn reusable(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn restart(
        mut self,
        mut index: MixPeaks,
        buses: &[u16],
        plan: Arc<MixPlan>,
        rate: u32,
    ) -> io::Result<(MixPeaks, Self)> {
        if self.rate != rate || !index.buses.keys().copied().eq(buses.iter().copied()) {
            let blank = MixPeaks::new(buses.iter().copied())?;
            let writer = blank.writer(plan, rate);
            return Ok((blank, writer));
        }
        let through =
            common_prefix(self.render.plan(), &plan).saturating_sub(self.render.latency());
        let mut next = index.writer(plan, rate);
        self.history.retain(|(at, _)| *at <= through);
        if let Some((frame, history)) = self.history.pop() {
            next.render.resume(frame, history);
            next.frames = frame;
            next.history = self.history;
            next.history.push((frame, next.render.history()));
        }
        index.master.keep(next.frames)?;
        for bus in index.buses.values_mut() {
            bus.keep(next.frames)?
        }
        Ok((index, next))
    }
}
