use unicode_properties::emoji::{EmojiStatus, UnicodeEmoji};

pub fn candidate(c: char) -> bool {
    !c.is_ascii() && (c.is_emoji_char() || c == '\u{20e3}')
}

pub fn presentation(cluster: &str) -> bool {
    if cluster.contains('\u{fe0e}') {
        return false;
    }
    cluster.contains('\u{20e3}')
        || cluster.chars().next().is_some_and(|c| {
            candidate(c)
                && (cluster.contains('\u{fe0f}')
                    || cluster.contains('\u{200d}')
                    || matches!(
                        c.emoji_status(),
                        EmojiStatus::EmojiPresentation
                            | EmojiStatus::EmojiPresentationAndModifierBase
                            | EmojiStatus::EmojiPresentationAndEmojiComponent
                            | EmojiStatus::EmojiPresentationAndModifierAndEmojiComponent
                    ))
        })
}
