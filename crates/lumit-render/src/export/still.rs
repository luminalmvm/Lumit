use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const LONG_EDGE: u32 = 480;
const SAMPLES: u32 = 3;

static ASKED: AtomicBool = AtomicBool::new(false);
static MADE: Mutex<Option<Still>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub fn next() -> Option<Still> {
    let made = MADE.lock().unwrap_or_else(|p| p.into_inner()).take();
    ASKED.store(true, Ordering::Relaxed);
    made
}

pub(super) fn clear() {
    MADE.lock().unwrap_or_else(|p| p.into_inner()).take();
}

pub(super) fn wanted() -> bool {
    ASKED.load(Ordering::Relaxed)
}

pub(super) fn offer(frame: &[u8], size: (u32, u32)) {
    if ASKED.swap(false, Ordering::Relaxed) {
        let made = from_rgba(frame, size);
        *MADE.lock().unwrap_or_else(|p| p.into_inner()) = made;
    }
}

fn from_rgba(frame: &[u8], (w, h): (u32, u32)) -> Option<Still> {
    let pixels = (w as usize).checked_mul(h as usize)?;
    let bytes = frame.len().checked_div(pixels.checked_mul(4)?)?;
    let channel = |at: usize| -> Option<u32> {
        let at = at * bytes;
        Some(match bytes {
            1 => u32::from(*frame.get(at)?),
            2 => u32::from(*frame.get(at + 1)?),
            4 => {
                let raw = frame.get(at..at + 4)?.try_into().ok()?;
                let light = f32::from_le_bytes(raw).clamp(0.0, 1.0);
                u32::from(lumit_core::pixels::srgb_encode(light))
            }
            _ => return None,
        })
    };
    shrink((w, h), |x, y| {
        let at = (y * w as usize + x) * 4;
        Some([channel(at)?, channel(at + 1)?, channel(at + 2)?])
    })
}

fn shrink((w, h): (u32, u32), pixel: impl Fn(usize, usize) -> Option<[u32; 3]>) -> Option<Still> {
    let long = w.max(h);
    let fit = |edge: u32| {
        let scaled = u64::from(edge) * u64::from(LONG_EDGE.min(long)) / u64::from(long.max(1));
        (scaled as u32).max(1)
    };
    let (width, height) = (fit(w), fit(h));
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
                    let here = pixel(of(x, sx, width, w), of(y, sy, height, h))?;
                    for (total, n) in sum.iter_mut().zip(here) {
                        *total += n;
                    }
                }
            }
            rgb.extend(sum.map(|total| (total / (SAMPLES * SAMPLES)) as u8));
        }
    }
    Some(Still { width, height, rgb })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
            let still = from_rgba(&frame, (1920, 1080)).unwrap();
            assert_eq!((still.width, still.height), (480, 270));
            assert_eq!(still.rgb.len(), 480 * 270 * 3);
            assert_eq!(&still.rgb[..3], &[left; 3]);
            assert_eq!(&still.rgb[479 * 3..480 * 3], &[right; 3]);
        }
        let small = from_rgba(&[9; 2 * 3 * 4], (2, 3)).unwrap();
        assert_eq!((small.width, small.height), (2, 3));
        assert_eq!(from_rgba(&[9; 7], (2, 3)), None);
        assert_eq!(from_rgba(&[], (0, 0)), None);
    }
}
