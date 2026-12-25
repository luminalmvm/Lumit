use crate::sequence::MediaSource;
use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters, AVCodecRef};
use rsmpeg::{avformat::AVStream, ffi, UnsafeDerefMut};

fn reader(stream: &AVStream) -> Option<AVCodecRef<'static>> {
    let name = match stream.codecpar().codec_id {
        ffi::AV_CODEC_ID_VP8 => c"libvpx",
        ffi::AV_CODEC_ID_VP9 => c"libvpx-vp9",
        _ => return None,
    };
    let tags = stream.metadata()?;
    let mode = tags.get(c"alpha_mode", None, 0)?;
    (mode.value().to_bytes() == b"1")
        .then(|| AVCodec::find_decoder_by_name(name))
        .flatten()
}

pub(crate) fn beside_the_picture(src: &MediaSource, stream: &AVStream) -> bool {
    reader(stream).is_some() || in_a_layer(src, &stream.codecpar())
}

pub(crate) fn in_a_layer(src: &MediaSource, par: &AVCodecParameters) -> bool {
    has_layers(par)
        && first_format(src)
            .is_some_and(|format| crate::probe::pix_fmt_flag(format, ffi::AV_PIX_FMT_FLAG_ALPHA))
}

fn has_layers(par: &AVCodecParameters) -> bool {
    let size = usize::try_from(par.extradata_size).unwrap_or(0);
    if par.codec_id != ffi::AV_CODEC_ID_HEVC || par.extradata.is_null() {
        return false;
    }
    // SAFETY: FFmpeg keeps `extradata_size` bytes there for as long as `par` lives.
    #[allow(unsafe_code)]
    let header = unsafe { std::slice::from_raw_parts(par.extradata, size) };
    header.windows(4).any(|at| {
        let more = (at[3] >> 4) | ((at[2] & 3) << 4);
        at[..2] == [0x40, 1] && at[2] & 0x0c == 0x0c && more > 0
    })
}

fn first_format(src: &MediaSource) -> Option<i32> {
    const PACKETS: usize = 64;
    let mut input = crate::known::open(src).ok()?;
    let at = crate::undated::picture(&input)?;
    let (index, par) = input
        .streams()
        .get(at)
        .map(|s| (s.index, s.codecpar().clone()))?;
    let codec = AVCodec::find_decoder(par.codec_id)?;
    let mut decoder = AVCodecContext::new(&codec);
    decoder.apply_codecpar(&par).ok()?;
    ask_for_it(&mut decoder);
    decoder.open(None).ok()?;
    let mut tried = 0;
    while tried < PACKETS {
        let packet = input.read_packet().ok()??;
        if packet.stream_index != index {
            continue;
        }
        tried += 1;
        let _ = decoder.send_packet(Some(&packet));
        if let Ok(frame) = decoder.receive_frame() {
            return Some(frame.format);
        }
    }
    None
}

pub(crate) fn ask_for_it(decoder: &mut AVCodecContext) {
    // SAFETY: a plain field write on a context not opened yet.
    #[allow(unsafe_code)]
    unsafe {
        decoder.deref_mut().get_format = Some(pick);
    }
}

#[allow(unsafe_code)]
unsafe extern "C" fn pick(
    codec: *mut ffi::AVCodecContext,
    formats: *const ffi::AVPixelFormat,
) -> ffi::AVPixelFormat {
    let mut at = formats;
    // SAFETY: FFmpeg supplies a list terminated by AV_PIX_FMT_NONE for the duration of this call.
    unsafe {
        while !at.is_null() && *at != ffi::AV_PIX_FMT_NONE {
            if crate::probe::pix_fmt_flag(*at, ffi::AV_PIX_FMT_FLAG_ALPHA) {
                return *at;
            }
            at = at.add(1);
        }
        ffi::avcodec_default_get_format(codec, formats)
    }
}

pub(crate) fn decoder(stream: &AVStream) -> Option<AVCodecRef<'static>> {
    reader(stream).or_else(|| AVCodec::find_decoder(stream.codecpar().codec_id))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::decode::VideoDecoder;
    use crate::index::{build_frame_index, tests_support::ffmpeg_bin};

    #[test]
    fn a_see_through_webm_keeps_its_alpha() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        for encoder in ["libvpx", "libvpx-vp9"] {
            let path = dir.path().join(format!("{encoder}.webm"));
            let made = std::process::Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("color=red:s=160x120:r=30:d=0.5,format=yuva420p,geq=lum='p(X,Y)':a='255*lt(X,80)'")
                .args(["-c:v", encoder, "-b:v", "1M", "-pix_fmt", "yuva420p"])
                .args(["-auto-alt-ref", "0"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(made.success(), "{encoder}");
            let source = crate::sequence::MediaSource::file(&path);
            assert!(crate::probe::facts(&source).unwrap().has_alpha);
            let index = build_frame_index(&path).unwrap();
            let mut dec = VideoDecoder::open_with(&path, index, true).unwrap();
            for n in [0, 9, 3] {
                let frame = dec.frame_rgba(n, None).unwrap();
                let alpha = |x: usize| frame.rgba[(60 * 160 + x) * 4 + 3];
                assert!(alpha(20) > 250 && alpha(140) < 5, "{encoder} {n}");
            }
        }
    }

    #[test]
    fn an_hevc_clip_with_an_alpha_layer_is_see_through() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, format: &str| {
            let path = dir.path().join(name);
            let made = std::process::Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("color=red:s=320x240:r=30:d=0.5,format=yuva420p,geq=lum='p(X,Y)':a='255*lt(X,160)'")
                .args(["-c:v", "libx265", "-tag:v", "hvc1", "-pix_fmt", format])
                .arg(&path)
                .status();
            made.unwrap().success().then_some(path)
        };
        let Some(path) = make("clear.mov", "yuva420p") else {
            eprintln!("skipping: this ffmpeg writes no HEVC with alpha");
            return;
        };
        let source = crate::sequence::MediaSource::file(&path);
        assert!(crate::probe::facts(&source).unwrap().has_alpha);
        let index = build_frame_index(&path).unwrap();
        let mut dec = VideoDecoder::open_with(&path, index, true).unwrap();
        for n in [0, 9, 3] {
            let frame = dec.frame_rgba(n, None).unwrap();
            let alpha = |x: usize| frame.rgba[(120 * 320 + x) * 4 + 3];
            assert!(alpha(40) > 250 && alpha(280) < 5, "{n}");
        }
        let solid = make("solid.mov", "yuv420p").unwrap();
        let facts = crate::probe::facts(&crate::sequence::MediaSource::file(&solid));
        assert!(!facts.unwrap().has_alpha);
    }
}
