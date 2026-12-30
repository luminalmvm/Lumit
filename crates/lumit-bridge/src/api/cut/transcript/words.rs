//! Changes to the words themselves: corrections and who said them. The
//! media is never touched.

use lumit_core::time::SourceTime;
use lumit_core::transcript::{Transcript, TranscriptEdit, Word};

use super::*;

#[frb(ignore)]
fn timed(original: &Word, start: Rational, end: Rational) -> Word {
    let mut word = original.clone();
    word.start = SourceTime(start);
    word.end = SourceTime(end);
    word.extra.insert("manual_edges".into(), true.into());
    word.extra.remove("review");
    word.confidence = 1.;
    word
}

#[frb(ignore)]
fn unspaced(text: &str) -> bool {
    !spaced(text, "a") || !spaced("a", text)
}

#[frb(ignore)]
fn cut_like(old: &[Word], texts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    for (i, text) in texts.iter().enumerate() {
        if !unspaced(text) {
            at += usize::from(old.get(at).is_some_and(|w| w.text == *text));
            out.push(text.clone());
            continue;
        }
        let mut rest = text.as_str();
        while let Some(word) = old.get(at).filter(|w| !w.text.is_empty()) {
            let Some(after) = rest.strip_prefix(word.text.as_str()) else {
                break;
            };
            out.push(word.text.clone());
            (rest, at) = (after, at + 1);
        }
        let mut tail: Vec<String> = Vec::new();
        if i + 1 == texts.len() {
            for word in old.iter().skip(at).rev().filter(|w| !w.text.is_empty()) {
                let Some(before) = rest.strip_suffix(word.text.as_str()) else {
                    break;
                };
                tail.push(word.text.clone());
                rest = before;
            }
        }
        if !rest.is_empty() {
            out.push(rest.to_owned());
        }
        out.extend(tail.into_iter().rev());
    }
    out
}

#[frb(ignore)]
fn kept_ends(old: &[Word], texts: &[String]) -> (usize, usize) {
    let most = old.len().min(texts.len());
    let same = |(word, text): &(&Word, &String)| word.text == **text;
    let head = old.iter().zip(texts).take_while(same).count();
    let tail = (old.iter().rev().zip(texts.iter().rev()))
        .take(most - head)
        .take_while(same)
        .count();
    if head + tail < old.len() {
        (head, tail)
    } else if old.len() == texts.len() {
        (0, 0)
    } else if head > 0 {
        (head - 1, tail)
    } else {
        (0, tail.saturating_sub(1))
    }
}

