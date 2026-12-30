use super::{DecodedFrame, PixelFormat};

pub(crate) fn linear_table() -> &'static [f32] {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=u16::MAX)
            .map(|code| {
                let v = f32::from(code) / 65535.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            })
            .collect()
    })
}

fn codes(rgba: &[u8]) -> impl Iterator<Item = u16> + '_ {
    rgba.chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn floats(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn code_of(v: f32) -> [u8; 2] {
    ((v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16).to_le_bytes()
}

#[cfg(not(target_arch = "wasm32"))]
const PART: usize = 1 << 18;

fn each(
    bytes: &[u8],
    (from, to): (usize, usize),
    work: impl Fn(&[u8], &mut [u8]) + Sync,
) -> Vec<u8> {
    let count = bytes.len() / from;
    let mut out = vec![0; count * to];
    #[cfg(not(target_arch = "wasm32"))]
    if count > PART {
        use rayon::prelude::*;
        out.par_chunks_mut(PART * to)
            .zip(bytes.par_chunks(PART * from))
            .for_each(|(out, bytes)| work(bytes, out));
        return out;
    }
    work(bytes, &mut out);
    out
}

fn put<const N: usize>(out: &mut [u8], values: impl Iterator<Item = [u8; N]>) {
    for (to, value) in out.chunks_exact_mut(N).zip(values) {
        to.copy_from_slice(&value);
    }
}

#[must_use]
pub fn srgb16_of_bytes(rgba: &[u8]) -> Vec<u8> {
    each(rgba, (1, 2), |from, to| {
        put(to, from.iter().map(|&v| [v, v]))
    })
}

#[must_use]
pub fn f32_codes_of(rgba: &[u8]) -> Vec<u8> {
    each(rgba, (2, 4), |from, to| {
        put(
            to,
            codes(from).map(|code| (f32::from(code) / 65535.0).to_le_bytes()),
        );
    })
}

#[must_use]
pub fn srgb16_of_codes(bytes: &[u8]) -> Vec<u8> {
    each(bytes, (4, 2), |from, to| put(to, floats(from).map(code_of)))
}

#[must_use]
pub fn linear_f32_of(rgba: &[u8]) -> Vec<u8> {
    let table = linear_table();
    each(rgba, (2, 4), |from, to| {
        let values = codes(from).enumerate().map(|(n, code)| {
            let v = if n % 4 == 3 {
                f32::from(code) / 65535.0
            } else {
                table.get(usize::from(code)).copied().unwrap_or(0.0)
            };
            v.to_le_bytes()
        });
        put(to, values);
    })
}

pub(crate) fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else if v.is_nan() {
        0.0
    } else {
        65504.0f32.copysign(v)
    }
}

pub(crate) fn encoded(v: f32) -> f32 {
    if v <= 0.0031308 {
        v.max(0.0) * 12.92
    } else {
        1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055
    }
}

#[must_use]
pub fn srgb16_of_linear(bytes: &[u8]) -> Vec<u8> {
    each(bytes, (4, 2), |from, to| {
        let values = floats(from)
            .enumerate()
            .map(|(n, v)| code_of(if n % 4 == 3 { v } else { encoded(v) }));
        put(to, values);
    })
}

#[must_use]
pub fn srgb8_of(rgba: &[u8]) -> Vec<u8> {
    each(rgba, (2, 1), |from, to| {
        for (to, code) in to.iter_mut().zip(codes(from)) {
            *to = ((u32::from(code) * 255 + 32767) / 65535) as u8;
        }
    })
}

pub fn dissolve(
    top: &mut [u8],
    format: PixelFormat,
    under: &[u8],
    under_format: PixelFormat,
    gain: f64,
) {
    let linear = |src: &[u8], format| match format {
        PixelFormat::Srgb8 => linear_f32_of(&srgb16_of_bytes(src)),
        PixelFormat::Srgb16 => linear_f32_of(src),
        PixelFormat::LinearF32 => src.to_vec(),
    };
    let mut below = under.chunks(4096 * under_format.bytes_per_px());
    for dst in top.chunks_mut(4096 * format.bytes_per_px()) {
        let mut a = linear(dst, format);
        let b = linear(below.next().unwrap_or_default(), under_format);
        lumit_core::pixels::dissolve_f32(&mut a, Some(&b), gain);
        let mixed = match format {
            PixelFormat::Srgb8 => srgb8_of(&srgb16_of_linear(&a)),
            PixelFormat::Srgb16 => srgb16_of_linear(&a),
            PixelFormat::LinearF32 => a,
        };
        if mixed.len() == dst.len() {
            dst.copy_from_slice(&mixed);
        }
    }
}

pub fn fade(rgba: &mut [u8], gain: f64) {
    let gain = gain.clamp(0.0, 1.0);
    for p in rgba.chunks_exact_mut(8) {
        let alpha = f64::from(u16::from_le_bytes([p[6], p[7]])) * gain;
        p[6..8].copy_from_slice(&(alpha.round() as u16).to_le_bytes());
    }
}

impl DecodedFrame {
    #[must_use]
    pub fn narrowed(self) -> Self {
        match self.format {
            PixelFormat::Srgb16 => Self {
                rgba: srgb8_of(&self.rgba),
                format: PixelFormat::Srgb8,
                ..self
            },
            PixelFormat::LinearF32 => Self {
                rgba: srgb8_of(&srgb16_of_linear(&self.rgba)),
                format: PixelFormat::Srgb8,
                ..self
            },
            PixelFormat::Srgb8 => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Case<'a> = (&'a [u8], usize, fn(&[u8]) -> Vec<u8>);

    #[test]
    fn a_float_picture_narrows_to_eight_bits() {
        let floats = [0.215_861, 1.0, 4.0, 0.5].map(f32::to_le_bytes).concat();
        let frame = DecodedFrame {
            width: 1,
            height: 1,
            rgba: floats,
            format: PixelFormat::LinearF32,
        };
        let narrow = frame.narrowed();
        assert_eq!(narrow.rgba, [128, 255, 255, 128]);
        assert_eq!(narrow.format, PixelFormat::Srgb8);
    }

    #[test]
    fn a_big_picture_comes_out_as_its_parts_do() {
        let codes: Vec<u8> = (0..700_000u32)
            .flat_map(|n| (n.wrapping_mul(40_503) as u16).to_le_bytes())
            .collect();
        let floats = linear_f32_of(&codes);
        let whole: [Case; 6] = [
            (&codes, 8, srgb8_of),
            (&codes, 8, linear_f32_of),
            (&codes, 8, f32_codes_of),
            (&codes, 4, srgb16_of_bytes),
            (&floats, 16, srgb16_of_codes),
            (&floats, 16, srgb16_of_linear),
        ];
        for (n, (bytes, pixel, convert)) in whole.into_iter().enumerate() {
            let parts: Vec<u8> = bytes.chunks(pixel * 1000).flat_map(convert).collect();
            assert!(parts == convert(bytes), "{n}");
        }
        for code in 0..=u16::MAX {
            let near = (f64::from(code) / 257.0).round() as u8;
            assert_eq!(srgb8_of(&code.to_le_bytes()), [near]);
        }
    }
}
