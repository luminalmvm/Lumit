use super::{
    merge, merge_lists, CaptionsEdit, Cue, Document, LayerKind, Op, OpError, TranscriptEdit, Word,
};
use crate::captions::{check, titles, Captions};
use crate::model::TextDocument;
use crate::time::Rational;
use serde::{de::DeserializeOwned, Serialize};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

trait Timed: PartialEq + Serialize + DeserializeOwned {
    fn span(&self) -> (Rational, Rational);
    fn same_source(&self, _other: &Self) -> bool {
        true
    }
    fn same_text(&self, other: &Self) -> bool;
    fn split(&self, _old: &Self, _added: &mut [Self]) {}
    fn fit_words(&mut self, _old: &Self, _mine: &Self, _here: &Self) {}
}

impl Timed for Word {
    fn span(&self) -> (Rational, Rational) {
        (self.start.0, self.end.0)
    }
    fn same_text(&self, other: &Self) -> bool {
        self.text == other.text
    }

    fn split(&self, old: &Self, added: &mut [Self]) {
        if self.speaker != old.speaker {
            for word in added.iter_mut().filter(|w| w.speaker == old.speaker) {
                word.speaker = self.speaker;
            }
        }
    }
}

impl Timed for Cue {
    fn span(&self) -> (Rational, Rational) {
        (self.start, self.end)
    }
    fn same_source(&self, other: &Self) -> bool {
        self.item == other.item
    }
    fn same_text(&self, other: &Self) -> bool {
        self.words
            .iter()
            .map(|w| &w.text)
            .eq(other.words.iter().map(|w| &w.text))
    }

    fn fit_words(&mut self, old: &Self, mine: &Self, here: &Self) {
        let count = self.words.len();
        self.breaks.retain(|&b| b < count);
        let typed = if mine.words != old.words && mine.span() == old.span() && here.same_text(old) {
            mine
        } else if here.words != old.words && here.span() == old.span() && mine.same_text(old) {
            here
        } else {
            return;
        };
        if self.end < self.start {
            return;
        }
        let shift = self.start.checked_sub(old.start).ok();
        let moved = shift == self.end.checked_sub(old.end).ok();
        let along = |t: Rational| {
            shift
                .filter(|_| moved)
                .and_then(|s| t.checked_add(s).ok())
                .unwrap_or(t)
        };
        self.words.clone_from(&typed.words);
        if self.span() == old.span() {
            return;
        }
        for word in &mut self.words {
            word.start = along(word.start).clamp(self.start, self.end);
            word.end = along(word.end).clamp(word.start, self.end);
        }
    }
}

fn locate<T: Timed>(
    here: &[T],
    at: usize,
    gone: &[T],
    added: &[T],
    over: bool,
) -> Result<usize, OpError> {
    if gone.is_empty() {
        let Some(first) = added.first() else {
            return Ok(at);
        };
        if here.windows(added.len()).any(|run| run == added) {
            return Err(OpError::BadIndex);
        }
        let mut low = 0;
        let mut high = here.len();
        let mut previous = None;
        for (i, entry) in here
            .iter()
            .enumerate()
            .filter(|(_, e)| e.same_source(first))
        {
            let start = entry.span().0;
            if previous.is_some_and(|last| last > start) {
                return Ok(at.min(here.len()));
            }
            previous = Some(start);
            if start < first.span().0 {
                low = i + 1;
            } else if start > first.span().0 {
                high = high.min(i);
            }
        }
        return Ok(at.clamp(low, high));
    }
    let find = |same: fn(&T, &T) -> bool| {
        let mut hits = here
            .windows(gone.len())
            .enumerate()
            .filter_map(|(to, run)| {
                run.iter()
                    .zip(gone)
                    .all(|(a, b)| a.same_source(b) && same(a, b))
                    .then_some(to)
            });
        let first = hits.next()?;
        Some(if hits.next().is_none() {
            Ok(first)
        } else {
            Err(OpError::BadIndex)
        })
    };
    find(T::eq)
        .or_else(|| find(|a, b| a.span() == b.span() && a.same_text(b)))
        .or_else(|| {
            if added.len() != gone.len() && !over {
                return None;
            }
            find(|a, b| a.span() == b.span()).or_else(|| {
                find(|a, b| {
                    let (start, end) = a.span();
                    let (from, to) = b.span();
                    a.same_text(b) && start < to && from < end
                })
            })
        })
        .unwrap_or(Err(OpError::BadIndex))
}

