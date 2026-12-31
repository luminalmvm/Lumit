use std::collections::BTreeMap;

use uuid::Uuid;

use crate::captions::Captions;

struct Span {
    start: f64,
    end: f64,
    furthest: f64,
    index: usize,
}

struct Spans(Vec<Span>);

impl Spans {
    fn new(mut spans: Vec<Span>) -> Self {
        spans.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut furthest = f64::NEG_INFINITY;
        for span in &mut spans {
            furthest = furthest.max(span.end);
            span.furthest = furthest;
        }
        Self(spans)
    }

    fn holding(&self, s: f64) -> impl Iterator<Item = usize> + '_ {
        let past = self.0.partition_point(|span| span.start <= s);
        self.0[..past]
            .iter()
            .rev()
            .take_while(move |span| s < span.furthest)
            .filter(move |span| s < span.end)
            .map(|span| span.index)
    }
}

pub(super) struct Index(BTreeMap<Option<Uuid>, Spans>);

impl Index {
    pub(super) fn new(captions: &Captions) -> Self {
        let mut by_item: BTreeMap<Option<Uuid>, Vec<Span>> = BTreeMap::new();
        for (index, cue) in captions.cues.iter().enumerate() {
            let cues = by_item.entry(captions.source.and(cue.item)).or_default();
            let (start, end) = (cue.start.to_f64(), cue.end.to_f64());
            cues.push(Span {
                start,
                end,
                furthest: end,
                index,
            });
        }
        let by_item = by_item.into_iter();
        Self(by_item.map(|(i, cues)| (i, Spans::new(cues))).collect())
    }

    pub(super) fn cues_at(&self, item: Option<Uuid>, s: f64) -> impl Iterator<Item = usize> + '_ {
        let cues = self.0.get(&item).into_iter();
        cues.flat_map(move |cues| cues.holding(s))
    }
}
