use crate::index::FrameIndex;
use rsmpeg::avformat::{AVFormatContextInput, AVStreamRef};
use rsmpeg::ffi;

fn keeps_own_order(codec: ffi::AVCodecID) -> bool {
    matches!(
        codec,
        ffi::AV_CODEC_ID_H264 | ffi::AV_CODEC_ID_HEVC | ffi::AV_CODEC_ID_VVC
    )
}

pub(crate) fn threads_keep_its_colour(codec: ffi::AVCodecID) -> bool {
    !matches!(
        codec,
        ffi::AV_CODEC_ID_THEORA | ffi::AV_CODEC_ID_VP3 | ffi::AV_CODEC_ID_VP4
    )
}

fn is(input: &AVFormatContextInput, format: &str) -> bool {
    input.iformat().name().to_string_lossy() == format
}

pub(crate) fn picture(input: &AVFormatContextInput) -> Option<usize> {
    let video = |s: &AVStreamRef<'_>| {
        let par = s.codecpar();
        (par.codec_type == ffi::AVMEDIA_TYPE_VIDEO).then_some((par.width, par.height))
    };
    let cover = |s: &AVStreamRef<'_>| s.disposition & ffi::AV_DISPOSITION_ATTACHED_PIC as i32 != 0;
    let streams = input.streams();
    let first = streams
        .iter()
        .position(|s| video(s).is_some() && !cover(s))
        .or_else(|| streams.iter().position(|s| video(s).is_some()))?;
    let still = streams.get(first).filter(|s| s.nb_frames == 1);
    let plays = still.and_then(|still| {
        let runs = |s: &AVStreamRef<'_>| s.nb_frames > 1 && video(s) == video(still);
        streams.iter().position(runs)
    });
    Some(plays.unwrap_or(first))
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
    const PAST_A_SHARED_PACK: i32 = 30;
    let least = match input.iformat().name().to_bytes() {
        b"avi" if !is_undated(input, par.codec_id) => 0,
        b"mpeg" => PAST_A_SHARED_PACK,
        b"mpegts" => 1,
        _ => return 0,
    };
    i64::from(par.video_delay.max(least)) * frame.max(0)
}

