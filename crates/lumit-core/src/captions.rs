//! Captions: a Text layer whose words change with the speech.
//!
//! # In plain terms
//!
//! A caption layer is an ordinary Text layer that also carries a list of
//! captions, each a few timed words. At every frame it shows the caption being
//! said, styled like any Text layer, and its animators can follow the words as
//! they are spoken.
//!
//! Captions made from a layer stay linked to it. Their times are kept in the
//! source time of the footage the words were heard in, and each frame carries
//! them through that layer's clips, trims and Retime ([`show`]). So when the
//! layer is cut, moved or slowed down, the captions follow, and words cut out
//! of the edit drop out of the captions too. Captions read from a subtitle
//! file, or typed, keep their own times on the caption layer's clock.
//!
//! # Thread role and contract
//!
//! Pure data and the edits on it. Edited through [`Op::EditCaptions`] on
//! whichever thread commits; read by the render workers from their snapshot.

pub mod ass;
pub mod cues;
mod files;
pub mod lrc;
pub mod show;
pub mod srt;
pub mod ttml;
pub mod vtt;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    model::{Document, Layer, LayerKind},
    ops::{Op, OpError},
    time::CompTime,
};

use cues::{Cue, Limits};

#[must_use]
pub fn words_of(line: &str) -> Vec<String> {
    files::words_of(line)
}

