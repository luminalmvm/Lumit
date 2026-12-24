use std::borrow::Cow;

const MAGIC: u32 = u32::from_le_bytes(*b"LPK1");
const HEADER_WORDS: usize = 4;
const TILE: usize = 8;
const TILE_WORDS: usize = 64;
const HALF: usize = 32;

fn tiles(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    (width as usize)
        .div_ceil(TILE)
        .checked_mul((height as usize).div_ceil(TILE))
}

#[must_use]
pub fn most_bytes(width: u32, height: u32) -> Option<usize> {
    tiles(width, height)?
        .checked_mul(TILE_WORDS + 2)?
        .checked_add(HEADER_WORDS)?
        .checked_mul(4)
}

#[must_use]
pub fn packed_bytes(width: u32, height: u32, payload_words: u32) -> Option<usize> {
    tiles(width, height)?
        .checked_mul(2)?
        .checked_add(payload_words as usize)?
        .checked_add(HEADER_WORDS)?
        .checked_mul(4)
}

fn split(pixel: u32) -> [i32; 4] {
    let [r, g, b, a] = pixel.to_le_bytes().map(i32::from);
    [(r - g + 128) & 255, g, (b - g + 128) & 255, a]
}

fn join([r, g, b, a]: [i32; 4]) -> u32 {
    u32::from_le_bytes([r + g - 128, g, b + g - 128, a].map(|v| (v & 255) as u8))
}

fn guess(left: i32, up: i32, corner: i32) -> i32 {
    (left + up - corner).clamp(left.min(up), left.max(up))
}

fn fold(value: i32, guess: i32) -> u32 {
    let d = ((value - guess + 128) & 255) - 128;
    ((d << 1) ^ (d >> 31)) as u32 & 255
}

fn unfold(code: u32, guess: i32) -> i32 {
    let code = code as i32;
    (guess + ((code >> 1) ^ -(code & 1))) & 255
}

fn widths(packed: u32) -> [[u32; 4]; 2] {
    let at = |i: u32| (packed >> (i * 4)) & 15;
    [[at(0), at(1), at(2), at(3)], [at(4), at(5), at(6), at(7)]]
}

fn payload_words(widths: [[u32; 4]; 2]) -> usize {
    let sums = widths.map(|w| w.iter().sum::<u32>() as usize);
    1 + (sums[0] * (HALF - 1) + sums[1] * HALF).div_ceil(32)
}

#[must_use]
pub fn pack(pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let count = tiles(width, height)?;
    let (w, h) = (width as usize, height as usize);
    if pixels.len() != w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    let mut index = Vec::with_capacity(count * 2);
    let mut payload: Vec<u32> = Vec::with_capacity(count * TILE_WORDS / 2);
    for top in (0..h).step_by(TILE) {
        for left in (0..w).step_by(TILE) {
            let mut codes = [[0u32; 4]; TILE_WORDS];
            let mut above = [[0i32; 4]; TILE];
            let mut first = 0;
            for y in 0..TILE.min(h - top) {
                let from = ((top + y) * w + left) * 4;
                let row = pixels.get(from..from + TILE.min(w - left) * 4)?;
                let (mut before, mut corner) = ([0; 4], [0; 4]);
                for (x, pixel) in row.chunks_exact(4).enumerate() {
                    let pixel = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
                    let value = split(pixel);
                    let up = above[x];
                    if x + y == 0 {
                        first = pixel;
                    } else {
                        for c in 0..4 {
                            let near = match (x, y) {
                                (_, 0) => before[c],
                                (0, _) => up[c],
                                _ => guess(before[c], up[c], corner[c]),
                            };
                            codes[y * TILE + x][c] = fold(value[c], near);
                        }
                    }
                    above[x] = value;
                    before = value;
                    corner = up;
                }
            }
            let mut packed = 0u32;
            for (half, codes) in codes.chunks_exact(HALF).enumerate() {
                for c in 0..4 {
                    let most = codes.iter().fold(0, |m, code| m | code[c]);
                    packed |= (32 - most.leading_zeros()) << ((half * 4 + c) * 4);
                }
            }
            index.push(u32::try_from(payload.len()).ok()?);
            index.push(packed);
            payload.push(first);
            let (mut held, mut fill) = (0u64, 0u32);
            let widths = widths(packed);
            for (i, code) in codes.iter().enumerate().skip(1) {
                for (bits, code) in widths[i / HALF].iter().zip(code) {
                    held |= u64::from(*code) << fill;
                    fill += bits;
                }
                if fill >= 32 {
                    payload.push(held as u32);
                    held >>= 32;
                    fill -= 32;
                }
            }
            if fill > 0 {
                payload.push(held as u32);
            }
        }
    }
    let used = u32::try_from(payload.len()).ok()?;
    let mut out = Vec::with_capacity((HEADER_WORDS + index.len() + payload.len()) * 4);
    for word in [MAGIC, width, height, used]
        .iter()
        .chain(&index)
        .chain(&payload)
    {
        out.extend_from_slice(&word.to_le_bytes());
    }
    Some(out)
}

struct Parts<'a> {
    index: &'a [u8],
    payload: &'a [u8],
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let at = at.checked_mul(4)?;
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

