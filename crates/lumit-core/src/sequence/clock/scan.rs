use super::SourceVisit;
use crate::sequence::Clip;
use crate::time::{CompTime, FrameRate, Rational};

#[derive(Clone, Copy)]
pub(in crate::sequence) struct Grid {
    rate: FrameRate,
    origin: Rational,
    duration: Rational,
    pub first: i64,
    pub end: i64,
}

impl Grid {
    pub fn new(clip: &Clip, rate: FrameRate, offset: Rational) -> Option<Self> {
        let origin = offset.checked_add(clip.place_start).ok()?;
        let duration = clip.place_duration;
        let final_time = origin.checked_add(duration).ok()?;
        let first = rate.frame_at(CompTime(origin));
        let last = rate.frame_at(CompTime(final_time));
        let end = last.checked_add(i64::from(rate.time_of_frame(last).ok()?.0 < final_time))?;
        (first < end).then_some(Self {
            rate,
            origin,
            duration,
            first,
            end,
        })
    }

    fn local(&self, frame: i64) -> Option<Rational> {
        if frame <= self.first {
            return Some(Rational::ZERO);
        }
        if frame >= self.end {
            return Some(self.duration);
        }
        self.rate
            .time_of_frame(frame)
            .ok()?
            .0
            .checked_sub(self.origin)
            .ok()
    }

    pub fn window(
        &self,
        clip: &Clip,
        keys: &[Rational],
        first: i64,
        end: i64,
    ) -> Option<Vec<SourceVisit>> {
        if first >= end {
            return Some(Vec::new());
        }
        let start = self.local(first)?;
        let points = (first.checked_add(1)?..=end).map(|frame| self.local(frame));
        clip.visits_between(keys, start, points)
    }
}

pub struct KeyScan {
    clip: Clip,
    keys: Vec<Rational>,
    grid: Grid,
    cursor: i64,
    edge: Option<SourceVisit>,
}

pub struct KeyPage {
    pub visits: Vec<SourceVisit>,
    pub completed: u64,
    pub total: u64,
}

impl KeyScan {
    pub fn new(
        clip: Clip,
        mut keys: Vec<Rational>,
        rate: FrameRate,
        offset: Rational,
    ) -> Option<Self> {
        keys.sort_unstable();
        keys.dedup();
        let grid = Grid::new(&clip, rate, offset)?;
        Some(Self {
            clip,
            keys,
            grid,
            cursor: grid.first,
            edge: None,
        })
    }

    pub fn advance(&mut self, frames: u32) -> Option<KeyPage> {
        let grid = self.grid;
        let end = self
            .cursor
            .saturating_add(i64::from(frames.max(1)))
            .min(grid.end);
        let mut visits = grid.window(&self.clip, &self.keys, self.cursor, end)?;
        if let Some(mut pending) = self.edge.take() {
            if let Some(first) = visits
                .first_mut()
                .filter(|v| v.source == pending.source && v.first == pending.last)
            {
                pending.last = first.last;
                pending.speed_out = first.speed_out;
                pending.end_exclusive = first.end_exclusive;
                *first = pending;
            } else {
                visits.insert(0, pending);
            }
        }
        if end < grid.end
            && visits
                .last()
                .is_some_and(|v| Some(v.last) == grid.local(end))
        {
            self.edge = visits.pop();
        }
        self.cursor = end;
        Some(KeyPage {
            visits,
            completed: grid.first.abs_diff(end),
            total: grid.first.abs_diff(grid.end),
        })
    }
}
