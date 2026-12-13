use super::Clip;
use crate::time::Rational;
use std::ops::Range;
use std::sync::Arc;

#[derive(Debug)]
pub(super) struct Span {
    clip: u32,
    through: u32,
}

#[derive(Clone, Debug)]
pub(super) enum PictureIndex {
    Scan,
    Ordered,
    Sorted(Arc<Vec<Span>>),
}

fn ordered(left: Rational, right: Rational) -> bool {
    left <= right && left.to_f64() <= right.to_f64()
}

impl PictureIndex {
    pub(super) fn new(clips: &[Clip]) -> Self {
        if clips.len() < 16 {
            return Self::Scan;
        }
        let mut prior = None;
        let mut natural = true;
        for clip in clips {
            let start = clip.place_start;
            let end = clip.place_end();
            if prior.is_some_and(|(s, e)| !ordered(s, start) || !ordered(e, end)) {
                natural = false;
                break;
            }
            prior = Some((start, end));
        }
        if natural {
            return Self::Ordered;
        }
        let Ok(count) = u32::try_from(clips.len()) else {
            return Self::Scan;
        };
        let mut spans = Vec::new();
        if spans.try_reserve_exact(clips.len()).is_err() {
            return Self::Scan;
        }
        spans.extend((0..count).map(|clip| Span {
            clip,
            through: clip,
        }));
        spans.sort_unstable_by_key(|s| (clips[s.clip as usize].place_start, s.clip));
        let mut prior = None;
        let mut last_start = f64::NEG_INFINITY;
        for span in &mut spans {
            let clip = &clips[span.clip as usize];
            let start = clip.place_start.to_f64();
            if start < last_start {
                return Self::Scan;
            }
            last_start = start;
            let end = clip.place_end();
            match prior {
                Some((through, limit)) if end <= limit => {
                    if !ordered(end, limit) {
                        return Self::Scan;
                    }
                    span.through = through;
                }
                Some((_, limit)) if !ordered(limit, end) => return Self::Scan,
                _ => prior = Some((span.clip, end)),
            }
        }
        Self::Sorted(Arc::new(spans))
    }

    pub(super) fn supports(&self, clips: &[Clip], range: Range<usize>, insert: &[Clip]) -> bool {
        match self {
            Self::Scan => clips.len() - range.len() + insert.len() < 16,
            Self::Ordered => {
                let mut previous = range.start.checked_sub(1).and_then(|i| clips.get(i));
                for clip in insert.iter().chain(clips.get(range.end)) {
                    if previous.is_some_and(|prior| {
                        !ordered(prior.place_start, clip.place_start)
                            || !ordered(prior.place_end(), clip.place_end())
                    }) {
                        return false;
                    }
                    previous = Some(clip);
                }
                true
            }
            Self::Sorted(_) => {
                range.len() == insert.len()
                    && clips[range].iter().zip(insert).all(|(a, b)| {
                        a.place_start == b.place_start && a.place_duration == b.place_duration
                    })
            }
        }
    }

    fn original(&self, index: usize) -> usize {
        match self {
            Self::Sorted(spans) => spans[index].clip as usize,
            _ => index,
        }
    }

    fn range(
        &self,
        clips: &[Clip],
        starts: impl Fn(Rational) -> bool,
        finished: impl Fn(Rational) -> bool,
    ) -> Range<usize> {
        let (first, past) = match self {
            Self::Scan => return 0..clips.len(),
            Self::Ordered => {
                let past = clips.partition_point(|c| starts(c.place_start));
                let first = clips[..past].partition_point(|c| finished(c.place_end()));
                (first, past)
            }
            Self::Sorted(spans) => {
                let past = spans.partition_point(|s| starts(clips[s.clip as usize].place_start));
                let first = spans[..past]
                    .partition_point(|s| finished(clips[s.through as usize].place_end()));
                (first, past)
            }
        };
        first..past
    }

