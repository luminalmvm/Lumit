//! Turning a picture into what a model takes, and back again
//! (docs/impl/addons.md §4's tensor column, §11 test 5).
//!
//! Every model here wants the same thing in a slightly different dress: the
//! three colour channels one after another rather than interleaved, scaled to
//! 0..1, sometimes normalised, and sometimes with the frame grown to a size
//! the graph's own downsampling divides evenly.
//!
//! # Thread role and contract
//!
//! Pure arithmetic. No IO, no clocks, no threads, no interior mutability:
//! slices in, owned buffers out (14-ENGINEERING-RULES §1.1), so it is the
//! half of the crate that runs and is tested on every machine.

use crate::manifest::Normalise;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detail {
    #[default]
    Portrait,
    /// A whole person at a distance, where the finer ratio loses the limbs.
    FullBody,
}

/// Pack interleaved RGBA bytes into one `[3, height, width]` plane of f32
/// 0..1, optionally normalised. Alpha is dropped: none of these models takes
/// it.
///
/// A short slice reads as black rather than refusing, because the caller has
/// already agreed the frame's size and a shorter one is a decode fault it
/// reports for itself.
#[must_use]
pub fn pack_u8(rgba: &[u8], width: usize, height: usize, norm: Option<Normalise>) -> Vec<f32> {
    let pixels = width * height;
    let mut out = vec![0.0f32; 3 * pixels];
    for channel in 0..3 {
        let (mean, std) = scale(norm, channel);
        for pixel in 0..pixels {
            let value = rgba
                .get(pixel * 4 + channel)
                .map_or(0.0, |byte| f32::from(*byte) / 255.0);
            out[channel * pixels + pixel] = (value - mean) / std;
        }
    }
    out
}

pub(crate) fn pack_u16(rgba: &[u8], pixels: usize) -> Vec<f32> {
    let mut planes = vec![0.0; 3 * pixels];
    for (channel, plane) in planes.chunks_exact_mut(pixels.max(1)).enumerate() {
        let i = channel * 2;
        for (v, p) in plane.iter_mut().zip(rgba.chunks_exact(8)) {
            *v = f32::from(u16::from_le_bytes([p[i], p[i + 1]])) / 65535.0;
        }
    }
    planes
}