fn follow<T: Timed>(
    here: &[T],
    at: &mut usize,
    remove: usize,
    gone: &[T],
    added: &mut [T],
    over: bool,
) -> Result<(), OpError> {
    if gone.len() != remove {
        return Err(OpError::BadIndex);
    }
    *at = locate(here, *at, gone, added, over)?;
    if added.len() != remove {
        if let [old] = gone {
            here[*at].split(old, added);
        }
    } else {
        for ((old, mine), now) in gone.iter().zip(added).zip(here.iter().skip(*at)) {
            if now == old {
                continue;
            }
            *mine = both(old, mine, now, over).ok_or(OpError::BadIndex)?;
        }
    }
    Ok(())
}

fn both<T: Timed>(old: &T, mine: &T, now: &T, over: bool) -> Option<T> {
    if !over && !now.same_text(old) && !mine.same_text(old) && !mine.same_text(now) {
        return None;
    }
    let mut next = merged(old, mine, now)?;
    next.fit_words(old, mine, now);
    let said = if mine.same_text(old) { now } else { mine };
    (over || next.same_text(said)).then_some(next)
}

fn merged<T: Serialize + DeserializeOwned>(old: &T, mine: &T, now: &T) -> Option<T> {
    let value = |entry: &T| serde_json::to_value(entry).ok();
    let merged = merge(Some(&value(old)?), Some(&value(mine)?), Some(&value(now)?))?;
    serde_json::from_value(merged).ok()
}

fn paired(old: &[Cue], new: &[Cue]) -> Vec<Option<usize>> {
    fn key(cue: &Cue) -> (Option<Uuid>, (Rational, Rational), Vec<&str>) {
        let words = cue.words.iter().map(|w| w.text.as_str());
        (cue.item, cue.span(), words.collect())
    }
    let mut same: HashMap<_, usize> = old.iter().map(key).zip(0..).collect();
    let mut pairs: Vec<Option<usize>> = new.iter().map(|cue| same.remove(&key(cue))).collect();
    let mut free = vec![true; old.len()];
    for at in pairs.iter().flatten() {
        free[*at] = false;
    }
    let (mut from, mut start) = (0, 0);
    for at in 0..=new.len() {
        let next = match pairs.get(at) {
            None => old.len(),
            Some(Some(next)) if *next >= from => *next,
            Some(_) => continue,
        };
        let gone: Vec<usize> = (from..next).filter(|&i| free[i]).collect();
        let came: Vec<usize> = (start..at).filter(|&i| pairs[i].is_none()).collect();
        if gone.len() == came.len() {
            for (was, now) in gone.into_iter().zip(came) {
                let (a, b) = (&old[was], &new[now]);
                let meets = a.start < b.end && b.start < a.end;
                if a.same_source(b) && (a.same_text(b) || meets) {
                    pairs[now] = Some(was);
                }
            }
        }
        (from, start) = (next + 1, at + 1);
    }
    pairs
}

fn merged_cues(old: &[Cue], mine: &[Cue], here: &[Cue]) -> Option<Vec<Cue>> {
    let ids = |list: &[Cue], side: u8| -> Vec<(u8, usize)> {
        let pairs = paired(old, list).into_iter().enumerate();
        pairs
            .map(|(at, was)| was.map_or((side, at), |was| (0, was)))
            .collect()
    };
    let was: Vec<_> = (0..old.len()).map(|at| (0, at)).collect();
    let (mine_ids, here_ids) = (ids(mine, 1), ids(here, 2));
    let changed = |list: &[Cue], ids: &[(u8, usize)]| -> Vec<Option<bool>> {
        let mut state = vec![None; old.len()];
        for (cue, (side, at)) in list.iter().zip(ids) {
            if *side == 0 {
                state[*at] = Some(*cue != old[*at]);
            }
        }
        state
    };
    let sides = changed(mine, &mine_ids)
        .into_iter()
        .zip(changed(here, &here_ids));
    for side in sides {
        if matches!(side, (None, Some(true)) | (Some(true), None)) {
            return None;
        }
    }
    let clash = Cell::new(false);
    let entry = |was: Option<&Cue>, mine: Option<&Cue>, now: Option<&Cue>| {
        let (Some(was), Some(mine), Some(now)) = (was, mine, now) else {
            return mine.or(now).cloned();
        };
        if mine == was || mine == now {
            return Some(now.clone());
        }
        if now == was {
            return Some(mine.clone());
        }
        let next = both(was, mine, now, false);
        clash.set(clash.get() || next.is_none());
        next
    };
    let mut cues = merge_lists((old, &was), (mine, &mine_ids), (here, &here_ids), entry);
    if mine.is_sorted_by_key(|c| c.start) && here.is_sorted_by_key(|c| c.start) {
        cues.sort_by_key(|c| c.start);
    }
    (!clash.get()).then_some(cues)
}

