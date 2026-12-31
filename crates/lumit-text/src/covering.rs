use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::fonts;

const INTER: &str = "Inter";
const WIDE: [&str; 5] = [
    "Arial Unicode MS",
    "Segoe UI",
    "Arial",
    "Noto Sans",
    "DejaVu Sans",
];

#[must_use]
pub fn runs(family: &str, text: &str) -> Vec<(String, Range<usize>)> {
    let kana = text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c));
    let mut runs: Vec<(String, Range<usize>)> = Vec::new();
    for (at, cluster) in text.grapheme_indices(true) {
        let end = at + cluster.len();
        let last = runs.last().map(|(name, _)| name.as_str());
        let name = match last {
            Some(last) if cluster.trim().is_empty() => last.to_owned(),
            _ => [Some(family), Some(INTER), last]
                .into_iter()
                .flatten()
                .find(|name| fonts::has_letters(name, cluster))
                .map(str::to_owned)
                .or_else(|| stand_in(cluster, kana))
                .unwrap_or_else(|| family.to_owned()),
        };
        let gap = match runs.last_mut() {
            Some((last, range)) if *last == name => {
                range.end = end;
                continue;
            }
            Some((last, range)) if last != family => {
                let said = text.get(range.clone()).unwrap_or_default().trim_end();
                range.end = range.start + said.len();
                range.end..at
            }
            _ => at..at,
        };
        if name == family {
            runs.push((name, gap.start..end));
        } else {
            if !gap.is_empty() {
                runs.push((family.to_owned(), gap));
            }
            runs.push((name, at..end));
        }
    }
    runs
}

fn stand_in(cluster: &str, kana: bool) -> Option<String> {
    let has = |name: &String| fonts::has_letters(name, cluster);
    let script = script(cluster).map(|s| if kana && &s == b"Hani" { *b"Kana" } else { s });
    let system = script.and_then(fonts::for_script);
    system.into_iter().chain(WIDE.map(str::to_owned)).find(has)
}

fn script(cluster: &str) -> Option<[u8; 4]> {
    let mut buffer = harfrust::Buffer::new();
    for ch in cluster.chars() {
        buffer.push(u32::from(ch), 0);
    }
    buffer.guess_segment_properties();
    buffer.script().map(|script| script.tag().to_be_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_the_interface_font_lacks_come_from_one_that_has_them() {
        let family = fonts::INTERFACE;
        let text = "Reel 36 Лента два 7";
        let split = runs(family, text);
        let split: Vec<_> = split
            .iter()
            .map(|(name, at)| (name.as_str(), &text[at.clone()]))
            .collect();
        assert_eq!(
            split,
            [(family, "Reel 36 "), (INTER, "Лента два"), (family, " 7")]
        );
    }
}
