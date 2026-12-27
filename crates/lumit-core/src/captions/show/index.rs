use std::collections::BTreeMap;

use uuid::Uuid;

use crate::captions::{cues::Cue, Captions};

const MARGIN: f64 = 1e-3;

type Stretch = (f64, f64);

struct Span {
    start: f64,
    end: f64,
    furthest: f64,
    index: usize,
}

struct Spans(Vec<Span>);

impl Spans {
    fn new(of: impl IntoIterator<Item = (usize, Stretch)>) -> Self {
        let mut spans: Vec<Span> = of
            .into_iter()
            .map(|(index, (start, end))| Span {
                start,
                end,
                furthest: end,
                index,
            })
            .collect();
        spans.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut furthest = f64::NEG_INFINITY;
        for span in &mut spans {
            furthest = furthest.max(span.end);
            span.furthest = furthest;
        }
        Self(spans)
    }

    fn meeting(&self, (from, to): Stretch) -> impl Iterator<Item = &Span> + '_ {
        let (from, to) = (from - MARGIN, to + MARGIN);
        let past = self.0.partition_point(|s| s.start <= to);
        self.0[..past]
            .iter()
            .rev()
            .take_while(move |s| s.furthest >= from)
            .filter(move |s| s.end >= from)
    }
}

fn said_over(cue: &Cue) -> Stretch {
    let ends = [cue.start, cue.end];
    let words = cue.words.iter().map(|w| w.start);
    words
        .chain(ends)
        .map(|t| t.to_f64())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), t| {
            (from.min(t), to.max(t))
        })
}

pub(super) struct Index(BTreeMap<Option<Uuid>, Spans>);

impl Index {
    pub(super) fn new(captions: &Captions) -> Self {
        let mut by_item: BTreeMap<Option<Uuid>, Vec<(usize, Stretch)>> = BTreeMap::new();
        for (index, cue) in captions.cues.iter().enumerate() {
            let cues = by_item.entry(captions.source.and(cue.item)).or_default();
            cues.push((index, said_over(cue)));
        }
        let by_item = by_item.into_iter();
        Self(by_item.map(|(i, cues)| (i, Spans::new(cues))).collect())
    }

    pub(super) fn cues_at(&self, item: Option<Uuid>, s: f64) -> impl Iterator<Item = usize> + '_ {
        let cues = self.0.get(&item).into_iter();
        cues.flat_map(move |cues| cues.meeting((s, s)))
            .filter(move |cue| cue.start <= s && s < cue.end)
            .map(|cue| cue.index)
    }
}
