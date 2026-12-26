use super::{
    cues::{self, CueWord, SpeakerLabels},
    Captions, Cue, Document, LayerKind, Uuid,
};
use crate::{
    model::{Composition, ProjectItem},
    sequence::spoken,
    time::Rational,
};
use std::collections::{BTreeMap, BTreeSet};

pub fn is_filler(text: &str) -> bool {
    let bare: String = text
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect::<String>()
        .to_lowercase();
    matches!(
        bare.as_str(),
        "um" | "umm" | "uh" | "uhh" | "er" | "erm" | "ah" | "hmm" | "mm" | "mhm" | "eh"
    )
}

#[derive(Clone, PartialEq)]
struct Word {
    clip: Uuid,
    item: Uuid,
    source: Rational,
    source_end: Rational,
    word: CueWord,
    review: bool,
}

fn words(
    doc: &Document,
    heard: &[spoken::Heard],
    rows: &BTreeSet<Uuid>,
    clips: &BTreeSet<Uuid>,
    fillers: bool,
    whole: bool,
) -> Vec<Word> {
    heard
        .iter()
        .filter_map(|h| {
            let clip = h.clip.unwrap_or(h.row);
            if !whole && !rows.contains(&h.row) && !clips.contains(&clip) {
                return None;
            }
            let w = doc.transcripts.get(&h.item)?.words.get(h.index)?;
            if !fillers && is_filler(&w.text) {
                return None;
            }
            Some(Word {
                clip,
                item: h.item,
                source: w.start.0,
                source_end: w.end.0,
                review: w.extra.contains_key("review"),
                word: CueWord {
                    text: w.text.clone(),
                    start: h.start,
                    end: h.end,
                    speaker: w.speaker,
                    emphasis: false,
                },
            })
        })
        .collect()
}

fn generated(c: &Captions, run: &[Word]) -> Vec<Cue> {
    let names = |id| {
        c.speakers
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
    };
    let mut out = Vec::new();
    let mut begin = 0;
    while begin < run.len() {
        let mut end = begin + 1;
        while end < run.len()
            && run[end].clip == run[begin].clip
            && run[end].item == run[begin].item
        {
            end += 1
        }
        let part = &run[begin..end];
        let input: Vec<_> = part.iter().map(|w| w.word.clone()).collect();
        for mut cue in cues::build_run(&input, &c.limits, &names) {
            cue.extra
                .insert("placement".into(), run[begin].clip.to_string().into());
            let start = part.partition_point(|w| w.word.start < cue.start);
            let last = part.partition_point(|w| {
                w.word.start <= cue.words.last().map_or(cue.start, |word| word.start)
            });
            tag(&mut cue, &part[start.min(last)..last]);
            if part[start.min(last)..last].iter().any(|w| w.review) {
                cue.extra.insert("untimed".into(), true.into());
            }
            out.push(cue);
        }
        begin = end;
    }
    out
}

pub fn generate(
    doc: &Document,
    comp: &Composition,
    rows: BTreeSet<Uuid>,
    clips: BTreeSet<Uuid>,
    region: Option<(Rational, Rational)>,
    fillers: bool,
    captions: &mut Captions,
) {
    let whole = rows.is_empty() && clips.is_empty() && region.is_none();
    let heard = words(
        doc,
        &spoken::heard(doc, comp),
        &rows,
        &clips,
        fillers,
        whole,
    );
    let mut heard = heard
        .into_iter()
        .filter(|w| {
            region.is_none_or(|(a, b)| {
                let middle = spoken::middle(w.word.start, w.word.end);
                middle >= a && middle < b
            })
        })
        .collect::<Vec<_>>();
    if let Some((a, b)) = region {
        for word in &mut heard {
            word.word.start = word.word.start.max(a);
            word.word.end = word.word.end.min(b);
        }
    }
    let mut groups = BTreeMap::new();
    let together = captions.limits.speaker_labels == SpeakerLabels::Dashes;
    for word in heard {
        groups
            .entry(word.word.speaker.filter(|_| !together))
            .or_insert_with(Vec::new)
            .push(word);
    }
    captions.cues.clear();
    for group in groups.into_values() {
        let mut cues = super::tidy(generated(captions, &group));
        cues::fill_gaps(&mut cues, &captions.limits, |_| true);
        captions.cues.extend(cues);
    }
    captions.cues.sort_by_key(|cue| cue.start);
}

