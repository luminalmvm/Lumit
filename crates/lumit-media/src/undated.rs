use crate::index::FrameIndex;
use rsmpeg::{avformat::AVFormatContextInput, ffi};

fn keeps_own_order(codec: ffi::AVCodecID) -> bool {
    matches!(
        codec,
        ffi::AV_CODEC_ID_H264 | ffi::AV_CODEC_ID_HEVC | ffi::AV_CODEC_ID_VVC
    )
}

fn is(input: &AVFormatContextInput, format: &str) -> bool {
    input.iformat().name().to_string_lossy() == format
}

pub(crate) fn fill_in(input: &mut AVFormatContextInput) {
    let picture = input
        .streams()
        .iter()
        .map(|s| s.codecpar())
        .find(|p| p.codec_type == ffi::AVMEDIA_TYPE_VIDEO)
        .map(|p| p.codec_id);
    if picture.is_some_and(|codec| !keeps_own_order(codec)) {
        // SAFETY: the context is open and this is its only holder.
        #[allow(unsafe_code)]
        unsafe {
            (*input.as_mut_ptr()).flags |= ffi::AVFMT_FLAG_GENPTS as i32;
        }
    }
}

pub(crate) fn is_undated(input: &AVFormatContextInput, codec: ffi::AVCodecID) -> bool {
    keeps_own_order(codec) && is(input, "avi")
}

pub(crate) fn seek_lead(
    input: &AVFormatContextInput,
    par: &ffi::AVCodecParameters,
    frame: i64,
) -> i64 {
    let least = match input.iformat().name().to_bytes() {
        b"avi" if !is_undated(input, par.codec_id) => 0,
        b"mpeg" | b"mpegts" => 1,
        _ => return 0,
    };
    i64::from(par.video_delay.max(least)) * frame.max(0)
}

pub(crate) fn rate(input: &AVFormatContextInput, stream: &ffi::AVStream) -> ffi::AVRational {
    let guessed = stream.avg_frame_rate;
    let tick = stream.time_base;
    if !is(input, "gif") || stream.nb_frames < 2 || stream.duration <= 0 || tick.num <= 0 {
        return guessed;
    }
    let ticks = stream.duration * i64::from(tick.num);
    let whole = (stream.nb_frames * i64::from(tick.den) + ticks / 2) / ticks;
    let lasts = whole * ticks - stream.nb_frames * i64::from(tick.den);
    let (num, den) = if whole > 0 && lasts.abs() <= whole {
        (whole, 1)
    } else {
        (stream.nb_frames * i64::from(tick.den), ticks)
    };
    let mut rate = guessed;
    // SAFETY: both places written are fields of `rate`.
    #[allow(unsafe_code)]
    unsafe {
        ffi::av_reduce(&mut rate.num, &mut rate.den, num, den, i64::from(i32::MAX));
    }
    rate
}

pub(crate) fn counted_length(input: &mut AVFormatContextInput) -> Option<f64> {
    let guessed = input.duration_estimation_method == ffi::AVFMT_DURATION_FROM_BITRATE;
    let format = input.iformat().name().to_string_lossy().into_owned();
    if input.duration > 0 && !guessed || format.ends_with("_pipe") || format == "image2" {
        return None;
    }
    let streams: Vec<(bool, f64)> = input
        .streams()
        .iter()
        .map(|s| {
            let cover = s.disposition & ffi::AV_DISPOSITION_ATTACHED_PIC as i32 != 0;
            let kind = s.codecpar().codec_type;
            let counts = kind == ffi::AVMEDIA_TYPE_AUDIO || kind == ffi::AVMEDIA_TYPE_VIDEO;
            let tick = f64::from(s.time_base.num) / f64::from(s.time_base.den.max(1));
            (counts && !cover, tick)
        })
        .collect();
    let mut lasts = vec![0.0; streams.len()];
    let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut packets = 0u64;
    while let Ok(Some(packet)) = input.read_packet() {
        let at = usize::try_from(packet.stream_index).unwrap_or(usize::MAX);
        let Some((true, tick)) = streams.get(at) else {
            continue;
        };
        packets += 1;
        let length = packet.duration.max(0) as f64 * tick;
        lasts[at] += length;
        if packet.pts != ffi::AV_NOPTS_VALUE {
            let pts = packet.pts as f64 * tick;
            from = from.min(pts);
            to = to.max(pts + length);
        }
    }
    let length = if to > from {
        to - from
    } else {
        lasts.into_iter().fold(0.0, f64::max)
    };
    (packets > 1 && length > 0.0).then_some(length)
}

pub(crate) struct Count {
    at: Option<usize>,
    last: Option<i64>,
}