fn merged_captions(old: &Captions, mine: &Captions, here: &Captions) -> Option<Captions> {
    let rest = |of: &Captions| Captions {
        cues: Vec::new(),
        ..of.clone()
    };
    let mut next = merged(&rest(old), &rest(mine), &rest(here))?;
    next.cues = merged_cues(&old.cues, &mine.cues, &here.cues)?;
    check(&next).ok()?;
    Some(next)
}

fn merged_text(
    old: &TextDocument,
    mine: &TextDocument,
    here: &TextDocument,
) -> Option<TextDocument> {
    let captions = merged_captions(
        old.captions.as_ref()?,
        mine.captions.as_ref()?,
        here.captions.as_ref()?,
    )?;
    let rest = |of: &TextDocument| TextDocument {
        captions: None,
        ..of.clone()
    };
    let mut next = merged(&rest(old), &rest(mine), &rest(here))?;
    if let Some(cue) = captions.cues.first().filter(|_| titles::timed(&captions)) {
        next.text = cue.displayed(&captions.limits).text();
    }
    next.captions = Some(Arc::new(captions));
    Some(next)
}

fn text_of(doc: &Document, comp: Uuid, layer: Uuid) -> Option<&TextDocument> {
    let layer = doc.comp(comp)?.layers.iter().find(|l| l.id == layer)?;
    match &layer.kind {
        LayerKind::Text { document } => Some(document),
        _ => None,
    }
}

