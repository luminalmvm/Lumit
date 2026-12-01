//! Ordinary AVC/HEVC movies already index every picture. FFmpeg exposes the
//! edited decode timestamps, keyframes and discard flags. Read the missing
//! composition offsets from the sample table without touching media payload.
//! Other layouts, including fragments and repeated edits, use packet demux.

use super::IndexEntry;
use rsmpeg::{avformat::AVFormatContextInput, ffi};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

type Reader = BufReader<File>;
type Boxes = Vec<([u8; 4], Range<u64>)>;

fn bytes<const N: usize>(r: &mut Reader, at: u64) -> Option<[u8; N]> {
    r.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = [0; N];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

/// Only the immediate children of a known box. Skip media and unknown boxes
/// by seeking. Decline malformed sizes and pathological numbers of siblings.
fn boxes(r: &mut Reader, parent: Range<u64>) -> Option<Boxes> {
    let mut result = Vec::new();
    let mut at = parent.start;
    while at < parent.end {
        if parent.end - at < 8 || result.len() >= 4096 {
            return None;
        }
        let size = u32::from_be_bytes(bytes(r, at)?);
        let tag = bytes(r, at + 4)?;
        let (header, size) = match size {
            0 => (8, parent.end - at),
            1 => (16, u64::from_be_bytes(bytes(r, at + 8)?)),
            n => (8, u64::from(n)),
        };
        if size < header || size > parent.end - at {
            return None;
        }
        result.push((tag, at + header..at + size));
        at += size;
    }
    Some(result)
}

fn one(items: &Boxes, tag: &[u8; 4]) -> Option<Range<u64>> {
    let mut found = items.iter().filter(|(k, _)| k == tag);
    let span = found.next()?.1.clone();
    found.next().is_none().then_some(span)
}

fn simple_edits(r: &mut Reader, track: &Boxes) -> Option<()> {
    for (_, range) in track.iter().filter(|(tag, _)| tag == b"edts") {
        let edits = one(&boxes(r, range.clone())?, b"elst")?;
        let size = edits.end - edits.start;
        if size < 8 {
            return None;
        }
        let version = u32::from_be_bytes(bytes(r, edits.start)?);
        let count = u32::from_be_bytes(bytes(r, edits.start + 4)?);
        let width = match version {
            0 => 4,
            1 => 8,
            _ => return None,
        };
        let stride = width * 2 + 4;
        if !(1..=2).contains(&count) || size != 8 + u64::from(count) * stride {
            return None;
        }
        for i in 0..count {
            let time = edits.start + 8 + u64::from(i) * stride + width;
            let media = if width == 4 {
                i64::from(i32::from_be_bytes(bytes(r, time)?))
            } else {
                i64::from_be_bytes(bytes(r, time)?)
            };
            let invalid_time = if i + 1 == count {
                media < 0
            } else {
                media != -1
            };
            if invalid_time || u32::from_be_bytes(bytes(r, time + width)?) != 0x10000 {
                return None;
            }
        }
    }
    Some(())
}

fn track_table(r: &mut Reader, movie: &Boxes, id: u32) -> Option<Boxes> {
    for (_, trak) in movie.iter().filter(|(tag, _)| tag == b"trak") {
        let track = boxes(r, trak.clone())?;
        let tkhd = one(&track, b"tkhd")?;
        let pos = match bytes::<1>(r, tkhd.start)?[0] {
            0 => 12,
            1 => 20,
            _ => return None,
        };
        if tkhd.end - tkhd.start < pos + 4 {
            return None;
        }
        if u32::from_be_bytes(bytes(r, tkhd.start + pos)?) != id {
            continue;
        }
        simple_edits(r, &track)?;
        let mdia = boxes(r, one(&track, b"mdia")?)?;
        let minf = boxes(r, one(&mdia, b"minf")?)?;
        let dinf = boxes(r, one(&minf, b"dinf")?)?;
        let dref = one(&dinf, b"dref")?;
        if dref.end - dref.start != 20
            || bytes::<20>(r, dref.start)? != *b"\0\0\0\0\0\0\0\x01\0\0\0\x0curl \0\0\0\x01"
        {
            return None;
        }
        return boxes(r, one(&minf, b"stbl")?);
    }
    None
}

pub(super) fn entries(
    input: &AVFormatContextInput,
    index: i32,
    path: &Path,
) -> Option<Vec<IndexEntry>> {
    let stream = input.streams().get(usize::try_from(index).ok()?)?;
    let par = stream.codecpar();
    if !matches!(&par.codec_tag.to_le_bytes(), b"avc1" | b"hvc1" | b"hev1")
        || !input
            .iformat()
            .name()
            .to_bytes()
            .split(|c| *c == b',')
            .any(|s| s == b"mov")
    {
        return None;
    }
    let file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut r = BufReader::new(file);
    let root = boxes(&mut r, 0..length)?;
    let payload = one(&root, b"mdat")?;
    let movie = boxes(&mut r, one(&root, b"moov")?)?;
    if movie.iter().any(|(t, _)| t == b"mvex") || root.iter().any(|(t, _)| t == b"moof") {
        return None;
    }
    let table = track_table(&mut r, &movie, u32::try_from(stream.id).ok()?)?;
    let description = one(&table, b"stsd")?;
    if description.end - description.start < 8
        || u32::from_be_bytes(bytes(&mut r, description.start + 4)?) != 1
    {
        return None;
    }
    let sizes = one(&table, b"stsz")?;
    if sizes.end - sizes.start < 12 {
        return None;
    }
    let samples = i32::try_from(u32::from_be_bytes(bytes(&mut r, sizes.start + 8)?)).ok()?;
    // The sample ordinal indexes the composition offsets. A trimmed index,
    // a duplicate sample or a second trip through the track cannot use it.
    if samples <= 0 || i64::from(samples) != stream.nb_frames {
        return None;
    }
    let raw = stream.as_ptr();
    // SAFETY: this live input is borrowed immutably throughout. Each FFmpeg
    // entry is inspected before the next call and no pointer escapes.
    #[allow(unsafe_code)]
    if unsafe { ffi::avformat_index_get_entries_count(raw) } != samples {
        return None;
    }
    let mut offsets = table.iter().filter(|(tag, _)| tag == b"ctts");
    let runs = if let Some((_, span)) = offsets.next() {
        if offsets.next().is_some()
            || span.end - span.start < 8
            || bytes::<4>(&mut r, span.start)? != [0; 4]
        {
            return None;
        }
        let runs = u32::from_be_bytes(bytes(&mut r, span.start + 4)?);
        if u64::from(runs) * 8 + 8 != span.end - span.start || runs > samples as u32 {
            return None;
        }
        Some(runs)
    } else {
        None
    };
    let mut result = Vec::new();
    result.try_reserve_exact(samples as usize).ok()?;
    let mut next_pos = payload.start;
    let mut n = 0;
    for _ in 0..runs.unwrap_or(1) {
        let (count, offset) = if runs.is_some() {
            let mut pair = [0; 8];
            r.read_exact(&mut pair).ok()?;
            (
                i32::from_be_bytes(pair[..4].try_into().ok()?),
                i32::from_be_bytes(pair[4..].try_into().ok()?),
            )
        } else {
            (samples, 0)
        };
        if count <= 0 || count > samples - n || offset < 0 {
            return None;
        }
        for i in n..n + count {
            // SAFETY: i is within the verified count for this borrowed stream.
            #[allow(unsafe_code)]
            let e = unsafe { ffi::avformat_index_get_entry(raw.cast_mut(), i).as_ref()? };
            let pos = u64::try_from(e.pos).ok()?;
            let end = pos.checked_add(u64::try_from(e.size()).ok()?)?;
            if pos < next_pos || end <= pos || end > payload.end {
                return None;
            }
            next_pos = end;
            if e.flags() & ffi::AVINDEX_DISCARD_FRAME as i32 == 0 {
                result.push(IndexEntry {
                    pts: e.timestamp.checked_add(i64::from(offset))?,
                    keyframe: e.flags() & ffi::AVINDEX_KEYFRAME as i32 != 0,
                });
            }
        }
        n += count;
    }
    (n == samples).then_some(result)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::index::{packet_entries, tests_support};

    #[test]
    fn sample_table_matches_demux_in_decode_order() {
        let dir = tempfile::tempdir().unwrap();
        for path in [
            tests_support::fixture(dir.path()),
            tests_support::vfr_fixture(dir.path()),
        ]
        .into_iter()
        .flatten()
        {
            let mut input =
                crate::probe::open_input(&crate::sequence::MediaSource::file(&path)).unwrap();
            let index = input
                .streams()
                .iter()
                .find(|s| s.codecpar().codec_type == ffi::AVMEDIA_TYPE_VIDEO)
                .unwrap()
                .index;
            let fast = entries(&input, index, &path).expect("fixture has a complete sample table");
            assert_eq!(fast, packet_entries(&mut input, index).unwrap());
        }
    }
    #[test]
    fn fragmented_movies_use_the_packet_path() {
        let dir = tempfile::tempdir().unwrap();
        let Some(bin) = tests_support::ffmpeg_bin() else {
            return;
        };
        let Some(source) = tests_support::fixture(dir.path()) else {
            return;
        };
        let file = dir.path().join("fragmented.mp4");
        assert!(std::process::Command::new(bin)
            .args(["-v", "error", "-i"])
            .arg(source)
            .args(["-c", "copy", "-movflags", "frag_keyframe+empty_moov"])
            .arg(&file)
            .status()
            .unwrap()
            .success());
        let src = crate::sequence::MediaSource::file(&file);
        let input = crate::probe::open_input(&src).unwrap();
        assert!(entries(&input, 0, &file).is_none());
        assert_eq!(
            crate::index::build_frame_index(src).unwrap().frame_count(),
            120
        );
    }
}