pub fn space_before(words: &mut [String], from: usize) {
    files::space_before(words, from);
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Captions {
    /// The layer they were made from, in the same composition. While it is
    /// there, the cues' times are its footage's source times. `None` keeps
    /// them on this layer's own clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Uuid>,
    /// In order of time for each footage item, never overlapping one another.
    pub cues: Vec<Cue>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speakers: Vec<crate::transcript::Speaker>,
    /// Unknown fields from newer Lumit versions.
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CaptionsEdit {
    /// Make the layer a caption layer, change everything about its captions,
    /// or turn it back into plain text with `None`.
    Set(Option<Arc<Captions>>),
    /// Put `cues` where the `remove` cues from `at` were. Typing, timing,
    /// splitting and joining all go through this, carrying whole cues so the
    /// inverse is exact.
    Cues {
        at: usize,
        remove: usize,
        cues: Vec<Cue>,
    },
}

impl CaptionsEdit {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            CaptionsEdit::Set(None) => "Remove captions",
            CaptionsEdit::Set(Some(_)) | CaptionsEdit::Cues { .. } => "Edit captions",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaptionsError {
    /// The file stops making sense at this line, counted from one.
    #[error("line {line} is not part of a caption")]
    Unreadable { line: usize },
    #[error("there are no captions in the file")]
    Empty,
}

pub(crate) fn apply(
    doc: &mut Document,
    comp: Uuid,
    layer: Uuid,
    edit: &CaptionsEdit,
) -> Result<Op, OpError> {
    let comp_ref = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    let layer_ref = comp_ref
        .layers
        .iter_mut()
        .find(|l| l.id == layer)
        .ok_or(OpError::UnknownLayer)?;
    let LayerKind::Text { document } = &mut layer_ref.kind else {
        return Err(OpError::KindNotConvertible);
    };
    let undo = match edit {
        CaptionsEdit::Set(next) => {
            if let Some(next) = next {
                check(next)?;
            }
            CaptionsEdit::Set(std::mem::replace(&mut document.captions, next.clone()))
        }
        CaptionsEdit::Cues { at, remove, cues } => {
            let current = document.captions.as_mut().ok_or(OpError::BadIndex)?;
            let end = at.checked_add(*remove).ok_or(OpError::BadIndex)?;
            if end > current.cues.len() {
                return Err(OpError::BadIndex);
            }
            // Copied only when a snapshot still holds it, so the splices of
            // one batch share one copy. Taking cues out never breaks the
            // order, so only new ones are checked, and a refused splice is
            // put back.
            let next = Arc::make_mut(current);
            let removed: Vec<Cue> = next.cues.splice(*at..end, cues.iter().cloned()).collect();
            if !cues.is_empty() {
                if let Err(refused) = check(next) {
                    next.cues.splice(*at..*at + cues.len(), removed);
                    return Err(refused);
                }
            }
            CaptionsEdit::Cues {
                at: *at,
                remove: cues.len(),
                cues: removed,
            }
        }
    };
    Ok(Op::EditCaptions {
        comp,
        layer,
        edit: Box::new(undo),
    })
}

pub(crate) fn repointed(comp: Uuid, layer: &Layer, from: &[Uuid], to: Uuid) -> Option<Op> {
    let LayerKind::Text { document } = &layer.kind else {
        return None;
    };
    let captions = document.captions.as_ref()?;
    captions.source.filter(|s| *s != to && from.contains(s))?;
    Some(Op::EditCaptions {
        comp,
        layer: layer.id,
        edit: Box::new(CaptionsEdit::Set(Some(Arc::new(Captions {
            source: Some(to),
            ..(**captions).clone()
        })))),
    })
}

pub fn follow_split(
    doc: &Document,
    split: &[Op],
    comp: Uuid,
    (head, tail): (Uuid, Uuid),
    at: CompTime,
) -> Result<Vec<Op>, OpError> {
    let mut doc = doc.clone();
    for op in split {
        crate::ops::apply(&mut doc, op)?;
    }
    let mut ops = Vec::new();
    let layers = doc.comp(comp).map(|c| c.layers.clone());
    for layer in layers.unwrap_or_default() {
        let Some(follow) = repointed(comp, &layer, &[head], tail) else {
            continue;
        };
        if layer.out_point <= at {
            continue;
        }
        let mut then = vec![follow];
        if layer.in_point < at {
            let mut copy = crate::edits::layer_copy(&layer).ok_or(OpError::UnknownLayer)?;
            copy.in_point = at;
            then = vec![Op::SetLayerSpan {
                comp,
                layer: layer.id,
                in_point: layer.in_point,
                out_point: at,
                start_offset: layer.start_offset,
            }];
            if let LayerKind::Text { document } = &mut copy.kind {
                if let Some(captions) = &mut document.captions {
                    Arc::make_mut(captions).source = Some(tail);
                }
            }
            let now = doc.comp(comp).ok_or(OpError::UnknownComp)?;
            then.push(crate::group::order::GroupOrder::add_above(
                now, layer.id, copy,
            )?);
        }
        for op in crate::ops::through_lock(comp, &layer, then) {
            crate::ops::apply(&mut doc, &op)?;
            ops.push(op);
        }
    }
    Ok(ops)
}

/// Every cue has words and starts before it ends, its words in order and its
/// line breaks inside it, and the cues of one footage item run in order
/// without overlapping.
fn check(captions: &Captions) -> Result<(), OpError> {
    for cue in &captions.cues {
        let words_in_order = cue.words.windows(2).all(|w| w[0].start <= w[1].start)
            && cue.words.iter().all(|w| w.start <= w.end);
        let breaks_inside = cue.breaks.windows(2).all(|b| b[0] < b[1])
            && cue.breaks.iter().all(|&b| b > 0 && b < cue.words.len());
        if cue.words.is_empty() || cue.end < cue.start || !words_in_order || !breaks_inside {
            return Err(OpError::InvalidSpan);
        }
    }
    // An edit may play a file's later words first, so the list itself is in
    // no particular order of source time: each item's cues are sorted here.
    let mut spans: Vec<(Option<Uuid>, crate::time::Rational, crate::time::Rational)> = captions
        .cues
        .iter()
        .map(|c| (c.item, c.start, c.end))
        .collect();
    spans.sort();
    let overlapping = spans
        .windows(2)
        .any(|pair| pair[0].0 == pair[1].0 && pair[1].1 < pair[0].2);
    if overlapping {
        return Err(OpError::InvalidSpan);
    }
    Ok(())
}

/// Cues in order with no two of one footage item overlapping: two that start
/// together share one, and each is cut short where the next starts. What a
/// subtitle file read in goes through this first, as files in the wild overlap.
#[must_use]
pub fn tidy(mut cues: Vec<Cue>) -> Vec<Cue> {
    cues.retain(|c| !c.words.is_empty());
    cues.sort_by_key(|c| c.start);
    let mut joined: Vec<Cue> = Vec::with_capacity(cues.len());
    for cue in cues {
        let with = joined
            .iter_mut()
            .rev()
            .find(|c| c.item == cue.item)
            .filter(|c| c.start == cue.start);
        match with {
            Some(first) => first.join(cue),
            None => joined.push(cue),
        }
    }
    let mut cues = joined;
    for i in 0..cues.len() {
        let next = cues[i + 1..]
            .iter()
            .find(|c| c.item == cues[i].item)
            .map(|c| c.start);
        if let Some(next) = next {
            let cue = &mut cues[i];
            cue.end = cue.end.min(next).max(cue.start);
            for word in &mut cue.words {
                word.end = word.end.min(cue.end).max(word.start.min(cue.end));
                word.start = word.start.min(word.end);
            }
        }
    }
    cues
}

/// The captions in a subtitle file, read by the format its name says:
/// WebVTT, Timed Text, Advanced SubStation, lyrics, and SubRip for anything
/// else.
///
/// # Errors
///
/// What the format's own reader answers.
pub fn read_file(name: &str, text: &str) -> Result<Vec<Cue>, CaptionsError> {
    let lower = name.to_lowercase();
    let ends = |ext: &str| lower.ends_with(ext);
    if ends(".vtt") {
        vtt::read(text)
    } else if ends(".ttml") || ends(".dfxp") || ends(".xml") {
        ttml::read(text)
    } else if ends(".ass") || ends(".ssa") {
        ass::read(text)
    } else if ends(".lrc") {
        lrc::read(text)
    } else {
        srt::read(text)
    }
}

/// [`read_file`] on a file's bytes, read as UTF-8 or UTF-16 by the mark at
/// its start, UTF-8 without one, and Windows-1252 when it is not UTF-8.
///
/// # Errors
///
/// What [`read_file`] answers.
pub fn read_bytes(name: &str, bytes: &[u8]) -> Result<Vec<Cue>, CaptionsError> {
    read_file(name, &crate::text_file::text_of(bytes))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::{
        captions::cues::CueWord,
        edits::{base_layer, new_comp_ops, CompSettings},
        model::{LinearColour, TextDocument},
        time::Rational,
    };

    fn s(ms: i64) -> Rational {
        Rational::new(ms, 1000).unwrap()
    }

    fn cue(text: &str, from: i64, to: i64) -> Cue {
        Cue {
            start: s(from),
            end: s(to),
            words: vec![CueWord {
                text: text.into(),
                start: s(from),
                end: s(to),
                speaker: None,
                emphasis: false,
            }],
            breaks: Vec::new(),
            label: None,
            dashes: false,
            item: None,
            offset: None,
            extra: serde_json::Map::new(),
        }
    }

    fn captions(cues: Vec<Cue>) -> Option<Arc<Captions>> {
        Some(Arc::new(Captions {
            source: None,
            cues,
            language: "en".into(),
            limits: Limits::default(),
            speakers: Vec::new(),
            extra: serde_json::Map::new(),
        }))
    }

    fn text_document() -> TextDocument {
        TextDocument {
            text: String::new(),
            expression: None,
            keys: None,
            number: None,
            size: 60.0,
            fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
            path: None,
            path_offset: crate::anim::Property::zero(),
            animators: Vec::new(),
            style: Default::default(),
            paragraph: Default::default(),
            captions: None,
            extra: serde_json::Map::new(),
        }
    }

    fn one_comp() -> (Document, Uuid, Rational) {
        let mut doc = Document::new();
        let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        let duration = doc.comp(comp).unwrap().duration.0;
        (doc, comp, duration)
    }

    fn shown(doc: &Document, comp: Uuid, layer: Uuid) -> Vec<String> {
        let layers = &doc.comp(comp).unwrap().layers;
        let found = layers.iter().find(|l| l.id == layer).unwrap();
        let LayerKind::Text { document } = &found.kind else {
            panic!()
        };
        let captions = document.captions.as_ref().unwrap();
        captions.cues.iter().map(Cue::text).collect()
    }

    #[test]
    fn a_caption_edit_follows_its_caption_when_someone_else_moves_it() {
        let (mut doc, comp, duration) = one_comp();
        let mut document = text_document();
        let said = (1..=7).map(|n| cue(&format!("c{n}"), n * 1000, n * 1000 + 900));
        document.captions = captions(said.collect());
        let kind = LayerKind::Text { document };
        let text = base_layer("Captions".into(), kind, duration, Default::default());
        let layer = text.id;
        let add = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(text),
        };
        crate::ops::apply(&mut doc, &add).unwrap();
        let edit = |at: usize, cues: Vec<Cue>| Op::EditCaptions {
            comp,
            layer,
            edit: Box::new(CaptionsEdit::Cues {
                at,
                remove: 1,
                cues,
            }),
        };
        let both = |theirs: Op, mine: Op| {
            let was = crate::ops::apply(&mut doc.clone(), &mine).unwrap();
            let mut met = doc.clone();
            crate::ops::apply(&mut met, &theirs).unwrap();
            let landed = crate::shared::land(&mut met, &mine, Some(&was));
            landed.map(|_| shown(&met, comp, layer).join(" "))
        };
        let gone = |at| edit(at, Vec::new());
        let retyped = |text| edit(5, vec![cue(text, 6000, 6900)]);

        assert_eq!(both(gone(0), gone(5)).unwrap(), "c2 c3 c4 c5 c7");
        assert_eq!(
            both(gone(0), retyped("mine")).unwrap(),
            "c2 c3 c4 c5 mine c7"
        );
        assert_eq!(
            both(retyped("theirs"), retyped("mine")),
            Err(OpError::BadIndex)
        );
        let moved = edit(5, vec![cue("c6", 6050, 6950)]);
        let corrected = retyped("corrected");
        for (theirs, mine) in [
            (moved.clone(), corrected.clone()),
            (corrected.clone(), moved.clone()),
        ] {
            let was = crate::ops::apply(&mut doc.clone(), &mine).unwrap();
            let mut met = doc.clone();
            crate::ops::apply(&mut met, &theirs).unwrap();
            let away = crate::shared::plan_merge(&doc, met.clone(), &[(mine.clone(), was.clone())]);
            assert!(away.refused.is_empty());
            assert_eq!(away.conflicts.len(), 1);
            let (landed, inverse) = crate::shared::land(&mut met, &mine, Some(&was)).unwrap();
            assert_eq!(landed, edit(5, vec![cue("corrected", 6050, 6950)]));
            assert_eq!(inverse, theirs);
        }
        let earlier_repeat = edit(0, vec![cue("c6", 1000, 1900)]);
        let repeated = |change| Op::Batch {
            ops: vec![earlier_repeat.clone(), change],
        };
        assert_eq!(
            both(repeated(moved), corrected.clone()).unwrap(),
            "c6 c2 c3 c4 c5 corrected c7"
        );
        assert_eq!(both(repeated(gone(5)), corrected), Err(OpError::BadIndex));
        let append = Op::EditCaptions {
            comp,
            layer,
            edit: Box::new(CaptionsEdit::Cues {
                at: 7,
                remove: 0,
                cues: vec![cue("last", 8000, 8900)],
            }),
        };
        assert_eq!(both(gone(0), append).unwrap(), "c2 c3 c4 c5 c6 c7 last");

        let split = edit(5, vec![cue("left", 6000, 6400), cue("right", 6400, 6900)]);
        assert_eq!(
            both(retyped("correction"), split.clone()),
            Err(OpError::BadIndex)
        );
        assert_eq!(both(split.clone(), gone(5)), Err(OpError::BadIndex));
        assert_eq!(both(split.clone(), split.clone()), Err(OpError::BadIndex));
        let insert = Op::EditCaptions {
            comp,
            layer,
            edit: Box::new(CaptionsEdit::Cues {
                at: 0,
                remove: 0,
                cues: vec![cue("first", 0, 0)],
            }),
        };
        assert_eq!(both(insert.clone(), insert), Err(OpError::BadIndex));
        assert_eq!(both(gone(5), gone(5)), Err(OpError::BadIndex));
        assert_eq!(both(gone(6), gone(5)).unwrap(), "c1 c2 c3 c4 c5");

        for (edits, chosen) in [
            (vec![retyped("mine")], "c1 c2 c3 c4 c5 mine c7"),
            (
                vec![retyped("mine"), retyped("again")],
                "c1 c2 c3 c4 c5 again c7",
            ),
            (vec![gone(5)], "c1 c2 c3 c4 c5 c7"),
            (vec![split], "c1 c2 c3 c4 c5 left right c7"),
        ] {
            let (mut own, mut met) = (doc.clone(), doc.clone());
            let mine: Vec<_> = edits
                .into_iter()
                .map(|op| (op.clone(), crate::ops::apply(&mut own, &op).unwrap()))
                .collect();
            crate::ops::apply(&mut met, &retyped("theirs")).unwrap();
            let away = crate::shared::plan_merge(&doc, met.clone(), &mine);
            assert!(away.refused.is_empty() && away.clean.is_empty());
            assert_eq!(away.merged, met);
            assert_eq!(away.conflicts.len(), 1);
            for (op, was) in &away.conflicts[0].ops {
                crate::shared::land(&mut met, op, Some(was)).unwrap();
            }
            assert_eq!(shown(&met, comp, layer).join(" "), chosen);
        }
    }

    #[test]
    fn every_caption_edit_undoes_exactly() {
        let (mut doc, comp, duration) = one_comp();
        let kind = LayerKind::Text {
            document: text_document(),
        };
        let text = base_layer("Captions".into(), kind, duration, Default::default());
        let null = base_layer("Null".into(), LayerKind::Null, duration, Default::default());
        let (layer, other) = (text.id, null.id);
        for (index, layer) in [text, null].into_iter().enumerate() {
            let add = Op::AddLayer {
                comp,
                index,
                layer: Box::new(layer),
            };
            crate::ops::apply(&mut doc, &add).unwrap();
        }
        let before = doc.clone();
        let edit = |doc: &mut Document, edit: CaptionsEdit| apply(doc, comp, layer, &edit);

        let mut undo = vec![
            edit(
                &mut doc,
                CaptionsEdit::Set(captions(vec![cue("One", 0, 1000), cue("Two", 1000, 2000)])),
            )
            .unwrap(),
            edit(
                &mut doc,
                CaptionsEdit::Cues {
                    at: 1,
                    remove: 1,
                    cues: vec![cue("Three", 1500, 2500)],
                },
            )
            .unwrap(),
        ];
        let shown = |doc: &Document| shown(doc, comp, layer);
        assert_eq!(shown(&doc), vec!["One", "Three"]);

        let edited = doc.clone();
        let mut backwards = cue("Back", 3000, 3500);
        backwards.end = s(2900);
        let mut empty = cue("", 3000, 3500);
        empty.words.clear();
        for refused in [
            CaptionsEdit::Cues {
                at: 3,
                remove: 0,
                cues: Vec::new(),
            },
            CaptionsEdit::Cues {
                at: 1,
                remove: 0,
                cues: vec![cue("Over", 500, 1200)],
            },
            CaptionsEdit::Cues {
                at: 2,
                remove: 0,
                cues: vec![backwards],
            },
            CaptionsEdit::Cues {
                at: 2,
                remove: 0,
                cues: vec![empty],
            },
            CaptionsEdit::Set(captions(vec![cue("A", 0, 2000), cue("B", 1000, 3000)])),
        ] {
            assert!(edit(&mut doc, refused).is_err());
        }
        assert_eq!(
            apply(&mut doc, comp, other, &CaptionsEdit::Set(None)),
            Err(OpError::KindNotConvertible)
        );
        assert_eq!(
            apply(&mut doc, comp, Uuid::now_v7(), &CaptionsEdit::Set(None)),
            Err(OpError::UnknownLayer)
        );
        assert_eq!(
            apply(&mut doc, Uuid::now_v7(), layer, &CaptionsEdit::Set(None)),
            Err(OpError::UnknownComp)
        );
        assert_eq!(doc, edited, "a refused edit changes nothing");

        undo.push(edit(&mut doc, CaptionsEdit::Set(None)).unwrap());
        assert_eq!(CaptionsEdit::Set(None).name(), "Remove captions");
        assert_eq!(
            CaptionsEdit::Cues {
                at: 0,
                remove: 0,
                cues: Vec::new()
            }
            .name(),
            "Edit captions"
        );
        for op in undo.iter().rev() {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        assert_eq!(doc, before);

        let mut blank = cue("", 0, 100);
        blank.words.clear();
        let tidied = tidy(vec![cue("Late", 2000, 3000), cue("Early", 0, 2500), blank]);
        let spans: Vec<(Rational, Rational)> = tidied.iter().map(|c| (c.start, c.end)).collect();
        assert_eq!(spans, vec![(s(0), s(2000)), (s(2000), s(3000))]);
        assert_eq!(tidied[0].words[0].end, s(2000));

        let mut said = cue("Where", 0, 900);
        said.label = Some("Kit:".to_owned());
        let twice = [cue("Here", 0, 1000), cue("Here", 0, 1000), said];
        let together = tidy(twice.to_vec());
        assert_eq!(together.len(), 1);
        assert_eq!(together[0].text(), "Here\nKit: Where");
        assert_eq!(together[0].end, s(1000));
        assert!(together[0].words.windows(2).all(|w| w[0].end <= w[1].start));
    }
}
