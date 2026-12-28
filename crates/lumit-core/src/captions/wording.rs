use super::cues::{spaced, Cue, CueWord};
use super::{space_before, words_of};
use crate::time::Rational;

/// `typed`, whose script puts no spaces between words, cut where `old` cut it.
fn split_like(typed: &str, old: &[CueWord], out: &mut Vec<String>) {
    let mut loose = String::new();
    let mut rest = typed;
    while let Some(first) = rest.chars().next() {
        let kept = old
            .iter()
            .map(|w| w.text.trim_end())
            .filter(|t| !t.is_empty() && !spaced(t, t))
            .filter(|t| rest.starts_with(t))
            .max_by_key(|t| t.len());
        if let Some(kept) = kept {
            out.extend(words_of(&std::mem::take(&mut loose)));
            out.push(kept.to_owned());
            rest = &rest[kept.len()..];
        } else {
            loose.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out.extend(words_of(&loose));
}

fn tokens(text: &str, old: Option<&[CueWord]>) -> (Vec<String>, Vec<usize>) {
    let mut out: Vec<String> = Vec::new();
    let mut breaks = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let start = out.len();
        if start > 0 {
            breaks.push(start);
        }
        let mut prefix = String::new();
        for token in line.split_whitespace() {
            if !token
                .chars()
                .any(|c| c.is_alphanumeric() || crate::text::emoji::candidate(c))
            {
                if out.len() > start {
                    if let Some(last) = out.last_mut() {
                        last.push(' ');
                        last.push_str(token);
                    }
                } else {
                    prefix.push_str(token);
                    prefix.push(' ');
                }
            } else {
                let from = out.len();
                match old {
                    Some(old) => split_like(token, old, &mut out),
                    None => out.push(token.to_owned()),
                }
                if let Some(first) = out.get_mut(from) {
                    first.insert_str(0, &std::mem::take(&mut prefix));
                }
                if from > start {
                    space_before(&mut out, from);
                }
            }
        }
        if !prefix.is_empty() {
            out.push(prefix.trim_end().to_owned());
        }
    }
    (out, breaks)
}

fn folded(s: &str) -> String {
    let key: String = s
        .chars()
        .filter(|x| x.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if key.is_empty() {
        s.to_owned()
    } else {
        key
    }
}

pub(super) fn split_legacy(cue: &mut Cue) {
    for index in (0..cue.words.len()).rev() {
        let w = &cue.words[index];
        if !w.text.contains(char::is_whitespace) || !w.text.contains(crate::text::emoji::candidate)
        {
            continue;
        }
        let (pieces, _) = tokens(&w.text, None);
        let count = pieces.len();
        if count < 2 {
            continue;
        }
        let source = w.clone();
        let split = pieces.into_iter().enumerate().map(|(i, text)| CueWord {
            text,
            start: distribute(source.start, source.end, i, count),
            end: distribute(source.start, source.end, i + 1, count),
            ..source.clone()
        });
        cue.words.splice(index..=index, split);
        for at in &mut cue.breaks {
            if *at > index {
                *at += count - 1;
            }
        }
    }
}

fn distribute(from: Rational, to: Rational, i: usize, count: usize) -> Rational {
    let frac = Rational::new(i as i64, count as i64);
    to.checked_sub(from)
        .and_then(|d| d.checked_mul(frac?))
        .and_then(|d| from.checked_add(d))
        .unwrap_or(from)
}

pub fn retimed(old: &Cue, text: &str) -> Cue {
    let (tokens, breaks) = tokens(text, Some(&old.words));
    let mut next = old.clone();
    next.words.clear();
    next.breaks = breaks;
    let n = old.words.len();
    let m = tokens.len();
    let mut a = 0;
    let mut b = 0;
    let mut pairs = Vec::new();
    while a < n && b < m {
        if folded(&old.words[a].text) == folded(&tokens[b]) {
            pairs.push((a, b));
            a += 1;
            b += 1;
            continue;
        }
        let best = (a..n.min(a + 32))
            .flat_map(|i| (b..m.min(b + 32)).map(move |j| (i, j)))
            .filter(|&(i, j)| folded(&old.words[i].text) == folded(&tokens[j]))
            .min_by_key(|&(i, j)| (i - a) + (j - b));
        let Some((i, j)) = best else { break };
        a = i;
        b = j;
    }
    let (mut first, mut start) = (0, 0);
    for (end, stop) in pairs.into_iter().chain([(n, m)]) {
        let count = stop - start;
        let prior = &old.words[first..end];
        let full = first == 0 && end == n && n > 1 && m > 1;
        let mut shift = None;
        let (from, to) = if count == 0 {
            (old.start, old.start)
        } else if full {
            (old.start, old.end)
        } else if let (Some(left), Some(right)) = (prior.first(), prior.last()) {
            (left.start, right.end)
        } else {
            let lo = first.checked_sub(1).map_or(old.start, |p| old.words[p].end);
            let hi = old.words.get(end).map_or(old.end, |w| w.start);
            if lo < hi {
                (lo, hi)
            } else if let Some(left) = next.words.last_mut() {
                let mid = distribute(left.start, left.end, 1, 2);
                left.end = mid;
                (mid, lo)
            } else if let Some(right) = old.words.get(end) {
                let mid = distribute(right.start, right.end, 1, 2);
                shift = Some(mid);
                (right.start, mid)
            } else {
                (lo, lo)
            }
        };
        for (i, t) in tokens[start..stop].iter().enumerate() {
            let mut word = prior
                .get(i)
                .or_else(|| prior.last())
                .cloned()
                .unwrap_or(CueWord {
                    text: String::new(),
                    start: from,
                    end: to,
                    speaker: old.words.first().and_then(|w| w.speaker),
                    emphasis: false,
                });
            word.text = t.clone();
            if count != prior.len() || full {
                word.start = distribute(from, to, i, count);
                word.end = distribute(from, to, i + 1, count);
            }
            next.words.push(word);
        }
        if let Some(source) = old.words.get(end) {
            let mut word = source.clone();
            word.text = tokens[stop].clone();
            if let Some(t) = shift {
                word.start = t;
            }
            next.words.push(word);
        }
        first = end + 1;
        start = stop + 1;
    }
    next.extra.insert("authored".into(), true.into());
    next
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::show::tests::{cue, word};
    use super::*;

    #[test]
    fn a_corrected_caption_reads_as_typed_and_keeps_the_times_it_can() {
        let said = [("We", 0), ("went", 300), ("home", 600), ("late.", 1200)];
        let said = said.map(|(text, at)| word(text, at, at + 300));
        let old = cue(None, said.to_vec());
        let typed = |text: &str| {
            let new = retimed(&old, text);
            assert_eq!(new.lines(), text.lines().collect::<Vec<_>>());
            assert_eq!((new.start, new.end), (old.start, old.end));
            for pair in new.words.windows(2) {
                assert!(pair[0].end <= pair[1].start, "{text}: {pair:?}");
            }
            assert!(new.words.iter().all(|w| w.start < w.end), "{text}");
            let same = |w: &&CueWord| old.words.contains(w);
            (new.words.iter().filter(same).count(), new.words)
        };
        assert_eq!(typed("We went home\nlate.").0, 4);
        assert_eq!(typed("We went home too late.").0, 4);
        assert_eq!(typed("We went late.").0, 3);
        let (kept, words) = typed("We all went home late.");
        assert_eq!(kept, 3);
        assert_eq!(words[1].speaker, old.words[0].speaker);
        assert_eq!(typed("So we went home late.").1.len(), 5);
        assert_eq!(typed("We went home - late.").0, 3);
        assert_eq!(typed("Nobody stayed").0, 0);
    }
}
