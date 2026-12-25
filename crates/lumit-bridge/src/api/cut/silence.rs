use super::transcript::BridgeFrameSpan;
use super::*;
use lumit_core::time::FrameRate;
use std::collections::HashSet;

struct SourceClip {
    layer: LayerReference,
    clip: Clip,
    start: i64,
    end: i64,
}

struct Window {
    start: i64,
    levels: Vec<f32>,
}

#[frb(opaque)]
pub struct SilenceScan {
    comp: CompositionReference,
    revision: u64,
    rate: FrameRate,
    ids: Vec<Uuid>,
    sources: Vec<SourceClip>,
    windows: Vec<Window>,
    done: i64,
    total: i64,
    spans: Vec<BridgeFrameSpan>,
}

impl CompositionReference {
    pub fn scan_silence(&self, clips: Vec<Uuid>) -> Result<SilenceScan, BridgeError> {
        let (base, revision) = self
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot_and_revision();
        let mut comp = base
            .comp(self.id())
            .ok_or(BridgeError::InvalidComp)?
            .clone();
        let rows = sequence::edit::project(&mut comp).map_err(|_| BridgeError::InvalidLayer)?;
        let ids = sequence::selection::resolve(rows.iter().flat_map(|r| &r.clips), &clips, true)
            .ok_or(BridgeError::InvalidLayer)?;
        let selected: HashSet<_> = ids.iter().copied().collect();
        let rate = comp.frame_rate;
        let mut sources = Vec::new();
        let mut total = 0i64;
        for row in rows.iter().filter(|r| r.audio_only) {
            for clip in row.clips.iter().filter(|c| selected.contains(&c.id)) {
                let mut start = rate.frame_at(CompTime(clip.place_start));
                if rate
                    .time_of_frame(start)
                    .map_err(|_| BridgeError::InvalidTime)?
                    .0
                    < clip.place_start
                {
                    start += 1;
                }
                let end = rate.frame_at(CompTime(clip.place_end()));
                if end <= start {
                    continue;
                }
                total = total
                    .checked_add(end - start)
                    .ok_or(BridgeError::InvalidTime)?;
                sources.push(SourceClip {
                    layer: LayerReference::new(self.project_id(), self.id(), row.id),
                    clip: clip.clone(),
                    start,
                    end,
                });
            }
        }
        if sources.is_empty() {
            return Err(BridgeError::InvalidLayer);
        }
        sources.sort_by_key(|s| std::cmp::Reverse(s.start));
        Ok(SilenceScan {
            comp: self.clone(),
            revision,
            rate,
            ids,
            sources,
            windows: Vec::new(),
            done: 0,
            total,
            spans: Vec::new(),
        })
    }
}

impl SilenceScan {
    pub fn advance(&mut self) -> Result<f64, BridgeError> {
        let Some(source) = self.sources.last_mut() else {
            return Ok(1.0);
        };
        let start = source.start;
        let end = source.end.min(start.saturating_add(2048));
        let n = (end - start) as usize;
        let seconds = |i| {
            self.rate
                .time_of_frame(i)
                .map(|t| t.0.to_f64())
                .map_err(|_| BridgeError::InvalidTime)
        };
        let peaks = source.layer.footage_peaks(
            &source.clip,
            seconds(start)?,
            seconds(end)?,
            n as u32,
            false,
            true,
        )?;
        if peaks.buckets as usize != n
            || peaks.channels == 0
            || peaks.values.len() != 3 * n * peaks.channels as usize
            || !peaks.values.iter().all(|v| v.is_finite())
        {
            return Err(BridgeError::MediaPathUnresolved);
        }
        let origin = source.clip.place_start.to_f64();
        let window = &mut self.windows;
        if window
            .last()
            .is_none_or(|w| start > w.start + w.levels.len() as i64)
        {
            window.push(Window {
                start,
                levels: Vec::new(),
            });
        }
        let w = window.last_mut().ok_or(BridgeError::InvalidTime)?;
        let offset = (start - w.start) as usize;
        w.levels.resize(w.levels.len().max(offset + n), 0.);
        for channel in peaks.values.chunks_exact(3 * n) {
            for (i, (dest, triple)) in w.levels[offset..]
                .iter_mut()
                .zip(channel.chunks_exact(3))
                .enumerate()
            {
                let local = seconds(start + i as i64)? - origin;
                let gain = 10f32.powf(source.clip.gain_db.value_at(local) as f32 / 20.);
                *dest = dest.max(triple[0].abs().max(triple[1].abs()) * gain);
            }
        }
        source.start = end;
        if end == source.end {
            self.sources.pop();
        }
        self.done += n as i64;
        Ok(self.done as f64 / self.total as f64)
    }