fn sample(doc: &Document, heard: &[spoken::Heard], c: &Captions) -> Option<Vec<Word>> {
    let rows = c
        .extra
        .get("dialogue_rows")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .or_else(|| {
            Some(BTreeSet::from([c
                .extra
                .get("dialogue")?
                .as_str()?
                .parse()
                .ok()?]))
        })?;
    let clips = c
        .extra
        .get("dialogue_clips")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str()?.parse().ok())
        .collect();
    let bounds: BTreeMap<Uuid, BTreeMap<Uuid, (Rational, Rational)>> = c
        .extra
        .get("dialogue_bounds")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let mut heard = words(
        doc,
        heard,
        &rows,
        &clips,
        c.extra.get("fillers")?.as_bool()?,
        c.extra
            .get("whole_transcript")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    );
    if !bounds.is_empty() {
        heard.retain(|w| {
            bounds
                .get(&w.clip)
                .and_then(|items| items.get(&w.item))
                .is_some_and(|(lo, hi)| w.source_end > *lo && w.source <= *hi)
        });
    }
    Some(heard)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Anchor {
    clip: Uuid,
    item: Uuid,
    from: Rational,
    to: Rational,
    origin: Rational,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Adjustment {
    anchor: Anchor,
    cue: Option<Cue>,
}

fn anchor(cue: &Cue) -> Option<Anchor> {
    serde_json::from_value(cue.extra.get("speech_anchor")?.clone()).ok()
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct WordAnchor {
    start: Rational,
    from: Rational,
    to: Rational,
}

fn tag(cue: &mut Cue, words: &[Word]) {
    let Some(first) = words.first() else { return };
    let anchors: Vec<_> = words
        .iter()
        .map(|word| WordAnchor {
            start: word.word.start,
            from: word.source,
            to: word.source_end,
        })
        .collect();
    put_anchor(cue, first.clip, first.item, &anchors);
}

fn put_anchor(cue: &mut Cue, clip: Uuid, item: Uuid, words: &[WordAnchor]) {
    let Some(first) = words.first() else { return };
    let (from, to) = words.iter().fold((first.from, first.to), |(a, b), word| {
        (a.min(word.from), b.max(word.to))
    });
    cue.extra.insert(
        "speech_anchor".into(),
        serde_json::json!(Anchor {
            clip,
            item,
            from,
            to,
            origin: first.start,
        }),
    );
    cue.extra
        .insert("speech_words".into(), serde_json::json!(words));
}

fn adjustments(c: &Captions) -> Vec<Adjustment> {
    c.extra
        .get("adjustments")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

pub(super) fn project_backed(c: &Captions) -> bool {
    c.extra.contains_key("dialogue_rows") || c.extra.contains_key("dialogue")
}

fn authored(cue: &Cue) -> bool {
    cue.extra.contains_key("authored")
        || cue.extra.contains_key("override")
        || cue.offset.is_some()
        || cue.words.iter().any(|w| w.emphasis)
}

fn migrate(c: &mut Captions, run: &[Word]) {
    if !c.extra.contains_key("adjustments") {
        let mut edits = Vec::new();
        for cue in c.cues.iter().filter(|cue| authored(cue)) {
            let Some(clip) = cue
                .extra
                .get("placement")
                .and_then(|id| id.as_str())
                .and_then(|id| id.parse::<Uuid>().ok())
            else {
                continue;
            };
            let words: Vec<_> = run
                .iter()
                .filter(|w| w.clip == clip && w.word.start < cue.end && w.word.end > cue.start)
                .cloned()
                .collect();
            let mut cue = cue.clone();
            tag(&mut cue, &words);
            if let Some(key) = anchor(&cue) {
                edits.push(Adjustment {
                    anchor: key,
                    cue: Some(cue),
                });
            }
        }
        c.extra
            .insert("adjustments".into(), serde_json::json!(edits));
    }
}

fn adjusted(c: &Captions, run: &[Word]) -> Vec<Cue> {
    let mut remaining = vec![true; run.len()];
    let mut out = Vec::new();
    let mut clip_words = BTreeMap::<(Uuid, Uuid), Vec<usize>>::new();
    for (i, w) in run.iter().enumerate() {
        clip_words.entry((w.clip, w.item)).or_default().push(i);
    }
    for edit in adjustments(c) {
        let Some(indices) = clip_words.get(&(edit.anchor.clip, edit.anchor.item)) else {
            continue;
        };
        let indices: Vec<_> = indices
            .iter()
            .copied()
            .filter(|&i| {
                let w = &run[i];
                remaining[i] && w.source < edit.anchor.to && w.source_end > edit.anchor.from
            })
            .collect();
        let Some(&first) = indices.first() else {
            continue;
        };
        for &i in &indices {
            remaining[i] = false;
        }
        let Some(mut cue) = edit.cue else { continue };
        let shift = run[first]
            .word
            .start
            .checked_sub(edit.anchor.origin)
            .unwrap_or(Rational::ZERO);
        let move_time = |t: Rational| t.checked_add(shift).unwrap_or(t);
        let visibility = super::visibility::Visibility::read(&cue);
        if !cue.extra.contains_key("override") {
            if indices.iter().any(|&i| run[i].review) {
                cue.extra.insert("untimed".into(), true.into());
            } else {
                cue.extra.remove("untimed");
            }
        }
        if cue.extra.contains_key("override") || cue.extra.contains_key("untimed") {
            cue.start = move_time(cue.start);
            cue.end = move_time(cue.end);
        } else {
            cue.start = run[first].word.start;
            if let Some(&last) = indices.last() {
                cue.end = run[last].word.end
            }
        }
        cue.extra.remove("word_timing");
        if cue.extra.contains_key("override") {
            for word in &mut cue.words {
                word.start = move_time(word.start);
                word.end = move_time(word.end);
            }
        } else {
            let original = std::mem::take(&mut cue.words);
            cue.words = indices
                .iter()
                .enumerate()
                .map(|(slot, &i)| {
                    let mut word = run[i].word.clone();
                    word.emphasis = if original.len() == indices.len() {
                        original[slot].emphasis
                    } else {
                        original.iter().any(|previous| {
                            previous.emphasis
                                && previous.text == word.text
                                && move_time(previous.start) == word.start
                        })
                    };
                    word
                })
                .collect();
            cue.breaks.retain(|&b| b < cue.words.len());
            let words: Vec<_> = indices
                .iter()
                .map(|&i| WordAnchor {
                    start: run[i].word.start,
                    from: run[i].source,
                    to: run[i].source_end,
                })
                .collect();
            cue.extra
                .insert("speech_words".into(), serde_json::json!(words));
            let next = indices
                .last()
                .and_then(|i| run.get(i + 1))
                .map(|w| w.word.start);
            visibility.place(&mut cue, &c.limits, next);
            visibility.store(&mut cue);
        }
        if cue.start < cue.end {
            out.push(cue);
        }
    }
    let mut i = 0;
    while i < run.len() {
        if !remaining[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < run.len() && remaining[i] {
            i += 1
        }
        out.extend(generated(c, &run[start..i]));
    }
    out
}

pub(super) fn restore(doc: &mut Document) {
    let mut updates = Vec::new();
    for item in &doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let mut heard = None;
        for layer in &comp.layers {
            let LayerKind::Text { document } = &layer.kind else {
                continue;
            };
            let Some(captions) = &document.captions else {
                continue;
            };
            if !project_backed(captions) {
                continue;
            }
            let heard = heard.get_or_insert_with(|| spoken::heard(doc, comp));
            let Some(run) = sample(doc, heard, captions) else {
                continue;
            };
            let mut next = (**captions).clone();
            migrate(&mut next, &run);
            let mut generated = adjusted(&next, &run);
            generated.extend(
                captions
                    .cues
                    .iter()
                    .filter(|cue| anchor(cue).is_none() && !cue.extra.contains_key("placement"))
                    .cloned(),
            );
            generated.sort_by_key(|cue| cue.start);
            for i in 1..generated.len() {
                generated[i - 1].end = generated[i - 1].end.min(generated[i].start);
            }
            cues::fill_gaps(&mut generated, &next.limits, |cue| {
                cue.extra.contains_key("placement")
                    && !cue.extra.contains_key("override")
                    && super::visibility::Visibility::read(cue).end.is_none()
            });
            next.cues = generated;
            if next != **captions {
                updates.push((comp.id, layer.id, next));
            }
        }
    }
    for (comp, layer, captions) in updates {
        if let Some(row) = doc
            .comp_mut(comp)
            .and_then(|c| c.layers.iter_mut().find(|row| row.id == layer))
        {
            if let LayerKind::Text { document } = &mut row.kind {
                document.captions = Some(std::sync::Arc::new(captions));
            }
        }
    }
}
