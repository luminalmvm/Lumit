use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const BLOCK: u64 = 8 << 20;

pub(super) fn room_for_index(path: &Path, samples: u64) -> io::Result<()> {
    let mut file = File::options().write(true).open(path)?;
    let length = file.seek(SeekFrom::End(0))?;
    let mut wanted = io::repeat(0).take(samples * 64 + (1 << 20));
    let written = io::copy(&mut wanted, &mut file);
    file.set_len(length)?;
    written.map(|_| ())
}

pub(super) fn index_first(path: &Path) -> io::Result<()> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let length = file.metadata()?.len();
    let (mut at, mut first) = (0, 0);
    let index = loop {
        if length.saturating_sub(at) < 8 {
            return Ok(());
        }
        let (mut size, mut tag, mut wide) = ([0; 4], [0; 4], [0; 8]);
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut size)?;
        file.read_exact(&mut tag)?;
        let size = match u32::from_be_bytes(size) {
            1 => {
                file.read_exact(&mut wide)?;
                u64::from_be_bytes(wide)
            }
            n => u64::from(n),
        };
        match (&tag, at) {
            (b"moov", _) if first > 0 && at + size == length => break at,
            (b"ftyp", 0) if size >= 8 => first = size,
            (_, 0) | (b"moov", _) => return Ok(()),
            _ if size < 8 => return Ok(()),
            _ => {}
        }
        at = at.saturating_add(size);
    };
    let by = length - index;
    let mut table = Vec::new();
    file.seek(SeekFrom::Start(index))?;
    file.read_to_end(&mut table)?;
    if table.get_mut(8..).and_then(|t| moved(t, by)).is_none() {
        return Ok(());
    }
    let mut block = vec![0; BLOCK.min(index - first) as usize];
    let mut end = index;
    while end > first {
        let part = BLOCK.min(end - first);
        end -= part;
        let bytes = &mut block[..part as usize];
        file.seek(SeekFrom::Start(end))?;
        file.read_exact(bytes)?;
        file.seek(SeekFrom::Start(end + by))?;
        file.write_all(bytes)?;
    }
    file.seek(SeekFrom::Start(first))?;
    file.write_all(&table)
}

fn moved(mut boxes: &mut [u8], by: u64) -> Option<()> {
    while !boxes.is_empty() {
        let size = u32::from_be_bytes(boxes.first_chunk::<4>().copied()?) as usize;
        let (one, rest) = std::mem::take(&mut boxes).split_at_mut_checked(size)?;
        let (head, body) = one.split_at_mut_checked(8)?;
        match head.last_chunk::<4>()? {
            b"trak" | b"mdia" | b"minf" | b"stbl" => moved(body, by)?,
            b"stco" => {
                for at in body.get_mut(8..)?.chunks_exact_mut(4) {
                    let old = u32::from_be_bytes(at.first_chunk::<4>().copied()?);
                    at.copy_from_slice(&u32::try_from(u64::from(old) + by).ok()?.to_be_bytes());
                }
            }
            b"co64" => {
                for at in body.get_mut(8..)?.chunks_exact_mut(8) {
                    let old = u64::from_be_bytes(at.first_chunk::<8>().copied()?);
                    at.copy_from_slice(&old.checked_add(by)?.to_be_bytes());
                }
            }
            _ => {}
        }
        boxes = rest;
    }
    Some(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::encode::{
        prefix::Prefix, BitDepth, ColourTags, Encoder, Metadata, VideoCodec, VideoSettings,
    };

    #[test]
    fn a_movie_cut_off_partway_keeps_its_frames_and_a_whole_one_starts_with_its_index() {
        let dir = tempfile::tempdir().unwrap();
        for (codec, name, stopped) in [
            (VideoCodec::H264, "a.mp4", false),
            (VideoCodec::H264, "a.mp4", true),
            (VideoCodec::ProRes422, "a.mov", false),
            (VideoCodec::ProRes422, "a.mov", true),
            (VideoCodec::H264, "a.mkv", false),
            (VideoCodec::H264, "a.mkv", true),
            (VideoCodec::Vp9, "a.webm", false),
            (VideoCodec::Vp9, "a.webm", true),
            (VideoCodec::Av1, "b.mp4", false),
            (VideoCodec::Av1, "b.mp4", true),
            (VideoCodec::Av1, "b.mkv", true),
            (VideoCodec::Av1, "b.webm", true),
            (VideoCodec::Mpeg2, "c.mp4", false),
            (VideoCodec::Mpeg2, "c.mp4", true),
            (VideoCodec::MotionJpeg, "c.mov", true),
            (VideoCodec::Ffv1, "c.mkv", true),
        ] {
            let (path, cut) = (
                dir.path().join(name),
                dir.path().join(format!("cut-{name}")),
            );
            let video = VideoSettings {
                codec,
                width: 64,
                height: 64,
                fps_num: 30,
                fps_den: 1,
                bit_rate: None,
                max_rate: None,
                cbr: false,
                colour: ColourTags::Srgb,
                depth: BitDepth::Eight,
            };
            let mut encoder = Encoder::open(&path, Some(&video), None, &Metadata::new()).unwrap();
            let settings = encoder.prefix_settings().unwrap();
            let mut noise = 7u32;
            for _ in 0..600 {
                let frame: Vec<u8> = std::iter::repeat_with(|| {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (noise >> 24) as u8
                })
                .take(64 * 64 * 4)
                .collect();
                encoder.write_rgba(&frame).unwrap();
            }
            std::fs::copy(&path, &cut).unwrap();
            let kept = |path| {
                Prefix::open(path, &settings)
                    .unwrap()
                    .checkpoints(&settings, 600, &|| false)
                    .last()
                    .copied()
            };
            let crashed = kept(&cut);
            assert!(crashed.is_some_and(|at| at > 200), "{name}: {crashed:?}");
            if stopped {
                encoder.leave();
                drop(encoder);
                assert!(kept(&path) >= crashed, "{name}");
                continue;
            }
            encoder.finish().unwrap();
            encoder.leave();
            let index = crate::index::build_frame_index(&path).unwrap();
            assert_eq!(index.frame_count(), 600, "{name}");
            if name.ends_with(".mp4") || name.ends_with(".mov") {
                let bytes = std::fs::read(&path).unwrap();
                let first = u32::from_be_bytes(*bytes.first_chunk().unwrap()) as usize;
                assert_eq!(&bytes[first + 4..first + 8], b"moov", "{name}");
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_drive_stops_the_file_and_not_the_export() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["full.mp4", "full.mkv"] {
            let path = dir.path().join(name);
            std::os::unix::fs::symlink("/dev/full", &path).unwrap();
            let video = VideoSettings {
                codec: VideoCodec::H264,
                width: 64,
                height: 64,
                fps_num: 30,
                fps_den: 1,
                bit_rate: None,
                max_rate: None,
                cbr: false,
                colour: ColourTags::Srgb,
                depth: BitDepth::Eight,
            };
            let ended = Encoder::open(&path, Some(&video), None, &Metadata::new()).and_then(
                |mut encoder| {
                    let frame = [128; 64 * 64 * 4];
                    let written = (0..90).try_for_each(|_| encoder.write_rgba(&frame));
                    encoder.leave();
                    written
                },
            );
            assert!(ended.is_err(), "{name}");
        }
    }
}
