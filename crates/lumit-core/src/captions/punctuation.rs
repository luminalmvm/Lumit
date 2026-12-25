use super::cues::{Cue, Limits};
use std::borrow::Cow;

pub(super) fn mark(c: char) -> u16 {
    match c {
        '.' | '。' | '．' => 1,
        ',' | '，' | '、' | '،' => 2,
        '?' | '？' | '؟' => 4,
        '!' | '！' => 8,
        ':' | '：' => 16,
        ';' | '；' | '؛' => 32,
        '…' | '⋯' => 64,
        '-' | '‐' | '‑' | '‒' | '–' | '—' | '―' => 128,
        '"' | '“' | '”' | '„' | '«' | '»' | '「' | '」' | '『' | '』' => 256,
        '\'' | '’' | '‘' | 'ʼ' => 512,
        '(' | ')' | '[' | ']' | '{' | '}' | '（' | '）' | '［' | '］' | '｛' | '｝'
        | '【' | '】' | '〈' | '〉' | '《' | '》' => 1024,
        _ => 0,
    }
}

impl Cue {
    pub fn displayed(&self, limits: &Limits) -> Cow<'_, Self> {
        let mask = limits.remove_punctuation;
        let mut view = Cow::Borrowed(self);
        if mask != 0 {
            for (i, word) in self.words.iter().enumerate() {
                if word.text.chars().any(|c| mark(c) & mask != 0)
                    || mask & 64 != 0 && word.text.contains("...")
                {
                    let text = &mut view.to_mut().words[i].text;
                    if mask & 64 != 0 {
                        *text = text.replace("...", "");
                    }
                    text.retain(|c| mark(c) & mask == 0);
                }
            }
        }
        view
    }
}
