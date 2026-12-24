use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use glam::{Mat3, Vec3};
use lumit_gpu::yuv_pack::{plane_rows, YuvWeights};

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

pub(super) fn offer(frame: &[u8], size: (u32, u32), planes: Option<YuvWeights>) {
    if ASKED.swap(false, Ordering::Relaxed) {
        let made = match planes {
            Some(weights) => from_planes(frame, size, &weights),
            None => from_rgba(frame, size),
        };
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

fn from_planes(frame: &[u8], (w, h): (u32, u32), weights: &YuvWeights) -> Option<Still> {
    let row = |of: [i32; 3]| Vec3::from(of.map(|n| n as f32 / 32768.0));
    let back = Mat3::from_cols(row(weights.luma), row(weights.blue), row(weights.red))
        .transpose()
        .inverse();
    let (wide, half) = plane_rows(w);
    let blue = wide * h as usize;
    let red = blue + half * (h as usize / 2);
    shrink((w, h), |x, y| {
        let small = y / 2 * half + x / 2;
        let from = |at: usize| frame.get(at).map(|n| f32::from(*n));
        let yuv = Vec3::new(
            from(y * wide + x)? - 16.0,
            from(blue + small)? - 128.0,
            from(red + small)? - 128.0,
        );
        let rgb = back * yuv;
        Some(rgb.to_array().map(|n| n.round().clamp(0.0, 255.0) as u32))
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

    #[test]
    fn a_still_made_from_planes_has_the_colours_the_file_was_given() {
        let weights = YuvWeights {
            luma: [5983, 20127, 2032],
            blue: [-3298, -11094, 14392],
            red: [14392, -13073, -1320],
        };
        let (w, h) = (642u32, 362u32);
        let (wide, half) = plane_rows(w);
        let sides = [[200, 40, 90], [12, 180, 250]];
        let part = |row: [i32; 3], rgb: [i32; 3], zero: i32| {
            let sum: i32 = row.iter().zip(rgb).map(|(a, b)| a * b).sum();
            (((sum + 16384) >> 15) + zero) as u8
        };
        let plane = |row, zero, (across, down, middle): (usize, u32, usize)| -> Vec<u8> {
            (0..down)
                .flat_map(|_| (0..across).map(|x| part(row, sides[usize::from(x >= middle)], zero)))
                .collect()
        };
        let mut frame = plane(weights.luma, 16, (wide, h, 321));
        frame.extend(plane(weights.blue, 128, (half, h / 2, 160)));
        frame.extend(plane(weights.red, 128, (half, h / 2, 160)));
        let still = from_planes(&frame, (w, h), &weights).unwrap();
        assert_eq!((still.width, still.height), (480, 270));
        let last = still.rgb.len() - 3;
        for (at, rgb) in [(0, sides[0]), (last, sides[1])] {
            for (n, wanted) in rgb.into_iter().enumerate() {
                let got = i32::from(still.rgb[at + n]);
                assert!((got - wanted).abs() <= 2, "{at} {n}: {got} {wanted}");
            }
        }
        assert_eq!(from_planes(&frame[..100], (w, h), &weights), None);
    }
}
