use std::borrow::Cow;

use super::Mask;

const COLOURS: [[u8; 3]; 11] = [
    [0xe8, 0xd4, 0x4d],
    [0x4a, 0xa3, 0xe0],
    [0xd4, 0x5c, 0xb8],
    [0x46, 0xc9, 0x8e],
    [0xe0, 0x70, 0x4a],
    [0xa0, 0x6c, 0xe0],
    [0x9b, 0xd0, 0x4a],
    [0xe2, 0x60, 0x7f],
    [0x3c, 0xc9, 0xc0],
    [0xe0, 0xa3, 0x3c],
    [0x66, 0x73, 0xe6],
];

#[must_use]
pub fn next_colour(masks: &[Mask]) -> [u8; 3] {
    COLOURS
        .into_iter()
        .min_by_key(|c| masks.iter().filter(|m| m.colour == Some(*c)).count())
        .unwrap_or(COLOURS[0])
}

#[must_use]
pub fn without_colours(masks: &[Mask]) -> Cow<'_, [Mask]> {
    if masks.iter().all(|m| m.colour.is_none()) {
        return Cow::Borrowed(masks);
    }
    let mut plain = masks.to_vec();
    for mask in &mut plain {
        mask.colour = None;
    }
    Cow::Owned(plain)
}
