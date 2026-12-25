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
    clock: (i64, i64, i64),
    streams: Vec<Stream>,
}

#[derive(Clone)]
struct Stream {
    par: AVCodecParameters,
    rates: (ffi::AVRational, ffi::AVRational),
    clock: (i64, i64, i64),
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
    let guessed = input.duration_estimation_method == ffi::AVFMT_DURATION_FROM_BITRATE;
    if indexed(&input) && !guessed {
        let streams = input.streams().iter();
        let known = Known {
            path: path.to_path_buf(),
            stamp: at,
            clock: (input.start_time, input.duration, input.bit_rate),
            streams: streams
                .map(|s| Stream {
                    par: s.codecpar().clone(),
                    rates: (s.avg_frame_rate, s.r_frame_rate),
                    clock: (s.start_time, s.duration, s.nb_frames),
                })
                .collect(),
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
    let (clock, streams) = {
        let list = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = list.iter().find(|k| k.stamp == at && k.path == path)?;
        (known.clock, known.streams.clone())
    };
    let url = CString::new(path.to_str()?).ok()?;
    let mut raw = std::ptr::null_mut();
    let mut options = crate::probe::one_file().into_raw().as_ptr();
    // SAFETY: libav allocates the context and frees it itself when the open fails; once open it is wrapped, so it closes on every way out.
    #[allow(unsafe_code)]
    let mut input = unsafe {
        let null = std::ptr::null();
        let opened = ffi::avformat_open_input(&mut raw, url.as_ptr(), null, &mut options);
        ffi::av_dict_free(&mut options);
        if opened < 0 {
            return None;
        }
        AVFormatContextInput::from_raw(std::ptr::NonNull::new(raw)?)
    };
    let same = indexed(&input)
        && input.streams().len() == streams.len()
        && input.streams().iter().zip(&streams).all(|(s, known)| {
            let par = s.codecpar();
            (par.codec_type, par.codec_id) == (known.par.codec_type, known.par.codec_id)
        });
    if !same {
        return None;
    }
    for (stream, known) in input.streams().iter().zip(&streams) {
        // SAFETY: both are parameters libav made, and the stream's belong to the context just opened, which nothing else holds yet.
        #[allow(unsafe_code)]
        let copied = unsafe {
            let stream = stream.as_ptr().cast_mut();
            ((*stream).avg_frame_rate, (*stream).r_frame_rate) = known.rates;
            (
                (*stream).start_time,
                (*stream).duration,
                (*stream).nb_frames,
            ) = known.clock;
            ffi::avcodec_parameters_copy((*stream).codecpar, known.par.as_ptr())
        };
        if copied < 0 {
            return None;
        }
    }
    // SAFETY: the context was opened above and nothing else holds it yet.
    #[allow(unsafe_code)]
    unsafe {
        let whole = input.as_ptr().cast_mut();
        ((*whole).start_time, (*whole).duration, (*whole).bit_rate) = clock;
    }
    crate::undated::fill_in(&mut input);
    Some(input)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::decode::VideoDecoder;
    use crate::index::{build_frame_index, tests_support as made, tests_support::ffmpeg_bin};
    use crate::probe::probe;

    #[test]
    fn a_file_opened_again_says_what_it_said_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut files: Vec<_> = [made::fixture, made::vfr_fixture, made::two_audio_streams]
            .iter()
            .filter_map(|make| make(dir.path()))
            .collect();
        for file in files.clone() {
            let copy = file.with_extension("mkv");
            let made = ffmpeg_bin().is_some_and(|bin| {
                std::process::Command::new(bin)
                    .args(["-v", "error", "-i"])
                    .arg(&file)
                    .args(["-map", "0", "-c", "copy"])
                    .arg(&copy)
                    .status()
                    .is_ok_and(|s| s.success())
            });
            files.extend(made.then_some(copy));
        }
        let forget = |file: &std::path::Path| {
            let mut list = super::KNOWN.lock().unwrap();
            list.retain(|known| known.path != file);
        };
        for file in &files {
            let stamp = super::stamp(file).unwrap();
            forget(file);
            let said = probe(file).unwrap();
            forget(file);
            let index = build_frame_index(file).unwrap();
            assert!(super::again(file, stamp).is_some(), "{file:?} was not kept");
            assert_eq!(said, probe(file).unwrap(), "{file:?}");
            assert_eq!(index, build_frame_index(file).unwrap(), "{file:?}");
        }
    }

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
