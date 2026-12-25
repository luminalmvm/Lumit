use crate::sequence::MediaSource;
use rsmpeg::ffi;
use std::io::{Read, Seek, SeekFrom};

const ORIENTATION: u16 = 0x0112;

pub(crate) fn quarter_turns(src: &MediaSource, par: &ffi::AVCodecParameters) -> u8 {
    let turns = crate::probe::quarter_turns(par);
    let photo = [
        ffi::AV_CODEC_ID_MJPEG,
        ffi::AV_CODEC_ID_PNG,
        ffi::AV_CODEC_ID_TIFF,
        ffi::AV_CODEC_ID_WEBP,
    ];
    if turns != 0 || !photo.contains(&par.codec_id) {
        return turns;
    }
    let read = std::fs::File::open(src.on_disk())
        .ok()
        .and_then(|file| orientation(&mut std::io::BufReader::new(file)));
    match read {
        Some(6) => 1,
        Some(3) => 2,
        Some(8) => 3,
        Some(2) => crate::probe::MIRRORED,
        Some(7) => crate::probe::MIRRORED + 1,
        Some(4) => crate::probe::MIRRORED + 2,
        Some(5) => crate::probe::MIRRORED + 3,
        _ => 0,
    }
}

fn orientation(file: &mut (impl Read + Seek)) -> Option<u16> {
    let start: [u8; 4] = next(file)?;
    match &start {
        [0xff, 0xd8, ..] => {
            file.seek(SeekFrom::Start(2)).ok()?;
            in_jpeg(file)
        }
        [0x89, b'P', b'N', b'G'] => {
            file.seek(SeekFrom::Start(8)).ok()?;
            loop {
                let length = u32::from_be_bytes(next(file)?);
                match &next::<4>(file)? {
                    b"eXIf" => return first_directory(file),
                    b"IEND" => return None,
                    _ => file.seek(SeekFrom::Current(i64::from(length) + 4)).ok()?,
                };
            }
        }
        b"RIFF" => {
            file.seek(SeekFrom::Start(12)).ok()?;
            loop {
                let kind: [u8; 4] = next(file)?;
                let length = u32::from_le_bytes(next(file)?);
                if &kind == b"EXIF" {
                    if next::<6>(file)? != *b"Exif\0\0" {
                        file.seek(SeekFrom::Current(-6)).ok()?;
                    }
                    return first_directory(file);
                }
                let padded = i64::from(length) + i64::from(length % 2);
                file.seek(SeekFrom::Current(padded)).ok()?;
            }
        }
        _ => {
            file.rewind().ok()?;
            first_directory(file)
        }
    }
}

fn in_jpeg(jpeg: &mut (impl Read + Seek)) -> Option<u16> {
    loop {
        let head: [u8; 4] = next(jpeg)?;
        let length = i64::from(u16::from_be_bytes([head[2], head[3]])).checked_sub(2)?;
        if head[0] != 0xff || head[1] == 0xda || length < 0 {
            return None;
        }
        let end = jpeg.stream_position().ok()?.checked_add_signed(length)?;
        if head[1] == 0xe1 && length >= 6 && next::<6>(jpeg)? == *b"Exif\0\0" {
            return first_directory(jpeg);
        }
        jpeg.seek(SeekFrom::Start(end)).ok()?;
    }
}