pub(crate) fn unpack_u16(planes: &[f32], pixels: usize) -> Vec<u8> {
    let mut rgba = vec![255; 8 * pixels];
    for (channel, plane) in planes.chunks_exact(pixels.max(1)).take(3).enumerate() {
        let i = channel * 2;
        for (&v, p) in plane.iter().zip(rgba.chunks_exact_mut(8)) {
            let code = (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
            p[i..i + 2].copy_from_slice(&code.to_le_bytes());
        }
    }
    rgba
}

#[must_use]
pub fn pack_f32(rgba: &[f32], width: usize, height: usize, norm: Option<Normalise>) -> Vec<f32> {
    let pixels = width * height;
    let mut out = vec![0.0f32; 3 * pixels];
    for channel in 0..3 {
        let (mean, std) = scale(norm, channel);
        for pixel in 0..pixels {
            let value = rgba.get(pixel * 4 + channel).copied().unwrap_or(0.0);
            out[channel * pixels + pixel] = (value - mean) / std;
        }
    }
    out
}

#[must_use]
pub fn unpack_u8(planes: &[f32], width: usize, height: usize, norm: Option<Normalise>) -> Vec<u8> {
    let pixels = width * height;
    let mut out = vec![255u8; 4 * pixels];
    for channel in 0..3 {
        let (mean, std) = scale(norm, channel);
        for pixel in 0..pixels {
            let value = planes
                .get(channel * pixels + pixel)
                .map_or(0.0, |v| v * std + mean);
            out[pixel * 4 + channel] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    out
}

#[must_use]
pub fn unpack_f32(
    planes: &[f32],
    width: usize,
    height: usize,
    norm: Option<Normalise>,
) -> Vec<f32> {
    let pixels = width * height;
    let mut out = vec![1.0f32; 4 * pixels];
    for channel in 0..3 {
        let (mean, std) = scale(norm, channel);
        for pixel in 0..pixels {
            out[pixel * 4 + channel] = planes
                .get(channel * pixels + pixel)
                .map_or(0.0, |v| v * std + mean);
        }
    }
    out
}

/// Grow a `[channels, height, width]` plane so both sides are a multiple of
/// `multiple`, repeating the edge pixel outward.
///
/// Repeating the edge rather than filling with black, because a black border
/// is an edge the model can see and invents motion or depth along. Returns
/// the grown plane and its new width and height; [`crop`] takes it back.
#[must_use]
pub fn pad(
    planes: &[f32],
    width: usize,
    height: usize,
    channels: usize,
    multiple: usize,
) -> (Vec<f32>, usize, usize) {
    let up = |n: usize| {
        if multiple == 0 {
            n
        } else {
            n.div_ceil(multiple) * multiple
        }
    };
    let (grown_width, grown_height) = (up(width), up(height));
    if grown_width == width && grown_height == height {
        return (planes.to_vec(), width, height);
    }

    let mut out = vec![0.0f32; channels * grown_width * grown_height];
    for channel in 0..channels {
        for y in 0..grown_height {
            let from_y = y.min(height.saturating_sub(1));
            for x in 0..grown_width {
                let from_x = x.min(width.saturating_sub(1));
                out[channel * grown_width * grown_height + y * grown_width + x] = planes
                    .get(channel * width * height + from_y * width + from_x)
                    .copied()
                    .unwrap_or(0.0);
            }
        }
    }
    (out, grown_width, grown_height)
}

#[must_use]
pub fn crop(
    planes: &[f32],
    grown_width: usize,
    grown_height: usize,
    width: usize,
    height: usize,
    channels: usize,
) -> Vec<f32> {
    let mut out = Vec::with_capacity(channels * width * height);
    for channel in 0..channels {
        for y in 0..height {
            let row = channel * grown_width * grown_height + y * grown_width;
            out.extend_from_slice(planes.get(row..row + width).unwrap_or(&[]));
        }
    }
    out
}

/// The size a frame is resized to for a model that wants `size` on its long
/// side and both sides a multiple of `multiple`.
///
/// The aspect ratio is kept to whatever the rounding allows, so a 1920 by 1080
/// frame going to 518 on the long side comes out 518 by 294 rather than
/// stretched square. A zero either way, or a model that asks for nothing, is
/// answered with at least one whole tile so nothing downstream divides by
/// nought.
#[must_use]
pub fn fit(width: usize, height: usize, size: usize, multiple: usize) -> (usize, usize) {
    let step = multiple.max(1);
    let long = width.max(height);
    let (mut out_width, mut out_height) = if long == 0 || size == 0 {
        (width, height)
    } else if width >= height {
        (size, (size * height).div_ceil(long))
    } else {
        ((size * width).div_ceil(long), size)
    };
    out_width = out_width.div_ceil(step) * step;
    out_height = out_height.div_ceil(step) * step;
    (out_width.max(step), out_height.max(step))
}

/// Resample interleaved RGBA bytes to another size, averaging the source
/// pixels each destination pixel covers.
///
/// An area average rather than a bilinear tap because this is used to shrink a
/// whole frame down to the few hundred pixels a model takes, and a bilinear
/// tap at that ratio reads one pixel in six and aliases everything it skips.
/// Magnifying, every destination pixel covers less than one source pixel and
/// the average is that pixel, which is the nearest-neighbour answer.
#[must_use]
pub fn resample_u8(
    rgba: &[u8],
    width: usize,
    height: usize,
    out_width: usize,
    out_height: usize,
) -> Vec<u8> {
    resample(rgba, Pixel::RGBA, (width, height), (out_width, out_height))
}

/// The same, for a plane of one byte a pixel: coverage rather than colour.
///
/// A frame of nothing resamples to nothing, which for coverage means none of
/// the subject is there.
#[must_use]
pub fn resample_gray(
    plane: &[u8],
    width: usize,
    height: usize,
    out_width: usize,
    out_height: usize,
) -> Vec<u8> {
    let (w, h) = (width.min(out_width), height.min(out_height));
    let small = resample(plane, Pixel::GRAY, (width, height), (w, h));
    if (w, h) == (out_width, out_height) || small.is_empty() {
        return resample(&small, Pixel::GRAY, (w, h), (out_width, out_height));
    }
    let across = w as f32 / out_width as f32;
    let down = h as f32 / out_height as f32;
    let mut out = Vec::with_capacity(out_width * out_height);
    for y in 0..out_height {
        let y = (y as f32 + 0.5) * down - 0.5;
        out.extend((0..out_width).map(|x| {
            let x = (x as f32 + 0.5) * across - 0.5;
            (sample(&small, w, h, x, y) + 0.5) as u8
        }));
    }
    out
}

/// Bilinear read of a plane, clamped at its edges.
pub(crate) fn sample<T: Copy + Into<f32>>(
    plane: &[T],
    width: usize,
    height: usize,
    x: f32,
    y: f32,
) -> f32 {
    let x = x.clamp(0.0, (width.saturating_sub(1)) as f32);
    let y = y.clamp(0.0, (height.saturating_sub(1)) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(width.saturating_sub(1));
    let y1 = (y0 + 1).min(height.saturating_sub(1));
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let at = |xi: usize, yi: usize| plane.get(yi * width + xi).map_or(0.0, |v| (*v).into());
    let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
    let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
    top + (bottom - top) * ty
}

struct Pixel {
    stride: usize,
    channels: usize,
    fill: u8,
}

impl Pixel {
    const RGBA: Pixel = Pixel {
        stride: 4,
        channels: 3,
        fill: 255,
    };
    const GRAY: Pixel = Pixel {
        stride: 1,
        channels: 1,
        fill: 0,
    };
}

fn resample(src: &[u8], pixel: Pixel, from: (usize, usize), to: (usize, usize)) -> Vec<u8> {
    let Pixel {
        stride,
        channels,
        fill,
    } = pixel;
    let ((width, height), (out_width, out_height)) = (from, to);
    let mut out = vec![fill; stride * out_width * out_height];
    if width == 0 || height == 0 || out_width == 0 || out_height == 0 {
        return out;
    }
    for y in 0..out_height {
        let y0 = y * height / out_height;
        let y1 = (((y + 1) * height).div_ceil(out_height))
            .max(y0 + 1)
            .min(height);
        for x in 0..out_width {
            let x0 = x * width / out_width;
            let x1 = (((x + 1) * width).div_ceil(out_width))
                .max(x0 + 1)
                .min(width);
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for row in y0..y1 {
                for column in x0..x1 {
                    let at = stride * (row * width + column);
                    for (channel, total) in sum.iter_mut().take(channels).enumerate() {
                        *total += u32::from(src.get(at + channel).copied().unwrap_or(0));
                    }
                    count += 1;
                }
            }
            let at = stride * (y * out_width + x);
            for (channel, total) in sum.iter().take(channels).enumerate() {
                if let Some(slot) = out.get_mut(at + channel) {
                    *slot = (total / count.max(1)) as u8;
                }
            }
        }
    }
    out
}

/// How far Robust Video Matting downsamples internally for a frame this size
/// (docs/impl/addons.md §4, the model's own table).
///
/// Keyed on the longer side, so a portrait frame and a landscape one of the
/// same footage get the same answer.
#[must_use]
pub fn downsample_ratio(width: usize, height: usize, detail: Detail) -> f32 {
    match (width.max(height), detail) {
        (0..=512, _) => 1.0,
        (513..=1280, Detail::Portrait) => 0.375,
        (513..=1280, Detail::FullBody) => 0.6,
        (1281..=1920, Detail::Portrait) => 0.25,
        (1281..=1920, Detail::FullBody) => 0.4,
        (_, Detail::Portrait) => 0.125,
        (_, Detail::FullBody) => 0.2,
    }
}

fn scale(norm: Option<Normalise>, channel: usize) -> (f32, f32) {
    norm.map_or((0.0, 1.0), |norm| {
        (
            norm.mean.get(channel).copied().unwrap_or(0.0),
            norm.std.get(channel).copied().unwrap_or(1.0),
        )
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn frame(width: usize, height: usize) -> Vec<u8> {
        (0..width * height)
            .flat_map(|pixel| {
                let base = (pixel * 7) as u8;
                [base, base.wrapping_add(29), base.wrapping_add(113), 255]
            })
            .collect()
    }

    #[test]
    fn integer_packing_round_trips() {
        let (width, height) = (5, 3);
        let rgba = frame(width, height);
        let planes = pack_u8(&rgba, width, height, None);
        assert_eq!(planes.len(), 3 * width * height);
        assert!((planes[0] - f32::from(rgba[0]) / 255.0).abs() < 1e-6);
        assert!(
            (planes[width * height] - f32::from(rgba[1]) / 255.0).abs() < 1e-6,
            "green starts one plane in"
        );
        assert_eq!(unpack_u8(&planes, width, height, None), rgba);

        let wide: Vec<_> = rgba
            .iter()
            .flat_map(|&v| [v.saturating_add(1), v])
            .collect();
        let planes = pack_u16(&wide, width * height);
        assert_eq!(unpack_u16(&planes, width * height), wide);
    }

    #[test]
    fn padding_to_a_multiple_crops_back_exactly() {
        for multiple in [32usize, 14] {
            let (width, height) = (37, 21);
            let planes: Vec<f32> = (0..3 * width * height).map(|n| n as f32).collect();
            let (grown, grown_width, grown_height) = pad(&planes, width, height, 3, multiple);
            assert_eq!(grown_width % multiple, 0);
            assert_eq!(grown_height % multiple, 0);
            assert!(grown_width >= width && grown_height >= height);
            assert_eq!(grown.len(), 3 * grown_width * grown_height);
            assert_eq!(
                crop(&grown, grown_width, grown_height, width, height, 3),
                planes
            );
        }
    }

    #[test]
    fn the_fit_lands_on_the_long_side_and_the_tile() {
        for (width, height) in [(1920usize, 1080usize), (1080, 1920), (640, 640), (37, 21)] {
            let (out_width, out_height) = fit(width, height, 518, 14);
            assert_eq!(out_width % 14, 0, "{width}x{height} width off the tile");
            assert_eq!(out_height % 14, 0, "{width}x{height} height off the tile");
            assert_eq!(out_width.max(out_height), 518, "{width}x{height} long side");
            let wanted = 518.0 * (width.min(height) as f64) / (width.max(height) as f64);
            assert!(
                (out_width.min(out_height) as f64 - wanted).abs() <= 14.0,
                "{width}x{height} came out {out_width}x{out_height}"
            );
        }
        assert_eq!(fit(0, 0, 518, 14), (14, 14), "nothing still fills one tile");
    }

    #[test]
    fn the_resample_averages_down_and_holds_the_edge() {
        let (width, height) = (8usize, 8usize);
        let flat: Vec<u8> = (0..width * height)
            .flat_map(|_| [40u8, 90, 200, 255])
            .collect();
        let small = resample_u8(&flat, width, height, 2, 2);
        assert_eq!(small.len(), 4 * 2 * 2);
        assert!(
            small.chunks_exact(4).all(|p| p[..3] == [40, 90, 200]),
            "one colour shrinks to itself: {small:?}"
        );

        let split: Vec<u8> = (0..width * height)
            .flat_map(|pixel| {
                let v = if pixel % width < width / 2 { 0u8 } else { 255 };
                [v, v, v, 255]
            })
            .collect();
        let halves = resample_u8(&split, width, height, 2, 1);
        assert_eq!(halves[0], 0, "the left half is still black");
        assert_eq!(halves[4], 255, "and the right half still white");

        let big = resample_u8(&split, width, height, 16, 16);
        assert_eq!(big.len(), 4 * 16 * 16);
        assert_eq!(big[0], 0);
        assert_eq!(big[4 * 15], 255);
        assert!(
            big.chunks_exact(4).all(|p| p[0] == 0 || p[0] == 255),
            "a magnification invents no in-between value"
        );
    }

    #[test]
    fn coverage_grown_to_a_large_frame_has_no_steps() {
        let (side, out_width, out_height) = (64usize, 256usize, 40usize);
        let ramp: Vec<u8> = (0..side * side).map(|i| (i % side * 4) as u8).collect();
        let grown = resample_gray(&ramp, side, side, out_width, out_height);
        assert_eq!(grown.len(), out_width * out_height);
        for row in grown.chunks_exact(out_width) {
            assert_eq!((row[0], row[out_width - 1]), (0, 252));
            assert!(row.windows(2).all(|p| matches!(p[1] - p[0], 0..=1)));
        }
        assert_eq!(resample_gray(&ramp, side, side, side, side), ramp);
    }
}
