use super::{merge, CaptionsEdit, Cue, Document, LayerKind, Op, OpError, TranscriptEdit, Word};
use crate::time::Rational;
use serde::{de::DeserializeOwned, Serialize};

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
            if !over && !now.same_text(old) && !mine.same_text(old) && !mine.same_text(now) {
                return Err(OpError::BadIndex);
            }
            let value = |entry: &T| serde_json::to_value(entry).map_err(|_| OpError::BadIndex);
            let merged = merge(Some(&value(old)?), Some(&value(mine)?), Some(&value(now)?))
                .ok_or(OpError::BadIndex)?;
            let mut next: T = serde_json::from_value(merged).map_err(|_| OpError::BadIndex)?;
            next.fit_words(old, mine, now);
            *mine = next;
        }
    }
    Ok(())
}

pub(super) fn followed(
    doc: &Document,
    op: &Op,
    was: &Op,
    over: bool,
) -> Result<Option<Op>, OpError> {
    match (op, was) {
        (Op::EditCaptions { comp, layer, edit }, Op::EditCaptions { edit: was, .. }) => {
            let (CaptionsEdit::Cues { at, remove, cues }, CaptionsEdit::Cues { cues: gone, .. }) =
                (&**edit, &**was)
            else {
                return Ok(None);
            };
            let source = doc
                .comp(*comp)
                .and_then(|c| c.layers.iter().find(|l| l.id == *layer));
            let Some(LayerKind::Text { document }) = source.map(|l| &l.kind) else {
                return Ok(None);
            };
            let Some(here) = document.captions.as_ref() else {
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