    pub(super) fn starting_in<'a>(
        &'a self,
        clips: &'a [Clip],
        after: Rational,
        through: Rational,
    ) -> impl Iterator<Item = &'a Clip> {
        let range = match self {
            Self::Scan => 0..clips.len(),
            Self::Ordered => {
                clips.partition_point(|c| c.place_start <= after)
                    ..clips.partition_point(|c| c.place_start <= through)
            }
            Self::Sorted(spans) => {
                spans.partition_point(|s| clips[s.clip as usize].place_start <= after)
                    ..spans.partition_point(|s| clips[s.clip as usize].place_start <= through)
            }
        };
        range
            .map(move |i| &clips[self.original(i)])
            .filter(move |c| c.place_start > after && c.place_start <= through)
    }

    pub(super) fn live<'a>(&self, clips: &'a [Clip], lt: f64) -> [Option<&'a Clip>; 2] {
        let mut live = [usize::MAX; 2];
        for i in self.range(
            clips,
            |start| start.to_f64() <= lt,
            |end| end.to_f64() <= lt,
        ) {
            let index = self.original(i);
            if index < live[1] && clips[index].contains(lt) {
                if index < live[0] {
                    live = [index, live[0]];
                } else {
                    live[1] = index;
                }
                if !matches!(self, Self::Sorted(_)) && live[1] != usize::MAX {
                    break;
                }
            }
        }
        live.map(|i| clips.get(i))
    }

    pub(super) fn joined(&self, clips: &[Clip], clip: &Clip, edge: Rational, head: bool) -> bool {
        let before = |at: Rational| if head { at <= edge } else { at < edge };
        self.range(clips, before, before).any(|i| {
            let other = &clips[self.original(i)];
            other.id != clip.id && before(other.place_start) && !before(other.place_end())
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::sequence::{shown_at, ClipSource, Fade, FadeShape, Shown};
    use uuid::Uuid;

    #[test]
    fn indexed_sequence_preserves_dissolves_and_which_clips_are_drawn() {
        let at = |n| Rational::new(n, 1).unwrap();
        let source = ClipSource::Comp(Uuid::from_u128(42));
        let mut clips = [(9, 4), (0, 5), (3, 5), (9, 2), (25, 2), (5, 1)]
            .into_iter()
            .map(|(start, duration)| {
                Clip::new(source, at(0), at(duration), at(start), at(duration))
            })
            .collect::<Vec<_>>();
        for clip in &mut clips {
            clip.fade_in = Fade {
                seconds: at(1),
                shape: FadeShape::Linear,
            };
            clip.fade_out = clip.fade_in;
        }
        let mut row = super::super::list::Clips::from(clips.clone());
        let sample = |shown: Shown<'_>| match shown {
            Shown::Nothing => None,
            Shown::One { clip, gain } => Some((clip.id, None, gain, 1.0)),
            Shown::Two {
                outgoing,
                incoming,
                gain,
                opacity,
            } => Some((outgoing.id, Some(incoming.id), gain, opacity)),
        };
        let check = |row: &super::super::list::Clips| {
            for step in -2..160 {
                let time = f64::from(step) / 4.0;
                let mut full = row.iter().filter(|c| c.contains(time));
                let live = [full.next(), full.next()];
                assert_eq!(row.index().live(row, time), live);
                let shown = shown_at(row, time);
                let compact = row.for_picture(shown, true);
                assert_eq!(sample(shown), sample(shown_at(&compact, time)));
                for clip in live.into_iter().flatten() {
                    assert_eq!(
                        row.index().joined(row, clip, clip.place_start, true),
                        row.iter().any(|o| o.id != clip.id
                            && o.place_start <= clip.place_start
                            && o.place_end() > clip.place_start)
                    );
                    assert_eq!(
                        row.index().joined(row, clip, clip.place_end(), false),
                        row.iter().any(|o| o.id != clip.id
                            && o.place_start < clip.place_end()
                            && o.place_end() >= clip.place_end())
                    );
                }
            }
        };
        check(&row);
        for i in 0..32 {
            row.push(Clip::new(source, at(0), at(1), at(40 + i), at(1)));
        }
        check(&row);
        assert_eq!(
            row.starting_in(at(3), at(9))
                .map(|c| c.id)
                .collect::<Vec<_>>(),
            [clips[5].id, clips[0].id, clips[3].id]
        );
        let saved = row.clone();
        row[2].place_start = at(21);
        check(&row);
        row[2].place_duration = at(30);
        check(&row);
        check(&saved);
        row[0].place_start = Rational::new(9_007_199_254_740_995, 4_503_599_627_370_504).unwrap();
        row[1].place_start = Rational::new(9_007_199_254_740_997, 4_503_599_627_370_505).unwrap();
        assert!(matches!(row.index(), PictureIndex::Scan));
        check(&row);
        row.retain(|c| c.place_start >= at(40));
        for c in &mut row {
            c.place_start = c.place_start.checked_sub(at(40)).unwrap();
        }
        assert!(matches!(row.index(), PictureIndex::Ordered));
        check(&row);
        let old = row.clone();
        let mut moved = row[4].clone();
        moved.place_duration = at(15);
        row.replace_span(4..5, &[moved]).unwrap();
        check(&row);
        check(&old);
        row.reverse();
        check(&row);
        let mut updated = row[11].clone();
        updated.fx = false;
        row.replace_span(11..12, &[updated]).unwrap();
        check(&row);
        row.replace_span(0..2, &[]).unwrap();
        check(&row);
    }
}