    pub fn preview(
        &mut self,
        threshold_db: f64,
        minimum: i64,
        before: i64,
        after: i64,
    ) -> Result<Vec<BridgeFrameSpan>, BridgeError> {
        if !self.sources.is_empty()
            || !(-100.0..=0.0).contains(&threshold_db)
            || minimum < 1
            || before < 0
            || after < 0
        {
            return Err(BridgeError::InvalidParam);
        }
        self.spans.clear();
        let threshold = 10f32.powf(threshold_db as f32 / 20.);
        for w in &self.windows {
            let mut first = 0;
            for (i, level) in w.levels.iter().copied().chain([f32::INFINITY]).enumerate() {
                if level < threshold {
                    continue;
                }
                let length = i as i64 - first;
                if length >= minimum && length > before.saturating_add(after) {
                    self.spans.push(BridgeFrameSpan {
                        start_frame: w.start + first + after,
                        end_frame: w.start + i as i64 - before,
                    });
                }
                first = i as i64 + 1;
            }
        }
        Ok(self.spans.clone())
    }

    pub fn apply(&self) -> Result<BridgeCutResult, BridgeError> {
        cut(&self.comp, |mut edit| {
            if self.revision != edit.revision {
                return Err(BridgeCutResult::Stale.into());
            }
            if self.spans.is_empty() {
                return Err(BridgeCutResult::Nothing.into());
            }
            let ids: HashSet<_> = edit.chosen(&self.ids, true)?.into_iter().collect();
            let rows: Vec<_> = edit
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.clips.iter().any(|c| ids.contains(&c.id)).then_some(i))
                .collect();
            let spans = self
                .spans
                .iter()
                .map(|s| Ok((edit.time(s.start_frame)?, edit.time(s.end_frame)?)))
                .collect::<Cut<Vec<_>>>()?;
            for &r in &rows {
                for clip in edit.rows[r].clips.iter().filter(|c| !ids.contains(&c.id)) {
                    let i = spans.partition_point(|(_, end)| *end <= clip.place_start);
                    if spans
                        .get(i)
                        .is_some_and(|(start, _)| *start < clip.place_end())
                    {
                        return Err(BridgeCutResult::Overlap.into());
                    }
                }
            }
            let rows: Vec<_> = (0..edit.rows.len())
                .filter(|r| rows.contains(r) || edit.rows[*r].ripples())
                .collect();
            let mut shift = Rational::ZERO;
            let mut edges = Vec::new();
            for &(a, b) in &spans {
                edges.push(a.checked_sub(shift)?);
                shift = shift.checked_add(b.checked_sub(a)?)?;
            }
            for &(a, b) in spans.iter().rev() {
                edit.take_span(a, b, &rows, false)?;
                let delta = a.checked_sub(b)?;
                for &r in &rows {
                    edit.ripple_keys.record(edit.rows[r].id, b, delta);
                }
                edit.carry_layers(b, delta)?;
            }
            for &r in &rows {
                for clip in &mut edit.rows[r].clips {
                    let i = spans.partition_point(|(_, b)| *b <= clip.place_start);
                    if i > 0 {
                        let shift = spans[i - 1].1.checked_sub(edges[i - 1])?;
                        clip.place_start = clip.place_start.checked_sub(shift)?;
                    }
                }
            }
            edit.fade_cuts(rows, &edges);
            edit.commit()
        })
    }
}