impl Count {
    pub(crate) fn new(index: &FrameIndex, at: Option<usize>, sought: bool) -> Self {
        let last = at
            .filter(|_| !sought)
            .and_then(|at| index.pts_of_frame(at.checked_sub(1)?));
        Self { at, last }
    }

    pub(crate) fn next(&mut self, index: &FrameIndex) -> Option<i64> {
        let mut at = self.at?;
        while Some(index.pts_of_frame(at)?) == self.last {
            at += 1;
        }
        self.at = Some(at + 1);
        self.last = index.pts_of_frame(at);
        self.last
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::decode::VideoDecoder;
    use crate::index::{build_frame_index, tests_support::ffmpeg_bin};

    #[test]
    fn a_file_that_states_no_length_is_counted() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let sound = "aevalsrc=0.5*(random(0)-0.5)*lt(t\\,20):s=44100:d=40";
        let picture = "testsrc2=s=64x64:r=30:d=40";
        for (name, args) in [
            ("vbr.mp3", "-map 0:a -c:a libmp3lame -q:a 4 -write_xing 0"),
            ("raw.aac", "-map 0:a -c:a aac -b:a 128k"),
            ("raw.ac3", "-map 0:a -c:a ac3"),
            ("stated.m4a", "-map 0:a -c:a aac"),
            ("cut.mka", "-map 0:a -c:a aac -live 1"),
            ("cut.mkv", "-c:a aac -c:v mpeg4 -live 1"),
            ("silent.mkv", "-map 1:v -c:v mpeg4 -live 1"),
            ("stated.mkv", "-c:a aac -c:v mpeg4"),
        ] {
            let path = dir.path().join(name);
            let made = std::process::Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", sound])
                .args(["-f", "lavfi", "-i", picture])
                .args(args.split_whitespace())
                .arg(&path)
                .status()
                .unwrap();
            if !made.success() {
                eprintln!("skipping {name}: this ffmpeg cannot write it");
                continue;
            }
            let probe = crate::probe::probe(&path).unwrap();
            let length = probe.duration_seconds;
            assert!((length - 40.0).abs() < 0.1, "{name}: {length}");
            assert_eq!(probe.runs_as_video(), name.ends_with("mkv"), "{name}");
            let again = crate::probe::probe(&path).unwrap();
            assert_eq!(again.duration_seconds, length, "{name}");
        }
    }

    #[test]
    fn a_file_that_leaves_out_frame_times_still_gives_every_frame_in_order() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = "color=black:s=160x120:r=30:d=2,format=gray,\
                      geq=lum='if(lt(Y,60),4*N,255*random(1))'";
        let some = format!("{source},select='not(between(mod(n,10),6,7))'");
        for (name, graph, args) in [
            (
                "mpeg4.avi",
                source,
                "-c:v mpeg4 -bf 2 -g 12 -q:v 2 -pix_fmt yuv420p",
            ),
            (
                "h264.avi",
                source,
                "-c:v libx264 -bf 2 -g 12 -qp 4 -pix_fmt yuv420p",
            ),
            (
                "mpeg2.ts",
                source,
                "-c:v mpeg2video -bf 2 -g 12 -q:v 2 -pix_fmt yuv420p",
            ),
            (
                "h264.ts",
                source,
                "-c:v libx264 -bf 2 -g 2 -qp 4 -pix_fmt yuv420p",
            ),
            (
                "mpeg2.mpg",
                source,
                "-c:v mpeg2video -bf 2 -g 12 -q:v 2 -pix_fmt yuv420p",
            ),
            ("30.gif", source, "-pix_fmt gray"),
            (
                "dropped.avi",
                &some,
                "-fps_mode vfr -c:v libx264 -bf 0 -qp 4 -pix_fmt yuv420p",
            ),
        ] {
            let path = dir.path().join(name);
            let made = std::process::Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", graph])
                .args(args.split_whitespace())
                .arg(&path)
                .status()
                .unwrap();
            assert!(made.success(), "{name}");
            let info = crate::probe::probe(&path).unwrap().video.unwrap();
            assert_eq!((info.fps_num, info.fps_den), (30, 1), "{name}");
            let index = build_frame_index(&path).unwrap();
            assert_eq!(index.frame_count(), 60, "{name}");
            let mut dec = VideoDecoder::open_with(&path, index, false).unwrap();
            let left_out = |n: usize| name == "dropped.avi" && matches!(n % 10, 6 | 7);
            for n in (0..60).chain((0..60).rev()).chain([40, 7, 55]) {
                let shown =
                    f64::from(dec.frame_rgba(n, None).expect(name).rgba[(20 * 160 + 80) * 4]);
                let held = (0..=n).rev().find(|&at| !left_out(at)).unwrap();
                let want = 4.0 * held as f64;
                assert!((shown - want).abs() < 2.0, "{name} {n}: {shown} for {want}");
            }
        }
    }
}
