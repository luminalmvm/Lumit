use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use rsmpeg::avcodec::AVCodecParameters;
use rsmpeg::avformat::AVFormatContextInput;
use rsmpeg::ffi;

use crate::sequence::MediaSource;
use crate::MediaError;

const MOST: usize = 256;

type Stamp = (u64, SystemTime);

struct Known {
    path: PathBuf,
    stamp: Stamp,
    streams: Vec<AVCodecParameters>,
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

fn indexed(input: &AVFormatContextInput) -> bool {
    // SAFETY: an opened input names its format, which libav keeps for the life of the process.
    #[allow(unsafe_code)]
    let name = unsafe { CStr::from_ptr((*input.iformat).name) };
    name == c"mov,mp4,m4a,3gp,3g2,mj2" || name == c"matroska,webm"
}

pub(crate) fn open(src: &MediaSource) -> Result<AVFormatContextInput, MediaError> {
    let path = src.on_disk();
    let at = stamp(path).filter(|_| src.run().is_none() && crate::probe::png_size(path).is_none());
    let Some(at) = at else {
        return crate::probe::open_input(src);
    };
    if let Some(input) = again(path, at) {
        return Ok(input);
    }
    let input = crate::probe::open_input(src)?;
    if indexed(&input) {
        let streams = input.streams().iter();
        let known = Known {
            path: path.to_path_buf(),
            stamp: at,
            streams: streams.map(|s| s.codecpar().clone()).collect(),
        };
        let mut list = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|k| k.path != known.path);
        if list.len() >= MOST {
            list.remove(0);
        }
        list.push(known);
    }
    Ok(input)
}

fn again(path: &Path, at: Stamp) -> Option<AVFormatContextInput> {
    let streams: Vec<AVCodecParameters> = {
        let list = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = list.iter().find(|k| k.stamp == at && k.path == path)?;
        known.streams.clone()
    };
    let url = CString::new(path.to_str()?).ok()?;
    let mut raw = std::ptr::null_mut();
    // SAFETY: libav allocates the context and frees it itself when the open fails; once open it is wrapped, so it closes on every way out.
    #[allow(unsafe_code)]
    let input = unsafe {
        let null = (std::ptr::null(), std::ptr::null_mut());
        if ffi::avformat_open_input(&mut raw, url.as_ptr(), null.0, null.1) < 0 {
            return None;
        }
        AVFormatContextInput::from_raw(std::ptr::NonNull::new(raw)?)
    };
    let same = indexed(&input)
        && input.streams().len() == streams.len()
        && input.streams().iter().zip(&streams).all(|(s, known)| {
            let par = s.codecpar();
            (par.codec_type, par.codec_id) == (known.codec_type, known.codec_id)
        });
    if !same {
        return None;
    }
    for (stream, known) in input.streams().iter().zip(&streams) {
        // SAFETY: both are parameters libav made, and the stream's belong to the context just opened, which nothing else holds yet.
        #[allow(unsafe_code)]
        let copied = unsafe { ffi::avcodec_parameters_copy(stream.codecpar, known.as_ptr()) };
        if copied < 0 {
            return None;
        }
    }
    Some(input)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::decode::VideoDecoder;
    use crate::index::{build_frame_index, tests_support::ffmpeg_bin};

    #[test]
    fn a_file_opened_again_gives_the_frames_it_gave_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        for (name, args) in [
            ("a.mp4", &["-c:v", "libx264", "-bf", "0"][..]),
            ("b.mp4", &["-c:v", "libx264", "-bf", "3"][..]),
            ("c.mkv", &["-c:v", "libx264", "-pix_fmt", "yuv420p10le"][..]),
        ] {
            let file = dir.path().join(name);
            let made = ffmpeg_bin().is_some_and(|bin| {
                let source = "testsrc2=duration=1:size=320x240:rate=30";
                std::process::Command::new(bin)
                    .args(["-v", "error", "-f", "lavfi", "-i", source, "-g", "15"])
                    .args(args)
                    .arg(&file)
                    .status()
                    .is_ok_and(|s| s.success())
            });
            if !made {
                eprintln!("skipping {name}: no ffmpeg CLI or encoder");
                continue;
            }
            let index = build_frame_index(&file).unwrap();
            let mut first = VideoDecoder::open(file.clone(), index.clone()).unwrap();
            let stamp = super::stamp(&file).unwrap();
            assert!(super::again(&file, stamp).is_some(), "{name} was not kept");
            let mut again = VideoDecoder::open(file.clone(), index.clone()).unwrap();
            let last = index.frame_count() - 1;
            for n in [0, 1, 2, last / 2, 3, last] {
                let a = first.frame_rgba(n, None).unwrap();
                let b = again.frame_rgba(n, None).unwrap();
                assert_eq!((a.width, a.height), (b.width, b.height));
                assert!(a.rgba == b.rgba, "{name} frame {n} differs");
            }
            assert!(super::again(&file, (stamp.0 + 1, stamp.1)).is_none());
        }
    }
}