fn parts(packed: &[u8], width: u32, height: u32) -> Option<Parts<'_>> {
    let head = [MAGIC, width, height];
    if head
        .iter()
        .enumerate()
        .any(|(i, want)| word(packed, i) != Some(*want))
        || packed.len() != packed_bytes(width, height, word(packed, 3)?)?
    {
        return None;
    }
    let (index, payload) = packed
        .get(HEADER_WORDS * 4..)?
        .split_at_checked(tiles(width, height)? * 8)?;
    let held = payload.len() / 4;
    let whole = index.chunks_exact(8).all(|tile| {
        let (Some(at), Some(bits)) = (word(tile, 0), word(tile, 1)) else {
            return false;
        };
        let bits = widths(bits);
        bits.iter().flatten().all(|b| *b <= 8)
            && (at as usize)
                .checked_add(payload_words(bits))
                .is_some_and(|end| end <= held)
    });
    whole.then_some(Parts { index, payload })
}

#[must_use]
pub fn is_whole(packed: &[u8], width: u32, height: u32) -> bool {
    parts(packed, width, height).is_some()
}

#[must_use]
pub fn unpack(packed: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let Parts { index, payload } = parts(packed, width, height)?;
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w.checked_mul(h)?.checked_mul(4)?];
    for (tile, entry) in index.chunks_exact(8).enumerate() {
        let across = w.div_ceil(TILE);
        let (left, top) = (tile % across * TILE, tile / across * TILE);
        let bits = widths(word(entry, 1)?);
        let mut next = word(entry, 0)? as usize;
        let first = split(word(payload, next)?);
        next += 1;
        let (mut held, mut fill) = (0u64, 0u32);
        let mut above = [[0i32; 4]; TILE];
        for y in 0..TILE {
            let bits = bits[y * TILE / HALF];
            let need: u32 = bits.iter().sum();
            let (mut before, mut corner) = ([0; 4], [0; 4]);
            let mut row = [0u8; TILE * 4];
            for x in 0..TILE {
                let up = above[x];
                let value = if x + y == 0 {
                    first
                } else {
                    if fill < need {
                        held |= u64::from(word(payload, next)?) << fill;
                        next += 1;
                        fill += 32;
                    }
                    let mut value = [0; 4];
                    for c in 0..4 {
                        let near = match (x, y) {
                            (_, 0) => before[c],
                            (0, _) => up[c],
                            _ => guess(before[c], up[c], corner[c]),
                        };
                        value[c] = unfold(held as u32 & ((1 << bits[c]) - 1), near);
                        held >>= bits[c];
                    }
                    fill -= need;
                    value
                };
                above[x] = value;
                before = value;
                corner = up;
                row[x * 4..x * 4 + 4].copy_from_slice(&join(value).to_le_bytes());
            }
            if top + y < h {
                let to = ((top + y) * w + left) * 4;
                let wide = TILE.min(w - left) * 4;
                out.get_mut(to..to + wide)?.copy_from_slice(&row[..wide]);
            }
        }
    }
    Some(out)
}

#[must_use]
pub fn pixels(held: &[u8], width: u32, height: u32) -> Option<Cow<'_, [u8]>> {
    if is_whole(held, width, height) {
        return unpack(held, width, height).map(Cow::Owned);
    }
    is_plain(held, width, height).then_some(Cow::Borrowed(held))
}

#[must_use]
pub fn is_plain(held: &[u8], width: u32, height: u32) -> bool {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .is_some_and(|bytes| bytes > 0 && bytes == held.len())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn noise(count: usize, mask: u32) -> Vec<u8> {
        let mut seed = 0x9e37_79b9u32;
        (0..count)
            .flat_map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed & mask).to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn every_picture_comes_back_byte_for_byte() {
        for (width, height) in [(1, 1), (7, 3), (8, 8), (9, 17), (64, 40), (131, 77)] {
            let count = width as usize * height as usize;
            for mask in [0, 0xff00_0000, 0x0303_0303, 0x00ff_00ff, u32::MAX] {
                let picture = noise(count, mask);
                let packed = pack(&picture, width, height).unwrap();
                assert!(packed.len() <= most_bytes(width, height).unwrap());
                assert_eq!(unpack(&packed, width, height).unwrap(), picture);
            }
        }
    }

    #[test]
    fn a_flat_picture_takes_an_index_and_one_pixel_a_tile() {
        let packed = pack(&[9u8; 64 * 64 * 4], 64, 64).unwrap();
        assert_eq!(packed.len(), (HEADER_WORDS + 64 * 3) * 4);
    }

    #[test]
    fn a_held_frame_reads_the_same_packed_or_plain() {
        let picture = noise(20 * 9, 0x0f0f_0f0f);
        let packed = pack(&picture, 20, 9).unwrap();
        assert_eq!(pixels(&packed, 20, 9).unwrap(), picture);
        assert_eq!(pixels(&picture, 20, 9).unwrap(), picture);
        assert!(pixels(&picture[4..], 20, 9).is_none());
    }

    #[test]
    fn a_damaged_frame_is_refused() {
        let good = pack(&noise(24 * 16, u32::MAX), 24, 16).unwrap();
        assert!(is_whole(&good, 24, 16));
        assert!(!is_whole(&good, 16, 24));
        assert!(!is_whole(&good[..good.len() - 4], 24, 16));
        assert!(unpack(&good[..7], 24, 16).is_none());
        let mut lost = good.clone();
        lost[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(unpack(&lost, 24, 16).is_none());
        let mut wide = good;
        wide[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(unpack(&wide, 24, 16).is_none());
        assert!(pack(&[], 0, 4).is_none());
        assert!(pack(&[0; 8], 4, 4).is_none());
    }
}
