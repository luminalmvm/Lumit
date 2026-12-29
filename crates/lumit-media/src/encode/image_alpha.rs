use super::{ffi, ImageFormat, MediaError};
use rsmpeg::avcodec::AVPacket;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const EXR: &[u8] = b"\x76\x2f\x31\x01";
const TIFF: &[u8] = b"II*\0";
const PNG_KEY: &[u8] = b"tEXtlumit_alpha\0";
const EXR_KEY: &[u8] = b"lumit_alpha\0string\0";
const TIFF_KEY: &[u8] = b"lumit_alpha=";
const INVALID: io::ErrorKind = io::ErrorKind::InvalidData;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImageAlpha {
    Straight,
    Premultiplied,
}

impl ImageAlpha {
    const ALL: [Self; 2] = [Self::Straight, Self::Premultiplied];
    pub const TAG: &'static str = "lumit_alpha";

    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Self::Straight => "lumit-v1-straight",
            Self::Premultiplied => "lumit-v1-premultiplied",
        }
    }

    #[must_use]
    pub fn xmp(self) -> String {
        let mode = match self {
            Self::Straight => "straight",
            Self::Premultiplied => "pre-multiplied",
        };
        [
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>",
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Lumit 1\">",
            "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">",
            "<rdf:Description rdf:about=\"\" xmlns:xmpDM=",
            "\"http://ns.adobe.com/xmp/1.0/DynamicMedia/\" xmpDM:videoAlphaMode=\"",
            mode,
            "\"/></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>",
        ]
        .concat()
    }

    pub(crate) fn of_movie(tag: Option<&str>, xmp: Option<&str>) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| tag == Some(mode.tag()) || xmp == Some(mode.xmp().as_str()))
    }

    fn value(self) -> &'static [u8] {
        self.tag().as_bytes()
    }

    fn extra(self) -> u8 {
        if self == Self::Straight {
            2
        } else {
            1
        }
    }

    fn parse(value: &[u8]) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.value() == value)
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn crc(bytes: &[u8]) -> [u8; 4] {
    let mut c = u32::MAX;
    for &byte in bytes {
        c ^= u32::from(byte);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(c & 1));
        }
    }
    (!c).to_be_bytes()
}

pub fn read(path: &Path) -> Option<ImageAlpha> {
    let mut f = File::open(path).ok()?;
    let mut head = [0; 96];
    f.read_exact(&mut head).ok()?;
    if head.starts_with(PNG) && head[12..16] == *b"IHDR" {
        let n = usize::try_from(u32::from_be_bytes(head[33..37].try_into().ok()?)).ok()?;
        let chunk = head[37..].get(..n.checked_add(4)?)?;
        let mode = ImageAlpha::parse(chunk.strip_prefix(PNG_KEY)?)?;
        return (head[37 + chunk.len()..].starts_with(&crc(chunk))).then_some(mode);
    }
    if head.starts_with(EXR) {
        let attr = head[8..].strip_prefix(EXR_KEY)?;
        return ImageAlpha::parse(attr[4..].get(..word(attr) as usize)?);
    }
    if !head.starts_with(TIFF) {
        return None;
    }
    f.seek(SeekFrom::Start(word(&head[4..]).into())).ok()?;
    let mut count = [0; 2];
    f.read_exact(&mut count).ok()?;
    let mut dir = [0; 64 * 12];
    let entries = dir.get_mut(..usize::from(u16::from_le_bytes(count)) * 12)?;
    f.read_exact(entries).ok()?;
    let desc = entries
        .chunks_exact(12)
        .find(|e| e.starts_with(b"\x0e\x01\x02\0"))?;
    let text = head.get_mut(..word(&desc[4..]) as usize)?;
    f.seek(SeekFrom::Start(word(&desc[8..]).into())).ok()?;
    f.read_exact(text).ok()?;
    let mode = ImageAlpha::parse(text.strip_prefix(TIFF_KEY)?.strip_suffix(&[0])?)?;
    let samples = entries
        .chunks_exact(12)
        .find(|e| e.starts_with(b"\x52\x01"))?;
    (samples[2..10] == [3, 0, 1, 0, 0, 0, mode.extra(), 0]).then_some(mode)
}

type Parts<'a> = (&'a [u8], Vec<u8>, &'a [u8]);

pub(super) fn tagged(
    packet: &AVPacket,
    format: ImageFormat,
    mode: ImageAlpha,
) -> Result<AVPacket, MediaError> {
    if packet.data.is_null() || packet.size <= 0 {
        return Err(io::Error::from(INVALID).into());
    }
    // SAFETY: the encoder's packet holds `size` readable bytes for as long as it is borrowed.
    #[allow(unsafe_code)]
    let data = unsafe { std::slice::from_raw_parts(packet.data, packet.size as usize) };
    let (before, new, after) = spliced(format, mode, data)?;
    let image = [before, &new, after].concat();
    let size = i32::try_from(image.len()).map_err(|_| io::Error::from(INVALID))?;
    let mut out = AVPacket::new();
    // SAFETY: libav allocates `size` writable bytes, the length of `image`, and both packets are ours.
    #[allow(unsafe_code)]
    unsafe {
        let p = out.as_mut_ptr();
        if ffi::av_new_packet(p, size) < 0 || ffi::av_packet_copy_props(p, packet.as_ptr()) < 0 {
            return Err(io::Error::from(io::ErrorKind::OutOfMemory).into());
        }
        std::ptr::copy_nonoverlapping(image.as_ptr(), (*p).data, image.len());
    }
    Ok(out)
}

