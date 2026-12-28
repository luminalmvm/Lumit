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
        let last = runs.last().map(|(name, _)| name.as_str());
        let name = match last {
            Some(last) if cluster.trim().is_empty() => last.to_owned(),
            _ if fonts::has_letters(family, cluster) => family.to_owned(),
            Some(last) if fonts::has_letters(last, cluster) => last.to_owned(),
            _ => stand_in(cluster, kana).unwrap_or_else(|| family.to_owned()),
        };
        let end = at + cluster.len();
        match runs.last_mut() {
            Some((last, range)) if *last == name => range.end = end,
            _ => runs.push((name, at..end)),
        }
    }
    runs
}

fn stand_in(cluster: &str, kana: bool) -> Option<String> {
    let has = |name: &String| fonts::has_letters(name, cluster);
    let script = script(cluster).map(|s| if kana && &s == b"Hani" { *b"Kana" } else { s });
    std::iter::once(INTER.to_owned())
        .filter(has)
        .chain(script.and_then(fonts::for_script).filter(has))
        .chain(WIDE.map(str::to_owned).into_iter().filter(has))
        .next()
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
        assert_eq!(
            runs(family, "Reel 36 Лента два"),
            [
                (family.to_owned(), 0..8),
                (INTER.to_owned(), 8.."Reel 36 Лента два".len()),
            ]
        );
    }
}
