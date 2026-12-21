use super::{DecodedFrame, PixelFormat};

fn linear_table() -> &'static [f32] {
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

#[must_use]
pub fn blend(a: &[u8], b: &[u8], t: f32) -> Vec<u8> {
    let t = t.clamp(0.0, 1.0);
    codes(a)
        .zip(codes(b))
        .flat_map(|(a, b)| {
            let v = f32::from(a) * (1.0 - t) + f32::from(b) * t;
            (v.round() as u16).to_le_bytes()
        })
        .collect()
}

#[must_use]
pub fn srgb16_of_bytes(rgba: &[u8]) -> Vec<u8> {
    rgba.iter().flat_map(|&v| [v, v]).collect()
}

#[must_use]
pub fn f32_codes_of(rgba: &[u8]) -> Vec<u8> {
    codes(rgba)
        .flat_map(|code| (f32::from(code) / 65535.0).to_le_bytes())
        .collect()
}

#[must_use]
pub fn srgb16_of_codes(bytes: &[u8]) -> Vec<u8> {
    floats(bytes).flat_map(code_of).collect()
}

#[must_use]
pub fn linear_f32_of(rgba: &[u8]) -> Vec<u8> {
    let table = linear_table();
    let mut out = Vec::with_capacity(rgba.len() * 2);
    for (n, code) in codes(rgba).enumerate() {
        let v = if n % 4 == 3 {
            f32::from(code) / 65535.0
        } else {
            table.get(usize::from(code)).copied().unwrap_or(0.0)
        };
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[must_use]
pub fn srgb16_of_linear(bytes: &[u8]) -> Vec<u8> {
    floats(bytes)
        .enumerate()
        .flat_map(|(n, v)| {
            if n % 4 == 3 || v <= 0.0031308 {
                code_of(if n % 4 == 3 { v } else { v * 12.92 })
            } else {
                code_of(1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055)
            }
        })
        .collect()
}

#[must_use]
pub fn srgb8_of(rgba: &[u8]) -> Vec<u8> {
    codes(rgba)
        .map(|code| ((u32::from(code) * 255 + 32767) / 65535) as u8)
        .collect()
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
            _ => self,
        }
    }
}