pub(crate) fn rate(input: &AVFormatContextInput, stream: &ffi::AVStream) -> ffi::AVRational {
    const ONLY_A_CLOCK: f64 = 1000.0;
    let fps = |r: ffi::AVRational| f64::from(r.num) / f64::from(r.den.max(1));
    let (mean, spaced) = (stream.avg_frame_rate, stream.r_frame_rate);
    let usable = fps(spaced) > 0.0 && fps(spaced) < ONLY_A_CLOCK;
    let guessed = match usable && (fps(mean) <= 0.0 || fps(mean) > 1.5 * fps(spaced)) {
        true => spaced,
        false => mean,
    };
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

pub(crate) fn rate_of(shown: &[i64], tick: (i32, i32)) -> Option<(i32, i32)> {
    const USUAL: [i32; 13] = [12, 15, 24, 25, 30, 48, 50, 60, 72, 90, 120, 144, 240];
    let mut steps: Vec<i64> = shown.windows(2).map(|w| w[1] - w[0]).collect();
    steps.sort_unstable();
    let middle = steps.get(steps.len() / 2).copied()?;
    steps.retain(|&step| step * 2 >= middle && step * 2 <= middle * 3);
    let step = steps.iter().sum::<i64>() as f64 / steps.len().max(1) as f64;
    let seconds = step * f64::from(tick.0) / f64::from(tick.1.max(1));
    if seconds <= 0.0 {
        return None;
    }
    let measured = 1.0 / seconds;
    let off = |fps: i32| (f64::from(fps) / measured - 1.0).abs();
    let near = USUAL.into_iter().min_by(|a, b| off(*a).total_cmp(&off(*b)));
    let whole = measured.round().clamp(1.0, 1000.0) as i32;
    Some((near.filter(|&fps| off(fps) < 0.05).unwrap_or(whole), 1))
}

pub(crate) fn measured_rate(input: &mut AVFormatContextInput) -> Option<(i32, i32)> {
    let at = picture(input)?;
    let tick = input.streams().get(at)?.time_base;
    let mut shown = Vec::new();
    while let Ok(Some(packet)) = input.read_packet() {
        if usize::try_from(packet.stream_index) == Ok(at) && packet.pts != ffi::AV_NOPTS_VALUE {
            shown.push(packet.pts);
        }
    }
    shown.sort_unstable();
    shown.dedup();
    rate_of(&shown, (tick.num, tick.den))
}

pub(crate) fn from_the_picture(input: &mut AVFormatContextInput) -> Option<f64> {
    let whole = f64::from(ffi::AV_TIME_BASE);
    if input.duration <= 0 || input.start_time == ffi::AV_NOPTS_VALUE {
        return None;
    }
    let undated = is(input, "mpeg");
    let from_nought = is(input, "matroska,webm");
    let at = picture(input)?;
    let starts = {
        let stream = input.streams().get(at)?;
        let still = stream.disposition & ffi::AV_DISPOSITION_ATTACHED_PIC as i32 != 0;
        if still || stream.start_time == ffi::AV_NOPTS_VALUE {
            return None;
        }
        stream.start_time as f64 * seconds(stream.time_base)
    };
    let first = input.start_time as f64 / whole;
    let stated = input.duration as f64 / whole + if from_nought { 0.0 } else { first };
    let late = starts - if from_nought { 0.0 } else { first };
    let ends = if undated || from_nought && late > 0.0 {
        last_shown(input, stated)?
    } else {
        stated
    };
    let sound = (ends - starts > 0.0 && ends < stated + 2.0).then_some(ends - starts);
    sound.filter(|_| undated || late > 0.0)
}

fn seconds(tick: ffi::AVRational) -> f64 {
    f64::from(tick.num) / f64::from(tick.den.max(1))
}

fn last_shown(input: &mut AVFormatContextInput, stated: f64) -> Option<f64> {
    let whole = f64::from(ffi::AV_TIME_BASE);
    let first = input.start_time;
    let tail = first.max(((stated - 3.0) * whole) as i64);
    let back = ffi::AVSEEK_FLAG_BACKWARD as i32;
    input.seek(-1, tail, back).ok()?;
    let streams: Vec<_> = input
        .streams()
        .iter()
        .map(|s| {
            let par = s.codecpar();
            let picture = par.codec_type == ffi::AVMEDIA_TYPE_VIDEO;
            let plays = picture || par.codec_type == ffi::AVMEDIA_TYPE_AUDIO;
            let frame = rate(input, s);
            let frame = match picture && frame.num > 0 {
                true => f64::from(frame.den) / f64::from(frame.num),
                false => 0.0,
            };
            let delay = f64::from(par.video_delay) * frame;
            (plays, seconds(s.time_base), frame, delay)
        })
        .collect();
    let mut ends = None;
    while let Ok(Some(packet)) = input.read_packet() {
        let at = usize::try_from(packet.stream_index).unwrap_or(usize::MAX);
        let Some((true, tick, frame, delay)) = streams.get(at) else {
            continue;
        };
        let shown = match (packet.pts, packet.dts) {
            (ffi::AV_NOPTS_VALUE, ffi::AV_NOPTS_VALUE) => continue,
            (ffi::AV_NOPTS_VALUE, dts) => dts as f64 * tick + delay,
            (pts, _) => pts as f64 * tick,
        };
        let lasts = frame.max(packet.duration.max(0) as f64 * tick);
        ends = Some(ends.map_or(shown + lasts, |e: f64| e.max(shown + lasts)));
    }
    ends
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
    fn a_browser_recording_plays_at_the_rate_its_frames_keep() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.webm");
        let made = std::process::Command::new(bin)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=black:s=64x64:r=30:d=2,format=gray,geq=lum='16+3*N'")
            .args(["-vf", "settb=1/1000,setpts='33*N+mod(7*N\\,11)'"])
            .args(["-fps_mode", "passthrough", "-enc_time_base", "1:1000"])
            .args(["-c:v", "libvpx", "-b:v", "1M", "-live", "1"])
            .arg(&path)
            .status()
            .unwrap();
        if !made.success() {
            eprintln!("skipping: this ffmpeg cannot write a WebM");
            return;
        }
        let mut bytes = std::fs::read(&path).unwrap();
        let states_a_rate = [0x23, 0xe3, 0x83, 0x84];
        let at = bytes.windows(4).position(|w| w == states_a_rate).unwrap();
        bytes[at..at + 8].copy_from_slice(&[0xec, 0x86, 0, 0, 0, 0, 0, 0]);
        std::fs::write(&path, bytes).unwrap();
        let probe = crate::probe::probe(&path).unwrap();
        assert!(probe.runs_as_video());
        assert!((probe.duration_seconds - 2.0).abs() < 0.05);
        let rate = probe.video.map(|v| (v.fps_num, v.fps_den));
        assert_eq!(rate, Some((30, 1)));
        let index = build_frame_index(&path).unwrap();
        assert!(index.frame_count().abs_diff(60) < 2);
        let mut dec = VideoDecoder::open_with(&path, index, false).unwrap();
        let shown = dec.frame_rgba(30, None).unwrap().rgba[0];
        assert!(shown.abs_diff(105) < 8, "{shown}");
    }

    #[test]
    fn a_webm_lumit_writes_says_its_frame_rate() {
        use crate::encode::{Encoder, Metadata, VideoCodec, VideoSettings};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quick.webm");
        let settings = VideoSettings {
            width: 32,
            height: 32,
            fps_num: 144,
            fps_den: 1,
            codec: VideoCodec::Vp9,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: Default::default(),
            depth: Default::default(),
        };
        let mut enc = Encoder::open(&path, Some(&settings), None, &Metadata::new()).unwrap();
        for _ in 0..12 {
            enc.write_rgba(&[90; 32 * 32 * 4]).unwrap();
        }
        enc.finish().unwrap();
        let input = crate::known::open(&crate::sequence::MediaSource::file(&path)).unwrap();
        let stated = input.streams().first().unwrap().avg_frame_rate;
        assert_eq!((stated.num, stated.den), (144, 1));
    }

    #[test]
    fn a_clip_runs_to_its_end_whatever_its_file_leaves_unsaid() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        for (name, args) in [
            ("prores.mxf", "-c:v prores_ks -pix_fmt yuv422p10le"),
            ("theora.ogv", "-c:v libtheora -q:v 8 -pix_fmt yuv420p"),
            ("mpeg1.mpg", "-c:v mpeg1video -g 12 -q:v 2 -pix_fmt yuv420p"),
            ("mpeg2.vob", "-c:v mpeg2video -bf 2 -q:v 2 -pix_fmt yuv420p"),
            (
                "moving.avif",
                "-c:v libaom-av1 -cpu-used 8 -crf 10 -pix_fmt yuv420p",
            ),
            (
                "late.mkv",
                "-vf setpts=PTS+5/TB -copyts -c:v mpeg4 -q:v 2 -pix_fmt yuv420p",
            ),
            (
                "ticks.avi",
                "-enc_time_base 1:600 -c:v libx264 -bf 0 -qp 4 -pix_fmt yuv420p",
            ),
        ] {
            let path = dir.path().join(name);
            let made = std::process::Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("color=black:s=160x128:r=30:d=2,format=gray,geq=lum='16+3*N'")
                .args(args.split_whitespace())
                .arg(&path)
                .status()
                .unwrap();
            if !made.success() {
                eprintln!("skipping {name}: this ffmpeg cannot write it");
                continue;
            }
            let probe = crate::probe::probe(&path).unwrap();
            assert!(probe.runs_as_video(), "{name}");
            let length = probe.duration_seconds;
            assert!((length - 2.0).abs() < 0.01, "{name}: {length}");
            let rate = probe.video.as_ref().map(|v| (v.fps_num, v.fps_den));
            assert_eq!(rate, Some((30, 1)), "{name}");
            let index = build_frame_index(&path).unwrap();
            assert_eq!(index.frame_count(), 60, "{name}");
            let mut dec = VideoDecoder::open_with(&path, index, false).unwrap();
            let mut shown = |n| {
                let frame = dec.frame_rgba(n, None).unwrap();
                i32::from(frame.rgba[frame.format.bytes_per_px() / 4 - 1])
            };
            for n in [59, 30, 45, 0, 58] {
                let (got, made) = (shown(n), 16 + 3 * n as i32);
                assert!((got - made).abs() <= 1, "{name} {n}: {got} for {made}");
            }
        }
    }

    #[test]
    fn a_theora_clip_keeps_its_colour_in_every_frame() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("busy.ogv");
        let made = std::process::Command::new(bin)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(
                "color=gray:s=640x368:r=30:d=2,format=yuv420p,\
                 geq=lum='70+mod(floor(X/16)*7+floor(Y/16)*13+N*31\\,101)'\
                 :cb='90+70*mod(floor(N/6)\\,2)':cr='160-70*mod(floor(N/6)\\,2)'",
            )
            .args(["-c:v", "libtheora", "-q:v", "8"])
            .arg(&path)
            .status()
            .unwrap();
        if !made.success() {
            eprintln!("skipping: this ffmpeg cannot write Theora");
            return;
        }
        let index = build_frame_index(&path).unwrap();
        for _ in 0..4 {
            let mut dec = VideoDecoder::open_with(&path, index.clone(), false).unwrap();
            for n in 0..60 {
                let frame = dec.frame_rgba(n, None).unwrap();
                let blue = if n / 6 % 2 == 0 { -112 } else { 110 };
                let off = |p: &[u8]| (i32::from(p[2]) - i32::from(p[0]) - blue).abs() > 25;
                let wrong = frame.rgba.chunks_exact(4).filter(|p| off(p)).count();
                assert_eq!(wrong, 0, "frame {n}");
            }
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