pub(super) fn followed(
    doc: &Document,
    op: &Op,
    was: &Op,
    over: bool,
) -> Result<Option<Op>, OpError> {
    match (op, was) {
        (
            Op::SetTextDocument {
                comp,
                layer,
                document: mine,
                graph,
            },
            Op::SetTextDocument { document: old, .. },
        ) => {
            let Some(here) = text_of(doc, *comp, *layer) else {
                return Ok(None);
            };
            let changed = |of: &TextDocument| of.captions.is_some() && of.captions != old.captions;
            if old.captions.is_none() || !changed(mine) || !changed(here) {
                return Ok(None);
            }
            match merged_text(old, mine, here) {
                Some(document) => Ok(Some(Op::SetTextDocument {
                    comp: *comp,
                    layer: *layer,
                    document,
                    graph: graph.clone(),
                })),
                None if over => Ok(None),
                None => Err(OpError::BadIndex),
            }
        }
        (Op::EditCaptions { comp, layer, edit }, Op::EditCaptions { edit: was, .. }) => {
            let here = text_of(doc, *comp, *layer).and_then(|text| text.captions.as_ref());
            let Some(here) = here else {
                return Ok(None);
            };
            if let (CaptionsEdit::Set(Some(mine)), CaptionsEdit::Set(Some(old))) = (&**edit, &**was)
            {
                if here == old {
                    return Ok(None);
                }
                return match merged_captions(old, mine, here) {
                    Some(next) => Ok(Some(Op::EditCaptions {
                        comp: *comp,
                        layer: *layer,
                        edit: Box::new(CaptionsEdit::Set(Some(Arc::new(next)))),
                    })),
                    None if over => Ok(None),
                    None => Err(OpError::BadIndex),
                };
            }
            let (CaptionsEdit::Cues { at, remove, cues }, CaptionsEdit::Cues { cues: gone, .. }) =
                (&**edit, &**was)
            else {
                return Ok(None);
            };
            let (mut at, mut cues) = (*at, cues.clone());
            follow(&here.cues, &mut at, *remove, gone, &mut cues, over)?;
            Ok(Some(Op::EditCaptions {
                comp: *comp,
                layer: *layer,
                edit: Box::new(CaptionsEdit::Cues {
                    at,
                    remove: *remove,
                    cues,
                }),
            }))
        }
        (Op::EditTranscript { item, edit }, Op::EditTranscript { edit: was, .. }) => {
            let (
                TranscriptEdit::Words { at, remove, words },
                TranscriptEdit::Words { words: gone, .. },
            ) = (&**edit, &**was)
            else {
                return Ok(None);
            };
            let Some(here) = doc.transcripts.get(item) else {
                return Ok(None);
            };
            let (mut at, mut words) = (*at, words.clone());
            follow(&here.words, &mut at, *remove, gone, &mut words, over)?;
            Ok(Some(Op::EditTranscript {
                item: *item,
                edit: Box::new(TranscriptEdit::Words {
                    at,
                    remove: *remove,
                    words,
                }),
            }))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::captions::cues::CueWord;
    use crate::time::SourceTime;
    use uuid::Uuid;

    fn cue(text: &str, second: i64) -> Cue {
        let start = Rational::new(second, 1).unwrap();
        let end = Rational::new(second + 1, 1).unwrap();
        let words = text
            .split_whitespace()
            .map(|text| CueWord {
                text: text.into(),
                start,
                end,
                emphasis: false,
                speaker: None,
            })
            .collect();
        Cue {
            start,
            end,
            words,
            breaks: vec![],
            item: None,
            label: None,
            dashes: false,
            offset: None,
            extra: Default::default(),
        }
    }

    #[test]
    fn a_deleted_caption_never_redirects_a_correction_to_its_twin() {
        let mut correction = [cue("Yeah, right.", 5)];
        let result = follow(
            &[cue("Yeah.", 6)],
            &mut 0,
            1,
            &[cue("Yeah.", 5)],
            &mut correction,
            false,
        );
        assert_eq!(result, Err(OpError::BadIndex));
    }

    #[test]
    fn two_different_corrections_cannot_silently_replace_each_other() {
        let mut correction = [cue("Here.", 5)];
        assert_eq!(
            follow(
                &[cue("Hear.", 5)],
                &mut 0,
                1,
                &[cue("He.", 5)],
                &mut correction,
                false
            ),
            Err(OpError::BadIndex)
        );
    }

    #[test]
    fn changing_the_word_count_keeps_the_speaker() {
        let word = |text: &str, n| {
            Word::new(
                text,
                SourceTime(Rational::new(n, 1).unwrap()),
                SourceTime(Rational::new(n + 1, 1).unwrap()),
                1.0,
            )
        };
        let old = word("gonna", 0);
        let id = Uuid::now_v7();
        let mut named = old.clone();
        named.speaker = Some(id);
        let mut added = [word("going", 0), word("to", 1)];
        follow(&[named], &mut 0, 1, &[old], &mut added, false).unwrap();
        assert!(added.iter().all(|w| w.speaker == Some(id)));
    }

    #[test]
    fn shortening_a_caption_discards_only_breaks_beyond_the_last_word() {
        let old = cue("one two three four", 1);
        let mut wrapped = old.clone();
        wrapped.breaks = vec![1, 3];
        let mut added = [cue("one two", 1)];
        follow(&[wrapped], &mut 0, 1, &[old], &mut added, false).unwrap();
        assert_eq!(added[0].breaks, [1]);
    }

    #[test]
    fn changing_position_preserves_retimed_emphasis() {
        let old = cue("Yes", 1);
        let mut retimed = old.clone();
        retimed.end = Rational::new(3, 1).unwrap();
        retimed.words[0].emphasis = true;
        let mut added = [old.clone()];
        added[0].offset = Some([0.0, 5.0]);
        follow(&[retimed], &mut 0, 1, &[old], &mut added, false).unwrap();
        assert!(added[0].words[0].emphasis);
    }

    #[test]
    fn emphasis_never_undoes_a_correction() {
        let old = cue("hear we go", 1);
        let mut emphasised = old.clone();
        emphasised.words[2].emphasis = true;
        let corrected = cue("here we go", 1);
        for (theirs, mine) in [(&corrected, &emphasised), (&emphasised, &corrected)] {
            let mut added = [mine.clone()];
            follow(
                std::slice::from_ref(theirs),
                &mut 0,
                1,
                std::slice::from_ref(&old),
                &mut added,
                false,
            )
            .unwrap();
            assert!(added[0].same_text(&corrected));
        }
    }

    #[test]
    fn undo_respects_edit_order_and_tied_starts() {
        let rest = [cue("seven", 7), cue("two", 2), cue("three", 3)];
        assert_eq!(locate(&rest, 1, &[], &[cue("eight", 8)], false), Ok(1));
        assert_eq!(locate(&rest[..1], 1, &[], &[cue("also", 7)], false), Ok(1));
    }
}
