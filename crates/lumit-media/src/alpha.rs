use rsmpeg::avcodec::{AVCodec, AVCodecRef};
use rsmpeg::{avformat::AVStream, ffi};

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

pub(crate) fn beside_the_picture(stream: &AVStream) -> bool {
    reader(stream).is_some()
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
}