#[frb(ignore)]
fn corrected(
    transcript: &Transcript,
    edit: &BridgeWordsEdit,
    aligner: Option<&mut crate::speech::correction::Aligner<'_>>,
) -> Result<Vec<Word>, BridgeError> {
    let at = edit.at as usize;
    let end = at
        .checked_add(edit.remove as usize)
        .ok_or(BridgeError::InvalidParam)?;
    let old = transcript
        .words
        .get(at..end)
        .ok_or(BridgeError::InvalidParam)?;
    if edit
        .expected
        .as_ref()
        .is_some_and(|expected| old.iter().map(|w| &w.text).ne(expected.iter()))
    {
        return Err(BridgeError::InvalidItem);
    }
    if let Some(boundary) = edit.boundary {
        let [left, right] = old else {
            return Err(BridgeError::InvalidParam);
        };
        if left.speaker != right.speaker
            || edit.start.is_some()
            || edit.end.is_some()
            || old.iter().map(|w| &w.text).ne(&edit.texts)
        {
            return Err(BridgeError::InvalidParam);
        }
        let edge = crate::speech::time_of(boundary)?;
        if edge <= left.start.0 || edge >= right.end.0 {
            return Err(BridgeError::InvalidTime);
        }
        return Ok(vec![
            timed(left, left.start.0, edge),
            timed(right, edge, right.end.0),
        ]);
    }
    let texts = &edit.texts;
    if texts.is_empty() {
        return Ok(vec![]);
    }
    let speaker = old.first().and_then(|w| w.speaker);
    if old.iter().any(|w| w.speaker != speaker) {
        return Err(BridgeError::InvalidParam);
    }
    let prev = transcript.words[..at]
        .iter()
        .rev()
        .find(|w| w.speaker == speaker)
        .map_or(Rational::ZERO, |w| w.end.0);
    let next = transcript.words[end..]
        .iter()
        .find(|w| w.speaker == speaker)
        .map(|w| w.start.0);
    let from = old.first().map_or(prev, |w| w.start.0);
    let to = old.last().map_or(next.unwrap_or(from), |w| w.end.0);
    if edit.start.is_some() || edit.end.is_some() {
        if old.len() != 1 || texts.len() != 1 {
            return Err(BridgeError::InvalidParam);
        }
        let a = edit
            .start
            .map(crate::speech::time_of)
            .transpose()?
            .unwrap_or(from);
        let b = edit
            .end
            .map(crate::speech::time_of)
            .transpose()?
            .unwrap_or(to);
        if a < prev || a >= b || next.is_some_and(|n| b > n) {
            return Err(BridgeError::InvalidTime);
        }
        return Ok(vec![timed(&old[0], a, b)]);
    }
    let texts = &cut_like(old, texts)[..];
    let (head, tail) = kept_ends(old, texts);
    if head + tail > 0 {
        let changed = head..old.len() - tail;
        let edit = BridgeWordsEdit {
            at: edit.at + head as u32,
            remove: changed.len() as u32,
            texts: texts[head..texts.len() - tail].to_vec(),
            expected: None,
            ..edit.clone()
        };
        let words = corrected(transcript, &edit, aligner)?;
        let mut after = old[changed.end..].to_vec();
        if let Some(next) = after.first_mut().filter(|_| words.is_empty()) {
            next.paragraph |= old[changed].iter().any(|w| w.paragraph);
        }
        let before = old[..head].iter().cloned();
        return Ok(before.chain(words).chain(after).collect());
    }
    let aligner = aligner.ok_or(BridgeError::InvalidParam)?;
    let folded = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let same = old.len() == texts.len();
    let equivalent = same
        && old
            .iter()
            .zip(texts)
            .all(|(w, t)| folded(&w.text) == folded(t));
    let manual = old.iter().any(|w| w.extra.contains_key("manual_edges"));
    if manual && !same && old.len() > 1 {
        return Err(BridgeError::InvalidTime);
    }
    let pad = Rational::new(1, 5).map_err(|_| BridgeError::InvalidTime)?;
    let low = from.checked_sub(pad).unwrap_or(from).max(prev);
    let high = to.checked_add(pad).unwrap_or(to);
    let high = next.map_or(high, |n| n.min(high));
    let competing = transcript.speakers.len() > 1
        && transcript.words[..transcript.words.partition_point(|w| w.start.0 < high)]
            .iter()
            .rev()
            .any(|w| w.end.0 > low && w.speaker != speaker);
    let spans = if equivalent || manual || competing {
        None
    } else {
        aligner.measure(&edit.item, transcript, low, high, texts)
    };
    if aligner.cancelled() {
        return Ok(Vec::new());
    }
    let duration = to.checked_sub(from).map_err(|_| BridgeError::InvalidTime)?;
    let edge = |i: usize| {
        let fraction = Rational::from_i128(i as i128, texts.len() as i128)?;
        duration
            .checked_mul(fraction)
            .and_then(|offset| from.checked_add(offset))
    };
    let mut out = Vec::with_capacity(texts.len());
    for (i, text) in texts.iter().enumerate() {
        let mut word = if same {
            old[i].clone()
        } else {
            let mut w = Word::new(
                text.clone(),
                SourceTime(edge(i).map_err(|_| BridgeError::InvalidTime)?),
                SourceTime(edge(i + 1).map_err(|_| BridgeError::InvalidTime)?),
                0.,
            );
            if manual {
                w.extra.insert("manual_edges".into(), true.into());
            }
            w.speaker = old.first().and_then(|w| w.speaker);
            w.paragraph = i == 0 && old.first().is_some_and(|w| w.paragraph);
            w
        };
        word.text = text.clone();
        word.extra.insert("corrected".into(), true.into());
        if let Some(&(a, b, p)) = spans.as_ref().and_then(|v| v.get(i)) {
            word.start = a;
            word.end = b;
            word.confidence = p;
            word.extra.remove("review");
        } else if same && old.len() == 1 {
            word.confidence = if word.confidence > 0. {
                word.confidence
            } else {
                1.
            };
        } else if !equivalent && !(same && manual) {
            aligner.estimated();
            word.extra.insert("review".into(), true.into());
            word.confidence = 0.01;
        }
        if word.start >= word.end {
            return Err(BridgeError::InvalidTime);
        }
        out.push(word);
    }
    Ok(out)
}