fn next<const N: usize>(file: &mut impl Read) -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn first_directory(file: &mut (impl Read + Seek)) -> Option<u16> {
    let base = file.stream_position().ok()?;
    let head: [u8; 8] = next(file)?;
    let big = match &head[..4] {
        b"MM\0\x2a" => true,
        b"II\x2a\0" => false,
        _ => return None,
    };
    let short = |two: [u8; 2]| {
        if big {
            u16::from_be_bytes(two)
        } else {
            u16::from_le_bytes(two)
        }
    };
    let at = [head[4], head[5], head[6], head[7]];
    let at = if big {
        u32::from_be_bytes(at)
    } else {
        u32::from_le_bytes(at)
    };
    file.seek(SeekFrom::Start(base.checked_add(u64::from(at))?))
        .ok()?;
    for _ in 0..short(next(file)?) {
        let entry: [u8; 12] = next(file)?;
        if short([entry[0], entry[1]]) == ORIENTATION {
            return Some(short([entry[8], entry[9]]));
        }
    }
    None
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
        let plain = |ending: &str, kind: &[&str]| {
            let plain = dir.path().join(format!("plain.{ending}"));
            let made = std::process::Command::new(&bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("color=black:s=64x32,format=yuvj444p,drawbox=0:0:32:16:white:fill")
                .args(["-frames:v", "1"])
                .args(kind)
                .arg(&plain)
                .status()
                .unwrap();
            assert!(made.success());
            std::fs::read(&plain).unwrap()
        };
        let jpeg = plain("jpg", &[]);
        let png = plain("png", &["-pix_fmt", "rgb24"]);
        let tiff = plain("tif", &["-pix_fmt", "rgb48le", "-compression_algo", "raw"]);
        for (orientation, size, lit) in [
            (1u8, (64, 32), (8, 8)),
            (6, (32, 64), (24, 8)),
            (3, (64, 32), (56, 24)),
            (8, (32, 64), (8, 56)),
            (2, (64, 32), (56, 8)),
            (4, (64, 32), (8, 24)),
            (5, (32, 64), (8, 8)),
            (7, (32, 64), (24, 56)),
        ] {
            let mut exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
            exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
            let in_jpeg = [&jpeg[..2], b"\xff\xe1\x00\x22Exif\0\0", &exif, &jpeg[2..]].concat();
            let in_png = [&png[..33], b"\0\0\0\x1aeXIf", &exif, &[0; 4], &png[33..]].concat();
            let mut in_tiff = tiff.clone();
            let at = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
            let fields = at + 2..at + 2 + usize::from(tiff[at]) * 12;
            let mut entries: Vec<_> = tiff[fields.clone()].chunks(12).collect();
            let turned = [0x12, 1, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0];
            entries[0] = &turned;
            entries.sort_by_key(|e| [e[1], e[0]]);
            in_tiff[fields].copy_from_slice(&entries.concat());
            for (ending, tagged) in [("jpg", in_jpeg), ("png", in_png), ("tif", in_tiff)] {
                let photo = dir.path().join(format!("photo{orientation}.{ending}"));
                std::fs::write(&photo, tagged).unwrap();
                let shown = crate::probe::probe(&photo).unwrap().video.unwrap();
                assert_eq!((shown.width, shown.height), size, "{orientation} {ending}");
                let index = build_frame_index(&photo).unwrap();
                let mut dec = VideoDecoder::open_with(&photo, index, false).unwrap();
                let frame = dec.frame_rgba(0, None).unwrap();
                assert_eq!((frame.width, frame.height), size, "{orientation}");
                let wide = frame.format.bytes_per_px();
                let at = (lit.1 * size.0 + lit.0) as usize * wide + wide / 4 - 1;
                assert!(frame.rgba[at] > 128, "{orientation} {ending}");
            }
        }
    }

    #[test]
    fn a_clip_stored_mirrored_is_shown_the_right_way_up() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (plain, mirrored) = (dir.path().join("a.mp4"), dir.path().join("b.mp4"));
        let run = |args: &str, from: &str, to: &std::path::Path| {
            let made = std::process::Command::new(bin)
                .args(["-v", "error", "-y"])
                .args(args.split_whitespace())
                .args(["-i", from])
                .args(["-t", "0.2", "-c:v"])
                .arg(if args.contains("lavfi") {
                    "mpeg4"
                } else {
                    "copy"
                })
                .arg(to)
                .status();
            made.unwrap().success()
        };
        let picture = "color=black:s=64x32,drawbox=0:0:32:16:white:fill";
        assert!(run("-f lavfi", picture, &plain));
        if !run("-display_hflip", plain.to_str().unwrap(), &mirrored) {
            eprintln!("skipping: this ffmpeg cannot write a mirrored clip");
            return;
        }
        let index = build_frame_index(&mirrored).unwrap();
        let mut dec = VideoDecoder::open_with(&mirrored, index, false).unwrap();
        let frame = dec.frame_rgba(0, None).unwrap();
        let at = |x: usize, y: usize| frame.rgba[(y * 64 + x) * 4];
        assert!(at(56, 8) > 200 && at(8, 8) < 50 && at(56, 24) < 50);
    }
}
