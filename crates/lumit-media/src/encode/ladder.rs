use super::{ffi, BitDepth, VideoCodec};

pub(super) fn encoder_candidates(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &[
            "h264_nvenc",
            "h264_amf",
            "h264_qsv",
            "h264_vaapi",
            "libx264",
        ],
        VideoCodec::Hevc => &[
            "hevc_nvenc",
            "hevc_amf",
            "hevc_qsv",
            "hevc_vaapi",
            "libx265",
        ],
        VideoCodec::Av1 => &["av1_nvenc", "av1_amf", "av1_qsv", "av1_vaapi", "libsvtav1"],
        VideoCodec::Vp9 => &["libvpx-vp9"],
        VideoCodec::QtAnimation => &["qtrle"],
        VideoCodec::DnxhrLb
        | VideoCodec::DnxhrSq
        | VideoCodec::DnxhrHq
        | VideoCodec::DnxhrHqx
        | VideoCodec::Dnxhr444 => &["dnxhd"],
        VideoCodec::CineForm => &["cfhd"],
        VideoCodec::Ffv1 => &["ffv1"],
        VideoCodec::UtVideo => &["utvideo"],
        VideoCodec::MagicYuv => &["magicyuv"],
        VideoCodec::Jpeg2000 => &["jpeg2000"],
        VideoCodec::Mpeg2 => &["mpeg2video"],
        VideoCodec::MotionJpeg => &["mjpeg"],
        c if c.any_size() => &["hap"],
        _ => &["prores_ks"],
    }
}

pub(super) fn pick_first_working<'a>(
    candidates: &[&'a str],
    mut works: impl FnMut(&'a str) -> bool,
) -> Option<&'a str> {
    candidates.iter().copied().find(|name| works(name))
}

pub(super) fn pix_fmt_for(codec: VideoCodec, encoder: &str, depth: BitDepth) -> i32 {
    match codec {
        VideoCodec::Vp9 => ffi::AV_PIX_FMT_YUVA420P,
        VideoCodec::QtAnimation => ffi::AV_PIX_FMT_ARGB,
        c if c.any_size() => ffi::AV_PIX_FMT_RGBA,
        VideoCodec::DnxhrLb | VideoCodec::DnxhrSq | VideoCodec::DnxhrHq => ffi::AV_PIX_FMT_YUV422P,
        VideoCodec::DnxhrHqx => ffi::AV_PIX_FMT_YUV422P10LE,
        VideoCodec::Dnxhr444 => ffi::AV_PIX_FMT_YUV444P10LE,
        VideoCodec::CineForm => ffi::AV_PIX_FMT_GBRAP12LE,
        VideoCodec::UtVideo | VideoCodec::MagicYuv => ffi::AV_PIX_FMT_GBRAP,
        VideoCodec::Ffv1 if depth == BitDepth::Eight => ffi::AV_PIX_FMT_BGRA,
        VideoCodec::Jpeg2000 if depth == BitDepth::Eight => ffi::AV_PIX_FMT_RGBA,
        VideoCodec::Ffv1 | VideoCodec::Jpeg2000 => ffi::AV_PIX_FMT_RGBA64LE,
        VideoCodec::MotionJpeg => ffi::AV_PIX_FMT_YUVJ422P,
        c if c.has_alpha() => ffi::AV_PIX_FMT_YUVA444P10LE,
        c if c.is_prores() => ffi::AV_PIX_FMT_YUV422P10LE,
        VideoCodec::Av1 if depth != BitDepth::Eight => match encoder {
            "libsvtav1" => ffi::AV_PIX_FMT_YUV420P10LE,
            _ => ffi::AV_PIX_FMT_P010LE,
        },
        _ if encoder.ends_with("_qsv") || encoder.ends_with("_vaapi") => ffi::AV_PIX_FMT_NV12,
        _ => ffi::AV_PIX_FMT_YUV420P,
    }
}

pub(super) fn encoder_label(encoder: &str) -> &'static str {
    match encoder {
        "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => "NVENC",
        "h264_vulkan" | "hevc_vulkan" => "Vulkan Video",
        "h264_amf" | "hevc_amf" | "av1_amf" => "AMD AMF",
        "h264_qsv" | "hevc_qsv" | "av1_qsv" => "Intel Quick Sync",
        "h264_vaapi" | "hevc_vaapi" | "av1_vaapi" => "VAAPI",
        "libx264" => "software x264",
        "libx265" => "software x265",
        "libsvtav1" => "software SVT-AV1",
        "prores_ks" => "software ProRes",
        "libvpx-vp9" => "software VP9",
        "qtrle" => "software Animation",
        "hap" => "software HAP",
        "dnxhd" => "software DNxHR",
        "cfhd" => "software CineForm",
        "ffv1" => "software FFV1",
        "utvideo" => "software Ut Video",
        "magicyuv" => "software MagicYUV",
        "jpeg2000" => "software JPEG 2000",
        "mpeg2video" => "software MPEG-2",
        "mjpeg" => "software Motion JPEG",
        _ => "software",
    }
}