fn spliced(format: ImageFormat, mode: ImageAlpha, data: &[u8]) -> io::Result<Parts<'_>> {
    let mut buf = Vec::new();
    let value = mode.value();
    match format {
        ImageFormat::Png if data.starts_with(PNG) && data.len() >= 33 => {
            buf.extend_from_slice(&((PNG_KEY.len() - 4 + value.len()) as u32).to_be_bytes());
            buf.extend_from_slice(PNG_KEY);
            buf.extend_from_slice(value);
            buf.extend_from_slice(&crc(&buf[4..]));
            Ok((&data[..33], buf, &data[33..]))
        }
        ImageFormat::Tiff if data.starts_with(TIFF) && data.len() >= 8 => {
            let pos = word(&data[4..]) as usize;
            let dir = data.get(pos..).filter(|s| s.len() >= 6).ok_or(INVALID)?;
            let count = u16::from_le_bytes([dir[0], dir[1]]);
            if count > 64 || dir.len() != 6 + 12 * usize::from(count) {
                return Err(INVALID.into());
            }
            buf.extend_from_slice(&(count + 1).to_le_bytes());
            let mut inserted = false;
            let mut extra = false;
            for e in dir[2..].chunks_exact(12) {
                let tag = u16::from_le_bytes([e[0], e[1]]);
                if tag > 270 && !inserted {
                    buf.extend_from_slice(b"\x0e\x01\x02\0");
                    buf.extend_from_slice(
                        &((TIFF_KEY.len() + value.len() + 1) as u32).to_le_bytes(),
                    );
                    buf.extend_from_slice(&((data.len() + 12) as u32).to_le_bytes());
                    inserted = true;
                }
                buf.extend_from_slice(e);
                if tag == 338 {
                    let offset = buf.len() - 4;
                    buf[offset] = mode.extra();
                    extra = true;
                }
            }
            if !inserted || !extra {
                return Err(INVALID.into());
            }
            buf.extend_from_slice(&[0; 4]);
            buf.extend_from_slice(TIFF_KEY);
            buf.extend_from_slice(value);
            buf.push(0);
            Ok((&data[..pos], buf, &[]))
        }
        ImageFormat::Exr if data.starts_with(EXR) && data.len() >= 8 => {
            let mut rest = &data[8..];
            while rest.first() != Some(&0) {
                for _ in 0..2 {
                    let end = rest.iter().position(|&b| b == 0).ok_or(INVALID)?;
                    rest = &rest[end + 1..];
                }
                let n = word(rest.get(..4).ok_or(INVALID)?) as usize;
                rest = rest[4..].get(n..).ok_or(INVALID)?;
            }
            let table = data.len() - rest.len() + 1;
            let first = u64::from_le_bytes(
                rest[1..]
                    .get(..8)
                    .ok_or(INVALID)?
                    .try_into()
                    .map_err(|_| INVALID)?,
            );
            let first = usize::try_from(first).map_err(|_| INVALID)?;
            let offsets = data.get(table..first).ok_or(INVALID)?;
            if !offsets.len().is_multiple_of(8) || offsets.len() > 8 * 65536 {
                return Err(INVALID.into());
            }
            buf.extend_from_slice(EXR_KEY);
            buf.extend_from_slice(&(value.len() as u32).to_le_bytes());
            buf.extend_from_slice(value);
            let shift = buf.len() as u64;
            buf.extend_from_slice(&data[8..table]);
            for bytes in offsets.chunks_exact(8) {
                let off = u64::from_le_bytes(bytes.try_into().map_err(|_| INVALID)?);
                buf.extend_from_slice(&off.checked_add(shift).ok_or(INVALID)?.to_le_bytes());
            }
            Ok((&data[..8], buf, &data[first..]))
        }
        _ => Err(INVALID.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::encode::{sequence_frame_path, BitDepth, ColourTags, ImageSequenceEncoder};

    #[test]
    fn embedded_alpha_round_trips_at_high_depth() {
        let dir = tempfile::tempdir().unwrap();
        for (name, format, depth) in [
            ("still.png", ImageFormat::Png, BitDepth::Sixteen),
            ("still.tiff", ImageFormat::Tiff, BitDepth::Sixteen),
            ("still.exr", ImageFormat::Exr, BitDepth::Float),
            ("half.exr", ImageFormat::Exr, BitDepth::Half),
        ] {
            let path = dir.path().join(name);
            let frame = if format == ImageFormat::Exr {
                [4.0f32, 0.25, 0.125, 0.5]
                    .into_iter()
                    .flat_map(f32::to_le_bytes)
                    .collect::<Vec<_>>()
                    .repeat(16 * 37)
            } else {
                [128u16, 256, 512, 1024]
                    .into_iter()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
                    .repeat(16 * 37)
            };
            for mode in [ImageAlpha::Straight, ImageAlpha::Premultiplied] {
                let mut enc = ImageSequenceEncoder::open(
                    &path,
                    format,
                    16,
                    37,
                    30,
                    1,
                    depth,
                    ColourTags::Srgb,
                )
                .unwrap()
                .with_alpha(format, mode);
                enc.write_rgba(&frame).unwrap();
                enc.finish().unwrap();
                let file = sequence_frame_path(&path, 1);
                assert_eq!(read(&file), Some(mode));
                let video = crate::probe::probe(&file).unwrap().video.unwrap();
                assert_eq!((video.width, video.height), (16, 37));
                if format == ImageFormat::Exr {
                    let decoded = crate::exr::read_channels(
                        &file,
                        &["R", "G", "B", "A"].map(|s| Some(s.into())),
                    )
                    .unwrap();
                    assert_eq!(decoded.rgba.as_slice(), frame.as_slice());
                } else {
                    let index = crate::index::build_frame_index(&file).unwrap();
                    let mut decoder =
                        crate::decode::VideoDecoder::open_with(&file, index, false).unwrap();
                    let decoded = decoder.frame_rgba(0, None).unwrap();
                    assert_eq!(decoded.rgba.as_slice(), frame.as_slice());
                }
                let mut damaged = std::fs::read(&file).unwrap();
                let start = damaged
                    .windows(mode.value().len())
                    .position(|v| v == mode.value())
                    .unwrap();
                damaged[start] = 0;
                std::fs::write(&file, damaged).unwrap();
                assert_eq!(read(&file), None);
            }
        }
    }

    #[test]
    fn a_tag_that_does_not_add_up_is_left_unread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("made.up");
        let tag = ImageAlpha::Premultiplied.value();
        let says = |head: &[u8]| {
            let mut bytes = head.to_vec();
            bytes.resize(head.len().max(160), 0);
            std::fs::write(&path, bytes).unwrap();
            read(&path)
        };
        let png = |length: u32, sum: [u8; 4]| {
            let ihdr = [PNG, &b"\0\0\0\x0dIHDR"[..], &[0; 17][..]].concat();
            [&ihdr[..], &length.to_be_bytes()[..], PNG_KEY, tag, &sum[..]].concat()
        };
        let right = (PNG_KEY.len() - 4 + tag.len()) as u32;
        let sum = crc(&[PNG_KEY, tag].concat());
        assert_eq!(says(&png(right, sum)), Some(ImageAlpha::Premultiplied));
        for (length, sum) in [(right, [0; 4]), (0, sum), (right + 1, sum), (u32::MAX, sum)] {
            assert_eq!(says(&png(length, sum)), None);
        }

        let exr = |length: u32| [EXR, &[2, 0, 0, 0], EXR_KEY, &length.to_le_bytes(), tag].concat();
        assert_eq!(
            says(&exr(tag.len() as u32)),
            Some(ImageAlpha::Premultiplied)
        );
        for length in [0, 200, u32::MAX] {
            assert_eq!(says(&exr(length)), None);
        }

        let text = [TIFF_KEY, tag, &[0]].concat();
        let words = |length: u32| {
            let at = 100u32.to_le_bytes();
            [&b"\x0e\x01\x02\0"[..], &length.to_le_bytes()[..], &at].concat()
        };
        let extra = |kind: u8| [0x52, 1, 3, 0, 1, 0, 0, 0, kind, 0, 0, 0];
        let tiff = |at: u32, count: u16, rows: &[&[u8]]| {
            let head = [
                TIFF,
                &at.to_le_bytes(),
                &count.to_le_bytes(),
                &rows.concat(),
            ];
            let mut bytes = head.concat();
            bytes.resize(100, 0);
            [bytes, text.clone()].concat()
        };
        let long = text.len() as u32;
        let good = [&words(long)[..], &extra(1)];
        assert_eq!(says(&tiff(8, 2, &good)), Some(ImageAlpha::Premultiplied));
        for made in [
            tiff(u32::MAX, 2, &good),
            tiff(8, u16::MAX, &good),
            tiff(8, 2, &[&words(u32::MAX), &extra(1)]),
            tiff(8, 2, &[&words(0), &extra(1)]),
            tiff(8, 2, &[&words(long), &extra(2)]),
            tiff(8, 3, &[&words(long), &extra(2), &extra(1)]),
            tiff(8, 1, &[&words(long)]),
        ] {
            assert_eq!(says(&made), None);
        }
    }
}
