use std::collections::BTreeMap;

use uuid::Uuid;

use crate::{
    captions::{cues::Cue, Captions},
    group::retime::GroupClocks,
    model::{Document, Layer, LayerKind},
    sequence::{Clip, ClipSource},
};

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

    fn indices(&self, over: Stretch) -> Vec<usize> {
        let mut found: Vec<usize> = self.meeting(over).map(|s| s.index).collect();
        found.sort_unstable();
        found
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

fn trim(clip: &Clip) -> Stretch {
    let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
    (a.min(b), a.max(b))
}

pub(super) struct Cues {
    by_item: BTreeMap<Option<Uuid>, Spans>,
    in_comps: BTreeMap<(Uuid, Option<Uuid>), Option<Spans>>,
}

impl Cues {
    pub(super) fn new(captions: &Captions) -> Self {
        let mut by_item: BTreeMap<Option<Uuid>, Vec<(usize, Stretch)>> = BTreeMap::new();
        for (index, cue) in captions.cues.iter().enumerate() {
            let cues = by_item.entry(captions.source.and(cue.item)).or_default();
            cues.push((index, said_over(cue)));
        }
        let by_item = by_item.into_iter();
        Self {
            by_item: by_item.map(|(i, cues)| (i, Spans::new(cues))).collect(),
            in_comps: BTreeMap::new(),
        }
    }

    pub(super) fn in_comp(
        &mut self,
        doc: &Document,
        clip: &Clip,
        over: Stretch,
    ) -> Option<Vec<usize>> {
        let key = (clip.source.id(), clip.angle);
        if !self.in_comps.contains_key(&key) {
            let spans = self.across(doc, clip);
            self.in_comps.insert(key, spans);
        }
        let spans = self.in_comps.get(&key)?.as_ref()?;
        Some(spans.indices(over))
    }

    fn across(&self, doc: &Document, clip: &Clip) -> Option<Spans> {
        let ClipSource::Comp(id) = clip.source else {
            return None;
        };
        if !GroupClocks::new(doc.comp(id)?).is_empty() {
            return None;
        }
        let mut spans: BTreeMap<usize, Stretch> = BTreeMap::new();
        let mut add = |item: Uuid, window: Stretch, by: f64| {
            let Some(cues) = self.by_item.get(&Some(item)) else {
                return;
            };
            for cue in cues.meeting(window) {
                let (start, end) = (cue.start + by, cue.end + by);
                let held = spans.entry(cue.index).or_insert((start, end));
                *held = (held.0.min(start), held.1.max(end));
            }
        };
        for layer in crate::multicam::heard_layers(doc, clip) {
            let offset = layer.start_offset.0.to_f64();
            match &layer.kind {
                LayerKind::Footage { item } if layer.retime.is_none() => {
                    add(*item, (f64::NEG_INFINITY, f64::INFINITY), offset);
                }
                LayerKind::Sequence { clips } => {
                    for inner in clips {
                        match inner.source {
                            ClipSource::Footage(item) if inner.retime.is_none() => {
                                let at = offset + inner.place_start.to_f64();
                                add(item, trim(inner), at - inner.source_in.to_f64());
                            }
                            ClipSource::Solid(_) => {}
                            ClipSource::Footage(_) | ClipSource::Comp(_) => return None,
                        }
                    }
                }
                LayerKind::Footage { .. } | LayerKind::Precomp { .. } => return None,
                _ => {}
            }
        }
        Some(Spans::new(spans))
    }

    fn in_clip(&mut self, doc: &Document, clip: &Clip) -> Option<Vec<usize>> {
        if clip.retime.is_some() {
            return None;
        }
        match clip.source {
            ClipSource::Footage(item) => {
                let cues = self.by_item.get(&Some(item));
                Some(cues.map_or_else(Vec::new, |cues| cues.indices(trim(clip))))
            }
            ClipSource::Comp(_) => self.in_comp(doc, clip, trim(clip)),
            ClipSource::Solid(_) => Some(Vec::new()),
        }
    }
}

pub(super) struct Index {
    cues: Cues,
    placed: Option<Spans>,
    saying: Vec<Vec<usize>>,
    any: Vec<usize>,
}

impl Index {
    pub(super) fn new(doc: &Document, captions: &Captions, source: Option<&Layer>) -> Self {
        let mut index = Self {
            cues: Cues::new(captions),
            placed: None,
            saying: vec![Vec::new(); captions.cues.len()],
            any: Vec::new(),
        };
        if let Some(LayerKind::Sequence { clips }) = source.map(|l| &l.kind) {
            let span = |c: &Clip| (c.place_start.to_f64(), c.place_end().to_f64());
            index.placed = Some(Spans::new(clips.iter().map(span).enumerate()));
            for (at, clip) in clips.iter().enumerate() {
                let Some(cues) = index.cues.in_clip(doc, clip) else {
                    index.any.push(at);
                    continue;
                };
                for cue in cues {
                    index.saying[cue].push(at);
                }
            }
        }
        index
    }

    pub(super) fn cues_at(&self, item: Option<Uuid>, s: f64) -> impl Iterator<Item = usize> + '_ {
        let cues = self.cues.by_item.get(&item).into_iter();
        cues.flat_map(move |cues| cues.meeting((s, s)))
            .map(|cue| cue.index)
    }

    pub(super) fn clips_at(&self, lt: f64) -> Option<Vec<usize>> {
        self.placed.as_ref().map(|placed| placed.indices((lt, lt)))
    }

    pub(super) fn clips_saying(&self, cue: usize) -> Option<Vec<usize>> {
        self.placed.as_ref()?;
        let mut clips = self.any.clone();
        clips.extend(self.saying.get(cue)?);
        clips.sort_unstable();
        Some(clips)
    }
}