/// [`ProjectReference::correct_words`].
#[frb(ignore)]
pub(super) fn correct(
    project: &ProjectReference,
    edits: Vec<BridgeWordsEdit>,
    mut aligner: Option<&mut crate::speech::correction::Aligner<'_>>,
) -> Result<(), BridgeError> {
    let state = project.state()?;
    let mut pending = state
        .read()
        .map_err(|_| BridgeError::ReadFailed)?
        .store
        .begin_edit();
    let base = pending.snapshot();
    let mut changed = Vec::with_capacity(edits.len());
    let mut sources = Vec::new();
    let mut limit = None;
    let mut edits = edits;
    // The latest first in each item, so an earlier one's place holds.
    edits.sort_by(|a, b| (a.item.id(), b.at).cmp(&(b.item.id(), a.at)));
    let replacement = |item, at, remove, words| Op::EditTranscript {
        item,
        edit: Box::new(TranscriptEdit::Words { at, remove, words }),
    };
    for edit in &edits {
        let item = edit.item.id();
        if sources.last() != Some(&item) {
            sources.push(item);
        }
        let (at, remove) = (edit.at as usize, edit.remove as usize);
        if limit.is_some_and(|(id, bound)| id == item && at.saturating_add(remove) > bound) {
            return Err(BridgeError::InvalidParam);
        }
        limit = Some((item, at));
        let view = pending.snapshot();
        let transcript = view
            .transcripts
            .get(&item)
            .ok_or(BridgeError::InvalidItem)?;
        let words = corrected(transcript, edit, aligner.as_deref_mut())?;
        if let Some(worker) = aligner.as_deref_mut() {
            if worker.cancelled() {
                return Ok(());
            }
            worker.advance();
        }
        let mut first = at;
        let mut end = at + remove;
        let mut words = words;
        if words.is_empty() && transcript.words[at..end].iter().any(|w| w.paragraph) {
            if let Some(next) = transcript.words.get(end) {
                words.push(Word {
                    paragraph: true,
                    ..next.clone()
                });
                end += 1;
            }
        }
        let mut last = end;
        if let (Some(a), Some(z)) = (words.first(), words.last()) {
            first = transcript.words[..at].partition_point(|w| w.start <= a.start);
            last += transcript.words[last..].partition_point(|w| w.start < z.start);
            words.extend_from_slice(&transcript.words[first..at]);
            words.extend_from_slice(&transcript.words[end..last]);
            words.sort_by_key(|w| w.start);
        }
        changed.push((item, first, last - first, words.clone()));
        drop(view);
        pending = pending
            .stage(replacement(item, first, last - first, words))
            .map_err(BridgeError::OpError)?;
    }
    if changed.is_empty() {
        return Ok(());
    }
    let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
    let live = state.store.snapshot();
    if !std::sync::Arc::ptr_eq(&live, &base) {
        if sources
            .iter()
            .any(|id| live.transcripts.get(id) != base.transcripts.get(id))
        {
            return Err(BridgeError::InvalidItem);
        }
        pending = state.store.begin_edit();
        for (item, first, remove, words) in &changed {
            pending = pending
                .stage(replacement(*item, *first, *remove, words.clone()))
                .map_err(BridgeError::OpError)?;
        }
    }
    if aligner.is_some_and(|worker| worker.cancelled()) {
        return Ok(());
    }
    state
        .store
        .commit_edit(pending)
        .ok_or(BridgeError::InvalidItem)?;
    Ok(())
}

/// [`ProjectReference::set_spoken_speaker`].
#[frb(ignore)]
pub(super) fn set_speaker(
    project: &ProjectReference,
    runs: Vec<BridgeWordRun>,
    speaker: Option<String>,
) -> Result<(), BridgeError> {
    let speaker = speaker
        .map(|s| Uuid::parse_str(&s))
        .transpose()
        .map_err(|_| BridgeError::InvalidParam)?;
    let state = project.state()?;
    let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
    let doc = state.store.snapshot();
    let mut ops = Vec::new();
    let mut joined: Vec<Uuid> = Vec::new();
    for run in runs {
        let item = run.item.id();
        let transcript = doc.transcripts.get(&item).ok_or(BridgeError::InvalidItem)?;
        if let Some(id) = speaker {
            let known = transcript.speakers.iter().any(|s| s.id == id);
            if !known && !joined.contains(&item) {
                let them = doc
                    .transcripts
                    .values()
                    .flat_map(|t| t.speakers.iter())
                    .find(|s| s.id == id)
                    .ok_or(BridgeError::InvalidParam)?;
                let mut list = transcript.speakers.clone();
                list.push(them.clone());
                ops.push(Op::EditTranscript {
                    item,
                    edit: Box::new(TranscriptEdit::Speakers(list)),
                });
                joined.push(item);
            }
        }
        let (from, to) = (run.from as usize, run.to as usize);
        let words = transcript
            .words
            .get(from..=to)
            .ok_or(BridgeError::InvalidParam)?
            .iter()
            .map(|w| Word {
                speaker,
                ..w.clone()
            })
            .collect::<Vec<_>>();
        ops.push(Op::EditTranscript {
            item,
            edit: Box::new(TranscriptEdit::Words {
                at: from,
                remove: words.len(),
                words,
            }),
        });
    }
    if ops.is_empty() {
        return Ok(());
    }
    state
        .store
        .commit(Op::Batch { ops })
        .map_err(BridgeError::OpError)?;
    Ok(())
}
