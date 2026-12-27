use super::{merge, CaptionsEdit, Cue, Document, LayerKind, Op, OpError, TranscriptEdit, Word};
use crate::time::Rational;
use serde::{de::DeserializeOwned, Serialize};

trait Timed: PartialEq + Serialize + DeserializeOwned {
    fn span(&self) -> (Rational, Rational);
    fn same_source(&self, _other: &Self) -> bool {
        true
    }
    fn same_text(&self, other: &Self) -> bool;
    fn fit_words(&mut self, _old: &Self, _mine: &Self, _here: &Self) {}
}

impl Timed for Word {
    fn span(&self) -> (Rational, Rational) {
        (self.start.0, self.end.0)
    }
    fn same_text(&self, other: &Self) -> bool {
        self.text == other.text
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
        let typed = if mine.span() == old.span() && here.same_text(old) {
            mine
        } else if here.span() == old.span() && mine.same_text(old) {
            here
        } else {
            return;
        };
        if self.span() == old.span() || self.end < self.start {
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
        for word in &mut self.words {
            word.start = along(word.start).clamp(self.start, self.end);
            word.end = along(word.end).clamp(word.start, self.end);
        }
    }
}

fn locate<T: Timed>(here: &[T], at: usize, gone: &[T], added: &[T]) -> Result<usize, OpError> {
    if gone.is_empty() {
        let Some(first) = added.first() else {
            return Ok(at);
        };
        if here.windows(added.len()).any(|run| run == added) {
            return Err(OpError::BadIndex);
        }
        let mut low = 0;
        let mut high = here.len();
        for (i, entry) in here
            .iter()
            .enumerate()
            .filter(|(_, e)| e.same_source(first))
        {
            if entry.span().0 < first.span().0 {
                low = i + 1;
            } else {
                high = i;
                break;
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
        .or_else(|| {
            if added.len() != gone.len() {
                return None;
            }
            find(|a, b| a.span() == b.span())
                .or_else(|| {
                    find(|a, b| {
                        let (start, end) = a.span();
                        let (from, to) = b.span();
                        a.same_text(b) && start < to && from < end
                    })
                })
                .or_else(|| find(T::same_text).filter(|found| *found == Ok(at)))
        })
        .unwrap_or(Err(OpError::BadIndex))
}

fn follow<T: Timed>(
    here: &[T],
    at: &mut usize,
    remove: usize,
    gone: &[T],
    added: &mut [T],
) -> Result<(), OpError> {
    if gone.len() != remove {
        return Err(OpError::BadIndex);
    }
    *at = locate(here, *at, gone, added)?;
    if added.len() == remove {
        for ((old, mine), now) in gone.iter().zip(added).zip(here.iter().skip(*at)) {
            if now == old {
                continue;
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

pub(super) fn followed(doc: &Document, op: &Op, was: &Op) -> Result<Option<Op>, OpError> {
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
            follow(&here.cues, &mut at, *remove, gone, &mut cues)?;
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
            follow(&here.words, &mut at, *remove, gone, &mut words)?;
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
