use crate::sequence::MediaSource;
use rsmpeg::ffi;
use std::io::{Read, Seek, SeekFrom};

const ORIENTATION: u16 = 0x0112;

pub(crate) fn quarter_turns(src: &MediaSource, par: &ffi::AVCodecParameters) -> u8 {
    let turns = crate::probe::quarter_turns(par);
    if turns != 0 || par.codec_id != ffi::AV_CODEC_ID_MJPEG {
        return turns;
    }
    let read = std::fs::File::open(src.on_disk())
        .ok()
        .and_then(|file| orientation(&mut std::io::BufReader::new(file)));
    match read {
        Some(6) => 1,
        Some(3) => 2,
        Some(8) => 3,
        _ => 0,
    }
}

fn orientation(jpeg: &mut (impl Read + Seek)) -> Option<u16> {
    let mut two = [0u8; 2];
    jpeg.read_exact(&mut two).ok()?;
    if two != [0xff, 0xd8] {
        return None;
    }
    loop {
        let mut head = [0u8; 4];
        jpeg.read_exact(&mut head).ok()?;
        let length = i64::from(u16::from_be_bytes([head[2], head[3]])).checked_sub(2)?;
        if head[0] != 0xff || head[1] == 0xda || length < 0 {
            return None;
        }
        if head[1] == 0xe1 {
            let mut body = vec![0u8; usize::try_from(length).ok()?];
            jpeg.read_exact(&mut body).ok()?;
            if let Some(exif) = body.strip_prefix(b"Exif\0\0") {
                return first_directory(exif);
            }
        } else {
            jpeg.seek(SeekFrom::Current(length)).ok()?;
        }
    }
}

fn first_directory(exif: &[u8]) -> Option<u16> {
    let big = match exif.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let two = exif.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(two)
        } else {
            u16::from_le_bytes(two)
        })
    };
    let four = exif.get(4..8)?.try_into().ok()?;
    let at = usize::try_from(if big {
        u32::from_be_bytes(four)
    } else {
        u32::from_le_bytes(four)
    })
    .ok()?;
    (0..usize::from(short(at)?))
        .map(|n| at + 2 + n * 12)
        .find(|&entry| short(entry) == Some(ORIENTATION))
        .and_then(|entry| short(entry + 8))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::decode::VideoDecoder;
    use crate::index::{build_frame_index, tests_support::ffmpeg_bin};

    #[test]
    fn a_photo_taken_on_its_side_is_shown_upright() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain.jpg");
        let made = std::process::Command::new(bin)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=black:s=64x32,format=yuvj444p,drawbox=0:0:32:16:white:fill")
            .args(["-frames:v", "1"])
            .arg(&plain)
            .status()
            .unwrap();
        assert!(made.success());
        let bytes = std::fs::read(&plain).unwrap();
        for (orientation, size, lit) in [
            (1u8, (64, 32), (8, 8)),
            (6, (32, 64), (24, 8)),
            (3, (64, 32), (56, 24)),
            (8, (32, 64), (8, 56)),
        ] {
            let mut tagged = bytes[..2].to_vec();
            tagged.extend(
                b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0",
            );
            tagged.extend([orientation, 0, 0, 0, 0, 0, 0]);
            tagged.extend(&bytes[2..]);
            let photo = dir.path().join(format!("photo{orientation}.jpg"));
            std::fs::write(&photo, tagged).unwrap();
            let shown = crate::probe::probe(&photo).unwrap().video.unwrap();
            assert_eq!((shown.width, shown.height), size, "{orientation}");
            let index = build_frame_index(&photo).unwrap();
            let mut dec = VideoDecoder::open_with(&photo, index, false).unwrap();
            let frame = dec.frame_rgba(0, None).unwrap();
            assert_eq!((frame.width, frame.height), size, "{orientation}");
            let at = ((lit.1 * size.0 + lit.0) * 4) as usize;
            assert!(frame.rgba[at] > 128, "{orientation}");
        }
    }
}
