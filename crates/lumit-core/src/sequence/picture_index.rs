use super::{Clip, Shown};
use crate::time::Rational;

struct Span {
    start: Rational,
    furthest_end: Rational,
    clip: usize,
}

pub struct PictureIndex(Vec<Span>);

impl PictureIndex {
    pub fn bytes(clips: usize) -> u64 {
        clips.saturating_mul(std::mem::size_of::<Span>()) as u64
    }

    pub fn new(clips: &[Clip], cancelled: impl Fn() -> bool) -> Option<Self> {
        let mut spans = Vec::with_capacity(clips.len());
        for (clip, placement) in clips.iter().enumerate() {
            if cancelled() {
                return None;
            }
            spans.push(Span {
                start: placement.place_start,
                furthest_end: placement.place_end(),
                clip,
            });
        }
        spans.sort_unstable_by_key(|span| (span.start, span.clip));
        let mut previous_start = f64::NEG_INFINITY;
        let mut furthest: Option<Rational> = None;
        for span in &mut spans {
            let start = span.start.to_f64();
            if cancelled() || start < previous_start {
                return None;
            }
            previous_start = start;
            match furthest {
                Some(end) if end.to_f64() >= span.furthest_end.to_f64() => span.furthest_end = end,
                _ => furthest = Some(span.furthest_end),
            }
        }
        Some(Self(spans))
    }

    pub fn covers(&self, clips: &[Clip]) -> bool {
        if self.0.len() != clips.len() {
            return false;
        }
        let mut furthest = None;
        self.0.iter().all(|span| {
            let clip = &clips[span.clip];
            if clip.place_start != span.start {
                return false;
            }
            let end = clip.place_end();
            if furthest.is_none_or(|t: Rational| t.to_f64() < end.to_f64()) {
                furthest = Some(end);
            }
            furthest == Some(span.furthest_end)
        })
    }

    pub fn starting_in(
        &self,
        after: Rational,
        through: Rational,
    ) -> impl Iterator<Item = usize> + '_ {
        let first = self.0.partition_point(|span| span.start <= after);
        let past = self.0.partition_point(|span| span.start <= through);
        self.0
            .get(first..past)
            .into_iter()
            .flatten()
            .map(|span| span.clip)
    }

    pub fn shown_at<'a>(&self, clips: &'a [Clip], layer_time: f64) -> Shown<'a> {
        let past = self
            .0
            .partition_point(|span| span.start.to_f64() <= layer_time);
        let mut live = [usize::MAX; 2];
        for span in self.0[..past].iter().rev() {
            if span.furthest_end.to_f64() <= layer_time {
                break;
            }
            if span.clip < live[1]
                && clips
                    .get(span.clip)
                    .is_some_and(|clip| clip.contains(layer_time))
            {
                if span.clip < live[0] {
                    live = [span.clip, live[0]];
                } else {
                    live[1] = span.clip;
                }
            }
        }
        super::shown(clips, layer_time, live.map(|index| clips.get(index)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::sequence::{ClipSource, Fade, FadeShape};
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
        let index = PictureIndex::new(&clips, || false).unwrap();
        for step in -2..120 {
            let time = f64::from(step) / 4.0;
            assert_eq!(
                index.shown_at(&clips, time),
                crate::sequence::shown_at(&clips, time)
            );
        }
        assert_eq!(
            index.starting_in(at(3), at(9)).collect::<Vec<_>>(),
            [5, 0, 3]
        );

        assert!(index.covers(&clips));
        clips[2].fx = false;
        assert!(index.covers(&clips));
        clips[2].place_start = at(21);
        assert!(!index.covers(&clips));
        clips[2].place_start = at(3);
        clips[2].place_duration = at(30);
        assert!(!index.covers(&clips));

        clips[0].place_start = Rational::new(9_007_199_254_740_995, 4_503_599_627_370_504).unwrap();
        clips[1].place_start = Rational::new(9_007_199_254_740_997, 4_503_599_627_370_505).unwrap();
        assert!(PictureIndex::new(&clips, || false).is_none());
    }
}
