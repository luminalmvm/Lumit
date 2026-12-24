//! A small picture of the frame an export has just written, for a phone that
//! follows it. Made only when asked for, so an export nobody follows does
//! nothing for it. One for the process, as one export runs at a time in it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The picture's longer side, in pixels.
const LONG_EDGE: u32 = 480;
/// How many pixels across and down are averaged into one of the picture's.
const SAMPLES: u32 = 3;

static ASKED: AtomicBool = AtomicBool::new(false);
static MADE: Mutex<Option<Still>> = Mutex::new(None);

/// Eight-bit RGB, for a screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The picture made since this was last asked, and ask for the next.
pub fn next() -> Option<Still> {
    let made = MADE.lock().unwrap_or_else(|p| p.into_inner()).take();
    ASKED.store(true, Ordering::Relaxed);
    made
}

/// Forget the last export's, as another begins.
pub(super) fn clear() {
    MADE.lock().unwrap_or_else(|p| p.into_inner()).take();
}

/// Make the picture of a frame as it was written, if one was asked for.
pub(super) fn offer(frame: &[u8], size: (u32, u32)) {
    if ASKED.swap(false, Ordering::Relaxed) {
        let made = shrink(frame, size);
        *MADE.lock().unwrap_or_else(|p| p.into_inner()) = made;
    }
}

/// `frame` is RGBA at one, two or four bytes a channel, the last being linear
/// light. `None` for a frame that isn't its size.
fn shrink(frame: &[u8], (w, h): (u32, u32)) -> Option<Still> {
    let pixels = (w as usize).checked_mul(h as usize)?;
    let bytes = frame.len().checked_div(pixels.checked_mul(4)?)?;
    let long = w.max(h);
    let fit = |edge: u32| {
        let scaled = u64::from(edge) * u64::from(LONG_EDGE.min(long)) / u64::from(long.max(1));
        (scaled as u32).max(1)
    };
    let (width, height) = (fit(w), fit(h));
    let channel = |at: usize| -> Option<u32> {
        let at = at * bytes;
        Some(match bytes {
            1 => u32::from(*frame.get(at)?),
            // The high byte of a little-endian pair.
            2 => u32::from(*frame.get(at + 1)?),
            4 => {
                let raw = frame.get(at..at + 4)?.try_into().ok()?;
                let light = f32::from_le_bytes(raw).clamp(0.0, 1.0);
                u32::from(lumit_core::pixels::srgb_encode(light))
            }
            _ => return None,
        })
    };
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 3];
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let of = |n: u32, s: u32, out: u32, whole: u32| {
                        (u64::from(n * SAMPLES + s) * u64::from(whole) / u64::from(out * SAMPLES))
                            as usize
                    };
                    let at = (of(y, sy, height, h) * w as usize + of(x, sx, width, w)) * 4;
                    for (n, total) in sum.iter_mut().enumerate() {
                        *total += channel(at + n)?;
                    }
                }
            }
            rgb.extend(sum.map(|total| (total / (SAMPLES * SAMPLES)) as u8));
        }
    }
    Some(Still { width, height, rgb })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left half one colour, right half another, at `bytes` a channel.
    fn halves(w: u32, h: u32, channel: impl Fn(bool) -> Vec<u8>) -> Vec<u8> {
        (0..h)
            .flat_map(|_| (0..w).map(move |x| x < w / 2))
            .flat_map(|left| channel(left).repeat(4))
            .collect()
    }

    #[test]
    fn a_still_is_the_frame_made_small_at_every_depth() {
        let eight = halves(1920, 1080, |left| vec![if left { 200 } else { 10 }]);
        let sixteen = halves(1920, 1080, |left| {
            (if left { 200u16 << 8 } else { 10 << 8 })
                .to_le_bytes()
                .to_vec()
        });
        let float = halves(1920, 1080, |left| {
            (if left { 1.0f32 } else { 0.0 }).to_le_bytes().to_vec()
        });
        for (frame, left, right) in [(eight, 200, 10), (sixteen, 200, 10), (float, 255, 0)] {
            let still = shrink(&frame, (1920, 1080)).unwrap();
            assert_eq!((still.width, still.height), (480, 270));
            assert_eq!(still.rgb.len(), 480 * 270 * 3);
            assert_eq!(&still.rgb[..3], &[left; 3]);
            assert_eq!(&still.rgb[479 * 3..480 * 3], &[right; 3]);
        }
        // Never made larger, and a frame that isn't its size makes none.
        let small = shrink(&[9; 2 * 3 * 4], (2, 3)).unwrap();
        assert_eq!((small.width, small.height), (2, 3));
        assert_eq!(shrink(&[9; 7], (2, 3)), None);
        assert_eq!(shrink(&[], (0, 0)), None);
    }
}
